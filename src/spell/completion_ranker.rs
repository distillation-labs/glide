//! Offline n-gram reranking for candidates in explicit, long coding contexts.
//!
//! The sorted TSV plus generated offset index are searched directly; the model
//! is not loaded into heap-backed runtime tables.

use std::cmp::Ordering;
use std::ops::Range;
use std::sync::OnceLock;

use super::completion_policy::{
    bounded_completion_context, is_completion_prefix, is_valid_completion,
    MAX_COMPLETION_CANDIDATES, MAX_COMPLETION_WORD_BYTES,
};
use super::prediction_types::SuggestionSource;

const CODE_TABLE: &[u8] = include_bytes!("completion_ranker.tsv");
const CODE_INDEX: &[u8] = include_bytes!("completion_ranker.idx");
const GENERAL_TABLE: &[u8] = include_bytes!("completion_ranker_general.tsv");
const GENERAL_INDEX: &[u8] = include_bytes!("completion_ranker_general.idx");
const CODE_TOKEN_COUNT: f64 = 92_116.0;
const CODE_VOCABULARY_SIZE: f64 = 9_299.0;
const GENERAL_TOKEN_COUNT: f64 = 508_536.0;
const GENERAL_VOCABULARY_SIZE: f64 = 25_153.0;
const ALPHA: f64 = 0.5;
const GENERAL_SCORE_WEIGHT: f64 = 0.5;
const MIN_SCORE_MARGIN: f64 = 4.5;
const MIN_CONTEXT_BYTES: usize = 20;
const MAX_ENUMERATION_SCAN_RECORDS: usize = 2_048;

static CODE_INDEX_IS_COMPLETE: OnceLock<bool> = OnceLock::new();
static GENERAL_INDEX_IS_COMPLETE: OnceLock<bool> = OnceLock::new();

const CODE_CONTEXT_CUES: &[&str] = &[
    "code",
    "coding",
    "program",
    "function",
    "bug",
    "debug",
    "python",
    "javascript",
    "typescript",
    "rust",
    "shell",
    "command",
    "terminal",
    "api",
    "sql",
    "database",
    "package",
    "install",
    "deploy",
    "docker",
    "react",
    "git",
    "query",
    "server",
    "script",
    "library",
    "framework",
    "compiler",
    "build",
    "test",
];

/// Returns the native first candidate unless the gated n-gram model clears its margin.
pub(super) fn rank_candidate<'a>(
    prefix: &str,
    context: &str,
    candidates: &'a [String],
) -> Option<&'a str> {
    let mut valid = candidates
        .iter()
        .take(MAX_COMPLETION_CANDIDATES)
        .filter(|candidate| is_valid_completion(prefix, candidate));
    let native_first = valid.next()?.as_str();
    let context = bounded_completion_context(context);
    if candidates.len() <= 1 || !is_ranking_context(context) {
        return Some(native_first);
    }
    if !bundled_candidate_indexes_are_complete() {
        return Some(native_first);
    }

    let (previous, last) = last_context_words(context)?;
    let native_score = score_log_probability(native_first, previous, last);
    let mut best_candidate = native_first;
    let mut best_score = native_score;

    for candidate in valid {
        let score = score_log_probability(candidate, previous, last);
        if score > best_score {
            best_candidate = candidate;
            best_score = score;
        }
    }

    if best_candidate != native_first && best_score - native_score >= MIN_SCORE_MARGIN {
        Some(best_candidate)
    } else {
        Some(native_first)
    }
}

/// A bounded asset token and its provenance, independent of its ranking score.
#[allow(dead_code)] // Consumed by the prediction core when it is wired in.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct RankedToken {
    /// Canonical token from a bundled OASST2-derived asset.
    pub(super) text: String,
    /// Provenance from the sole corpus, or the dominant ranking contribution for duplicates.
    /// Duplicate sources compare weighted, smoothed log-probability terms; exact ties favor code.
    /// A singular source does not imply exclusive corpus membership or calibrated confidence.
    pub(super) source: SuggestionSource,
    /// Zero-based ordering position; not calibrated confidence.
    pub(super) rank: u8,
}

/// Enumerates bounded prefix completions, ordered by the existing n-gram score.
///
/// Results retain asset provenance; ordering is not calibrated confidence.
#[allow(dead_code)] // The Phase 1 enumerator is wired into the prediction core later.
pub(super) fn prefix_candidates(
    prefix: &str,
    context: &str,
    limit: usize,
) -> Option<Vec<RankedToken>> {
    prefix_candidates_from_assets(prefix, context, limit, bundled_candidate_assets())
}

/// Enumerates next-word candidates, preferring matching trigrams to bigrams.
///
/// Results retain asset provenance; ordering is not calibrated confidence.
#[allow(dead_code)] // The Phase 1 enumerator is wired into the prediction core later.
pub(super) fn next_word_candidates(context: &str, limit: usize) -> Option<Vec<RankedToken>> {
    next_word_candidates_from_assets(context, limit, bundled_candidate_assets())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum AssetOrigin {
    Code,
    General,
}

impl AssetOrigin {
    fn suggestion_source(self) -> SuggestionSource {
        match self {
            Self::Code => SuggestionSource::Oasst2Code,
            Self::General => SuggestionSource::Oasst2General,
        }
    }
}

#[derive(Clone, Copy)]
struct CandidateAsset<'a> {
    table: &'a [u8],
    index: &'a [u8],
    source: AssetOrigin,
}

fn bundled_candidate_assets() -> [CandidateAsset<'static>; 2] {
    [
        CandidateAsset {
            table: CODE_TABLE,
            index: CODE_INDEX,
            source: AssetOrigin::Code,
        },
        CandidateAsset {
            table: GENERAL_TABLE,
            index: GENERAL_INDEX,
            source: AssetOrigin::General,
        },
    ]
}

fn prefix_candidates_from_assets(
    prefix: &str,
    context: &str,
    limit: usize,
    assets: [CandidateAsset<'_>; 2],
) -> Option<Vec<RankedToken>> {
    if !is_completion_prefix(prefix) {
        return None;
    }
    if assets
        .iter()
        .copied()
        .any(|asset| !candidate_asset_index_is_complete(asset))
    {
        return None;
    }

    let output_limit = limit.min(MAX_COMPLETION_CANDIDATES);
    let context = bounded_completion_context(context);
    let (previous, last) = last_context_words(context).unwrap_or(("", None));
    let mut candidates = Vec::new();
    for asset in assets {
        collect_prefix_candidates(asset, prefix, &mut candidates)?;
    }

    Some(rank_and_truncate(candidates, previous, last, output_limit))
}

fn next_word_candidates_from_assets(
    context: &str,
    limit: usize,
    assets: [CandidateAsset<'_>; 2],
) -> Option<Vec<RankedToken>> {
    let context = bounded_completion_context(context);
    let (previous, last) = last_context_words(context)?;
    if assets
        .iter()
        .copied()
        .any(|asset| !candidate_asset_index_is_complete(asset))
    {
        return None;
    }
    let output_limit = limit.min(MAX_COMPLETION_CANDIDATES);
    let mut candidates = Vec::new();
    let mut trigram_records_found = false;

    if let Some(last) = last {
        for asset in assets {
            collect_context_candidates(
                asset,
                b"T",
                &[previous, last],
                2,
                &mut candidates,
                &mut trigram_records_found,
            )?;
        }
    }

    if !trigram_records_found {
        candidates.clear();
        let bigram_context = last.unwrap_or(previous);
        let mut bigram_records_found = false;
        for asset in assets {
            collect_context_candidates(
                asset,
                b"B",
                &[bigram_context],
                1,
                &mut candidates,
                &mut bigram_records_found,
            )?;
        }
    }

    Some(rank_and_truncate(candidates, previous, last, output_limit))
}

fn collect_prefix_candidates<'a>(
    asset: CandidateAsset<'a>,
    prefix: &str,
    candidates: &mut Vec<CandidateOccurrence<'a>>,
) -> Option<()> {
    let range = matching_record_range(asset.table, asset.index, |record| {
        compare_record_prefix(record, b"U", prefix)
    })?;
    if range.len() > MAX_ENUMERATION_SCAN_RECORDS {
        return None;
    }

    for record_index in range {
        let record = indexed_record(asset.table, asset.index, record_index)?;
        if compare_record_prefix(record, b"U", prefix)? != Ordering::Equal {
            return None;
        }
        let token = candidate_field(record, b"U", 1, 0)?;
        let token = std::str::from_utf8(token).ok()?;
        if is_valid_completion(prefix, token) {
            candidates.push(CandidateOccurrence {
                token,
                source: asset.source,
            });
        }
    }
    Some(())
}

fn collect_context_candidates<'a>(
    asset: CandidateAsset<'a>,
    kind: &[u8],
    context_parts: &[&str],
    candidate_key_index: usize,
    candidates: &mut Vec<CandidateOccurrence<'a>>,
    matching_records_found: &mut bool,
) -> Option<()> {
    let range = matching_record_range(asset.table, asset.index, |record| {
        compare_record(record, kind, context_parts)
    })?;
    if range.len() > MAX_ENUMERATION_SCAN_RECORDS {
        return None;
    }
    if !range.is_empty() {
        *matching_records_found = true;
    }

    for record_index in range {
        let record = indexed_record(asset.table, asset.index, record_index)?;
        if compare_record(record, kind, context_parts)? != Ordering::Equal {
            return None;
        }
        let candidate =
            candidate_field(record, kind, context_parts.len() + 1, candidate_key_index)?;
        let candidate = std::str::from_utf8(candidate).ok()?;
        if is_valid_asset_candidate(candidate) {
            candidates.push(CandidateOccurrence {
                token: candidate,
                source: asset.source,
            });
        }
    }
    Some(())
}

fn candidate_field<'a>(
    record: &'a [u8],
    expected_kind: &[u8],
    key_count: usize,
    candidate_key_index: usize,
) -> Option<&'a [u8]> {
    if candidate_key_index >= key_count || validated_record_kind(record)? != expected_kind {
        return None;
    }

    let mut fields = record.split(|byte| *byte == b'\t');
    fields.next()?;
    let mut candidate = None;
    for key_index in 0..key_count {
        let field = fields.next()?;
        if key_index == candidate_key_index {
            candidate = Some(field);
        }
    }
    let count = fields.next()?;
    if fields.next().is_some() || parse_record_count(count).is_none() {
        return None;
    }
    candidate
}

fn is_valid_asset_candidate(candidate: &str) -> bool {
    !candidate.is_empty()
        && candidate.len() <= MAX_COMPLETION_WORD_BYTES
        && candidate.bytes().all(is_model_token_byte)
        && candidate.bytes().any(|byte| byte.is_ascii_alphabetic())
}

fn rank_and_truncate(
    candidates: Vec<CandidateOccurrence<'_>>,
    previous: &str,
    last: Option<&str>,
    limit: usize,
) -> Vec<RankedToken> {
    if !bundled_candidate_indexes_are_complete() {
        return Vec::new();
    }
    let candidates = aggregate_candidate_origins(candidates);

    let mut scored = Vec::with_capacity(candidates.len());
    for candidate in candidates {
        let (code_score, general_score) =
            score_model_log_probabilities(candidate.token, previous, last);
        scored.push(ScoredCandidate {
            token: candidate.token,
            source: candidate
                .origins
                .dominant_source(code_score, general_score)
                .suggestion_source(),
            score: blend_model_scores(code_score, general_score),
        });
    }
    sort_scored_candidates(&mut scored);
    scored
        .into_iter()
        .take(limit)
        .enumerate()
        .map(|(rank, candidate)| RankedToken {
            text: candidate.token.to_owned(),
            source: candidate.source,
            rank: u8::try_from(rank).expect("completion candidate cap fits in a u8"),
        })
        .collect()
}

fn aggregate_candidate_origins<'a>(
    mut candidates: Vec<CandidateOccurrence<'a>>,
) -> Vec<AggregatedCandidate<'a>> {
    candidates.sort_unstable_by(|left, right| compare_canonical_tokens(left.token, right.token));

    let mut aggregated: Vec<AggregatedCandidate<'a>> = Vec::with_capacity(candidates.len());
    for candidate in candidates {
        if let Some(previous) = aggregated
            .last_mut()
            .filter(|previous| previous.token.eq_ignore_ascii_case(candidate.token))
        {
            previous.origins.include(candidate.source);
        } else {
            aggregated.push(AggregatedCandidate {
                token: candidate.token,
                origins: CandidateOrigins::from(candidate.source),
            });
        }
    }
    aggregated
}

fn sort_scored_candidates(scored: &mut [ScoredCandidate<'_>]) {
    scored.sort_by(|left, right| {
        right
            .score
            .total_cmp(&left.score)
            .then_with(|| left.token.cmp(right.token))
    });
}

#[derive(Clone, Copy)]
struct ScoredCandidate<'a> {
    token: &'a str,
    source: SuggestionSource,
    score: f64,
}

#[derive(Clone, Copy)]
struct CandidateOccurrence<'a> {
    token: &'a str,
    source: AssetOrigin,
}

#[derive(Clone, Copy)]
struct AggregatedCandidate<'a> {
    token: &'a str,
    origins: CandidateOrigins,
}

#[derive(Clone, Copy)]
enum CandidateOrigins {
    Code,
    General,
    Both,
}

impl CandidateOrigins {
    fn from(origin: AssetOrigin) -> Self {
        match origin {
            AssetOrigin::Code => Self::Code,
            AssetOrigin::General => Self::General,
        }
    }

    fn include(&mut self, origin: AssetOrigin) {
        *self = match (*self, origin) {
            (Self::Code, AssetOrigin::Code) | (Self::General, AssetOrigin::General) => *self,
            (Self::Code, AssetOrigin::General) | (Self::General, AssetOrigin::Code) => Self::Both,
            (Self::Both, _) => Self::Both,
        };
    }

    fn dominant_source(self, code_score: f64, general_score: f64) -> AssetOrigin {
        match self {
            Self::Code => AssetOrigin::Code,
            Self::General => AssetOrigin::General,
            Self::Both => {
                let code_contribution = (1.0 - GENERAL_SCORE_WEIGHT) * code_score;
                let general_contribution = GENERAL_SCORE_WEIGHT * general_score;
                // Code wins exact ties so source selection remains deterministic.
                if code_contribution >= general_contribution {
                    AssetOrigin::Code
                } else {
                    AssetOrigin::General
                }
            }
        }
    }
}

fn compare_canonical_tokens(left: &str, right: &str) -> Ordering {
    left.bytes()
        .map(|byte| byte.to_ascii_lowercase())
        .cmp(right.bytes().map(|byte| byte.to_ascii_lowercase()))
        .then_with(|| left.cmp(right))
}

fn matching_record_range<F>(table: &[u8], index: &[u8], mut compare: F) -> Option<Range<usize>>
where
    F: FnMut(&[u8]) -> Option<Ordering>,
{
    let record_count = index_record_count(index)?;
    let start = lower_bound(table, index, record_count, &mut compare)?;
    let end = upper_bound(table, index, record_count, compare)?;
    (start <= end).then_some(start..end)
}

fn lower_bound<F>(table: &[u8], index: &[u8], record_count: usize, compare: &mut F) -> Option<usize>
where
    F: FnMut(&[u8]) -> Option<Ordering>,
{
    let mut low = 0;
    let mut high = record_count;
    while low < high {
        let middle = low + (high - low) / 2;
        let record = indexed_record(table, index, middle)?;
        if compare(record)? == Ordering::Less {
            low = middle + 1;
        } else {
            high = middle;
        }
    }
    Some(low)
}

fn upper_bound<F>(table: &[u8], index: &[u8], record_count: usize, mut compare: F) -> Option<usize>
where
    F: FnMut(&[u8]) -> Option<Ordering>,
{
    let mut low = 0;
    let mut high = record_count;
    while low < high {
        let middle = low + (high - low) / 2;
        let record = indexed_record(table, index, middle)?;
        if compare(record)? == Ordering::Greater {
            high = middle;
        } else {
            low = middle + 1;
        }
    }
    Some(low)
}

fn is_ranking_context(context: &str) -> bool {
    context.len() >= MIN_CONTEXT_BYTES
        && CODE_CONTEXT_CUES
            .iter()
            .any(|cue| has_code_context_cue(context, cue))
}

fn has_code_context_cue(context: &str, cue: &str) -> bool {
    for start in 0..context.len() {
        let end = start + cue.len();
        let Some(candidate) = context.get(start..end) else {
            continue;
        };
        if !candidate.eq_ignore_ascii_case(cue) {
            continue;
        }

        let before_is_boundary = context[..start]
            .chars()
            .next_back()
            .map_or(true, |character| !is_regex_word_character(character));
        let after_is_boundary = context[end..]
            .chars()
            .next()
            .map_or(true, |character| !is_regex_word_character(character));
        if before_is_boundary && after_is_boundary {
            return true;
        }
    }
    false
}

fn is_regex_word_character(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

fn last_context_words(context: &str) -> Option<(&str, Option<&str>)> {
    let bytes = context.as_bytes();
    let mut cursor = bytes.len();
    while cursor > 0 && !is_token_byte(bytes[cursor - 1]) {
        cursor -= 1;
    }
    if cursor == 0 {
        return None;
    }

    let last_end = cursor;
    while cursor > 0 && is_token_byte(bytes[cursor - 1]) {
        cursor -= 1;
    }
    let last = &context[cursor..last_end];
    while cursor > 0 && !is_token_byte(bytes[cursor - 1]) {
        cursor -= 1;
    }
    if cursor == 0 {
        return Some((last, None));
    }

    let previous_end = cursor;
    while cursor > 0 && is_token_byte(bytes[cursor - 1]) {
        cursor -= 1;
    }
    Some((&context[cursor..previous_end], Some(last)))
}

fn is_token_byte(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'\''
}

fn score_log_probability(candidate: &str, previous: &str, last: Option<&str>) -> f64 {
    let (code_score, general_score) = score_model_log_probabilities(candidate, previous, last);
    blend_model_scores(code_score, general_score)
}

fn score_model_log_probabilities(
    candidate: &str,
    previous: &str,
    last: Option<&str>,
) -> (f64, f64) {
    let code_score = score_model_log_probability(
        CODE_TABLE,
        CODE_INDEX,
        CODE_TOKEN_COUNT,
        CODE_VOCABULARY_SIZE,
        candidate,
        previous,
        last,
    );
    let general_score = score_model_log_probability(
        GENERAL_TABLE,
        GENERAL_INDEX,
        GENERAL_TOKEN_COUNT,
        GENERAL_VOCABULARY_SIZE,
        candidate,
        previous,
        last,
    );

    (code_score, general_score)
}

fn blend_model_scores(code_score: f64, general_score: f64) -> f64 {
    (1.0 - GENERAL_SCORE_WEIGHT) * code_score + GENERAL_SCORE_WEIGHT * general_score
}

fn score_model_log_probability(
    table: &[u8],
    index: &[u8],
    token_count: f64,
    vocabulary_size: f64,
    candidate: &str,
    previous: &str,
    last: Option<&str>,
) -> f64 {
    let unigram_count = count(table, index, b"U", &[candidate]);
    let p1 = (f64::from(unigram_count) + ALPHA) / (token_count + ALPHA * vocabulary_size);

    let bigram_context_total = count(table, index, b"BC", &[previous]);
    let p2 = if bigram_context_total == 0 {
        p1
    } else {
        let bigram_count = count(table, index, b"B", &[previous, candidate]);
        (f64::from(bigram_count) + ALPHA * p1) / (f64::from(bigram_context_total) + ALPHA)
    };

    let probability = if let Some(last) = last {
        let trigram_context_total = count(table, index, b"TC", &[previous, last]);
        if trigram_context_total == 0 {
            p2
        } else {
            let trigram_count = count(table, index, b"T", &[previous, last, candidate]);
            (f64::from(trigram_count) + ALPHA * p2) / (f64::from(trigram_context_total) + ALPHA)
        }
    } else {
        p2
    };

    probability.ln()
}

fn count(table: &[u8], index: &[u8], kind: &[u8], parts: &[&str]) -> u32 {
    let Some(record_count) = index_record_count(index) else {
        return 0;
    };
    let mut low = 0;
    let mut high = record_count;

    while low < high {
        let middle = low + (high - low) / 2;
        let Some(record) = indexed_record(table, index, middle) else {
            return 0;
        };
        match compare_record(record, kind, parts) {
            None => return 0,
            Some(Ordering::Less) => low = middle + 1,
            Some(Ordering::Greater) => high = middle,
            Some(Ordering::Equal) => return record_count_value(record).unwrap_or(0),
        }
    }
    0
}

fn candidate_asset_index_is_complete(asset: CandidateAsset<'_>) -> bool {
    if std::ptr::eq(asset.table, CODE_TABLE) && std::ptr::eq(asset.index, CODE_INDEX) {
        *CODE_INDEX_IS_COMPLETE.get_or_init(|| index_covers_table(CODE_TABLE, CODE_INDEX))
    } else if std::ptr::eq(asset.table, GENERAL_TABLE) && std::ptr::eq(asset.index, GENERAL_INDEX) {
        *GENERAL_INDEX_IS_COMPLETE.get_or_init(|| index_covers_table(GENERAL_TABLE, GENERAL_INDEX))
    } else {
        index_covers_table(asset.table, asset.index)
    }
}

fn bundled_candidate_indexes_are_complete() -> bool {
    candidate_asset_index_is_complete(CandidateAsset {
        table: CODE_TABLE,
        index: CODE_INDEX,
        source: AssetOrigin::Code,
    }) && candidate_asset_index_is_complete(CandidateAsset {
        table: GENERAL_TABLE,
        index: GENERAL_INDEX,
        source: AssetOrigin::General,
    })
}

fn index_covers_table(table: &[u8], index: &[u8]) -> bool {
    let Some(record_count) = index_record_count(index) else {
        return false;
    };
    let Some(mut expected_offset) = table
        .iter()
        .position(|byte| *byte == b'\n')
        .and_then(|offset| offset.checked_add(1))
    else {
        return false;
    };

    let mut previous_key = None;
    for record_index in 0..record_count {
        if index_offset(index, record_index) != Some(expected_offset) {
            return false;
        }
        let Some(remaining) = table.get(expected_offset..) else {
            return false;
        };
        let Some(record_length) = remaining.iter().position(|byte| *byte == b'\n') else {
            return false;
        };
        let Some(record) = remaining.get(..record_length) else {
            return false;
        };
        let Some(key) = indexed_sort_key(record) else {
            return false;
        };
        if previous_key.is_some_and(|previous| previous >= key) {
            return false;
        }
        previous_key = Some(key);
        let Some(next_offset) = expected_offset
            .checked_add(record_length)
            .and_then(|offset| offset.checked_add(1))
        else {
            return false;
        };
        expected_offset = next_offset;
    }

    expected_offset == table.len()
}

fn indexed_sort_key(record: &[u8]) -> Option<(u8, &[u8])> {
    let kind = validated_record_kind(record)?;
    let first_tab = record.iter().position(|byte| *byte == b'\t')?;
    let last_tab = record.iter().rposition(|byte| *byte == b'\t')?;
    if first_tab >= last_tab {
        return None;
    }
    Some((kind_order(kind), record.get(first_tab + 1..last_tab)?))
}

fn index_record_count(index: &[u8]) -> Option<usize> {
    (index.len() % 4 == 0).then_some(index.len() / 4)
}

fn indexed_record<'a>(table: &'a [u8], index: &[u8], record_index: usize) -> Option<&'a [u8]> {
    let record_count = index_record_count(index)?;
    if record_index >= record_count {
        return None;
    }

    let start = index_offset(index, record_index)?;
    let end = if record_index + 1 == record_count {
        table.len()
    } else {
        index_offset(index, record_index + 1)?
    };
    if start >= end || end > table.len() || end == 0 {
        return None;
    }
    if record_index > 0 && index_offset(index, record_index - 1)? >= start {
        return None;
    }
    if record_index + 1 < record_count && start >= index_offset(index, record_index + 1)? {
        return None;
    }
    if start > 0 && table.get(start - 1) != Some(&b'\n') {
        return None;
    }
    if table.get(end - 1) != Some(&b'\n') {
        return None;
    }

    let record = table.get(start..end - 1)?;
    if record.is_empty() || record.contains(&b'\n') {
        return None;
    }
    validated_record_kind(record)?;
    Some(record)
}

fn index_offset(index: &[u8], record_index: usize) -> Option<usize> {
    let start = record_index.checked_mul(4)?;
    let end = start.checked_add(4)?;
    let bytes = index.get(start..end)?;
    Some(u32::from_le_bytes(bytes.try_into().ok()?) as usize)
}

fn record_key_count(kind: &[u8]) -> Option<usize> {
    match kind {
        b"U" | b"BC" => Some(1),
        b"B" | b"TC" => Some(2),
        b"T" => Some(3),
        _ => None,
    }
}

fn is_model_token_byte(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'\''
}

fn parse_record_count(bytes: &[u8]) -> Option<u32> {
    if bytes.is_empty() {
        return None;
    }
    let count = bytes.iter().try_fold(0_u32, |count, byte| {
        if !byte.is_ascii_digit() {
            return None;
        }
        count.checked_mul(10)?.checked_add(u32::from(byte - b'0'))
    })?;
    (count > 0).then_some(count)
}

fn validated_record_kind(record: &[u8]) -> Option<&[u8]> {
    let mut fields = record.split(|byte| *byte == b'\t');
    let kind = fields.next()?;
    let key_count = record_key_count(kind)?;
    for _ in 0..key_count {
        let key = fields.next()?;
        if key.is_empty() || !key.iter().copied().all(is_model_token_byte) {
            return None;
        }
    }
    parse_record_count(fields.next()?)?;
    if fields.next().is_some() {
        return None;
    }
    Some(kind)
}

fn compare_record(record: &[u8], kind: &[u8], parts: &[&str]) -> Option<Ordering> {
    let record_kind = validated_record_kind(record)?;
    let ordering = kind_order(record_kind).cmp(&kind_order(kind));
    if ordering != Ordering::Equal || record_kind != kind {
        return Some(ordering);
    }

    if parts.len() > record_key_count(record_kind)? {
        return None;
    }
    let mut fields = record.split(|byte| *byte == b'\t');
    fields.next()?;
    for part in parts {
        match compare_token(fields.next()?, part) {
            Ordering::Equal => {}
            ordering => return Some(ordering),
        }
    }
    Some(Ordering::Equal)
}

fn compare_record_prefix(record: &[u8], kind: &[u8], prefix: &str) -> Option<Ordering> {
    let record_kind = validated_record_kind(record)?;
    let ordering = kind_order(record_kind).cmp(&kind_order(kind));
    if ordering != Ordering::Equal || record_kind != kind {
        return Some(ordering);
    }
    if record_key_count(record_kind)? != 1 {
        return None;
    }

    let mut fields = record.split(|byte| *byte == b'\t');
    fields.next()?;
    Some(compare_token_prefix(fields.next()?, prefix))
}

fn compare_token_prefix(actual: &[u8], prefix: &str) -> Ordering {
    for (cursor, expected_byte) in prefix.bytes().enumerate() {
        let Some(actual_byte) = actual.get(cursor) else {
            return Ordering::Less;
        };
        match actual_byte.cmp(&expected_byte.to_ascii_lowercase()) {
            Ordering::Equal => {}
            ordering => return ordering,
        }
    }
    Ordering::Equal
}

fn kind_order(kind: &[u8]) -> u8 {
    match kind {
        b"U" => 0,
        b"BC" => 1,
        b"B" => 2,
        b"TC" => 3,
        b"T" => 4,
        _ => u8::MAX,
    }
}

fn compare_token(actual: &[u8], expected: &str) -> Ordering {
    let expected = expected.bytes().map(|byte| byte.to_ascii_lowercase());
    let mut cursor = 0;
    for expected_byte in expected {
        let Some(actual_byte) = actual.get(cursor) else {
            return Ordering::Less;
        };
        match actual_byte.cmp(&expected_byte) {
            Ordering::Equal => cursor += 1,
            ordering => return ordering,
        }
    }
    actual.len().cmp(&cursor)
}

fn record_count_value(record: &[u8]) -> Option<u32> {
    validated_record_kind(record)?;
    parse_record_count(record.rsplit(|byte| *byte == b'\t').next()?)
}

#[cfg(test)]
mod tests {
    use super::{rank_candidate, score_log_probability};

    fn candidates() -> Vec<String> {
        [
            "communication",
            "comment",
            "common",
            "community",
            "committee",
            "communicate",
            "commercial",
            "commonly",
            "commitment",
            "commit",
            "commerce",
            "commander",
            "commonality",
            "commutation",
            "commission",
            "command",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect()
    }

    #[test]
    fn keeps_native_first_when_the_model_margin_is_below_threshold() {
        let candidates = candidates();
        let context = "How to install Flask using pip ";

        let (previous, last) = super::last_context_words(context).unwrap();
        let margin = score_log_probability("command", previous, last)
            - score_log_probability("communication", previous, last);
        assert!((margin - 1.36534).abs() < 0.00001);
        assert_eq!(
            rank_candidate("comm", context, &candidates),
            Some("communication")
        );
    }

    #[test]
    fn reranks_high_confidence_candidate_in_long_code_context() {
        let candidates = vec!["pythons".into(), "python".into()];
        let context = "Show me some code in ";

        assert_eq!(rank_candidate("pyth", context, &candidates), Some("python"));
    }

    #[test]
    fn only_long_explicit_code_contexts_can_change_native_order() {
        let candidates = candidates();

        assert_eq!(
            rank_candidate("comm", "install ", &candidates),
            Some("communication")
        );
        assert_eq!(
            rank_candidate(
                "comm",
                "This is an ordinary sentence with many words that should not change ",
                &candidates,
            ),
            Some("communication")
        );
    }
}

#[cfg(test)]
mod candidate_enumeration_tests {
    use super::{
        bundled_candidate_assets, collect_context_candidates, collect_prefix_candidates,
        index_covers_table, next_word_candidates_from_assets, prefix_candidates,
        prefix_candidates_from_assets, sort_scored_candidates, AssetOrigin, CandidateAsset,
        RankedToken, ScoredCandidate, SuggestionSource, MAX_ENUMERATION_SCAN_RECORDS,
    };

    fn encode_asset(mut rows: Vec<String>) -> (Vec<u8>, Vec<u8>) {
        rows.sort_by(|left, right| {
            let left_fields: Vec<_> = left.split('\t').collect();
            let right_fields: Vec<_> = right.split('\t').collect();
            super::kind_order(left_fields[0].as_bytes())
                .cmp(&super::kind_order(right_fields[0].as_bytes()))
                .then_with(|| {
                    left_fields[1..left_fields.len() - 1]
                        .cmp(&right_fields[1..right_fields.len() - 1])
                })
        });

        let mut table = b"M\t1\t1\t0.5\t5\n".to_vec();
        let mut index = Vec::with_capacity(rows.len() * 4);
        for row in rows {
            index.extend_from_slice(&u32::try_from(table.len()).unwrap().to_le_bytes());
            table.extend_from_slice(row.as_bytes());
            table.push(b'\n');
        }
        (table, index)
    }

    fn empty_asset() -> (Vec<u8>, Vec<u8>) {
        encode_asset(Vec::new())
    }

    fn indexed_asset(rows: &[&[u8]]) -> (Vec<u8>, Vec<u8>) {
        let mut table = b"M\t1\t1\t0.5\t5\n".to_vec();
        let mut index = Vec::with_capacity(rows.len() * 4);
        for row in rows {
            index.extend_from_slice(&u32::try_from(table.len()).unwrap().to_le_bytes());
            table.extend_from_slice(row);
            table.push(b'\n');
        }
        (table, index)
    }

    fn assets<'a>(
        code: &'a (Vec<u8>, Vec<u8>),
        general: &'a (Vec<u8>, Vec<u8>),
    ) -> [CandidateAsset<'a>; 2] {
        [
            CandidateAsset {
                table: &code.0,
                index: &code.1,
                source: AssetOrigin::Code,
            },
            CandidateAsset {
                table: &general.0,
                index: &general.1,
                source: AssetOrigin::General,
            },
        ]
    }

    fn contains_token(candidates: &[RankedToken], token: &str) -> bool {
        candidates.iter().any(|candidate| candidate.text == token)
    }

    fn unigram(word: &str) -> String {
        format!("U\t{word}\t5")
    }

    fn bigram(previous: &str, candidate: &str) -> String {
        format!("B\t{previous}\t{candidate}\t5")
    }

    fn trigram(previous: &str, last: &str, candidate: &str) -> String {
        format!("T\t{previous}\t{last}\t{candidate}\t5")
    }

    fn numbered_co_word(mut number: usize) -> String {
        let mut suffix = [b'a'; 3];
        for byte in suffix.iter_mut().rev() {
            *byte += (number % 26) as u8;
            number /= 26;
        }
        format!("co{}", std::str::from_utf8(&suffix).unwrap())
    }

    #[test]
    fn prefix_lookup_handles_co_pro_hits_misses_and_strict_extensions() {
        let candidates = prefix_candidates("co", "", 16).unwrap();
        assert!(!candidates.is_empty());
        assert!(candidates.iter().all(|word| {
            word.text.starts_with("co") && word.text.len() > "co".len() && word.text != "co"
        }));

        let candidates = prefix_candidates("pro", "", 16).unwrap();
        assert!(!candidates.is_empty());
        assert!(candidates.iter().all(|word| {
            word.text.starts_with("pro") && word.text.len() > "pro".len() && word.text != "pro"
        }));

        assert_eq!(prefix_candidates("zzzz", "", 16), Some(Vec::new()));
        assert_eq!(prefix_candidates("c", "", 16), None);
    }

    #[test]
    fn full_matching_range_is_scored_before_top_k_truncation() {
        let ranked = prefix_candidates("co", "please install ", 16).unwrap();
        assert_eq!(ranked.len(), 16);
        assert_eq!(ranked[0].text, "could");
        assert_eq!(ranked[0].rank, 0);
        assert!(ranked
            .iter()
            .enumerate()
            .all(|(index, candidate)| candidate.rank == index as u8));

        let mut lexical = Vec::new();
        for asset in bundled_candidate_assets() {
            collect_prefix_candidates(asset, "co", &mut lexical).unwrap();
        }
        lexical.sort_unstable_by(|left, right| {
            super::compare_canonical_tokens(left.token, right.token)
        });
        lexical.dedup_by(|left, right| left.token.eq_ignore_ascii_case(right.token));
        let lexical_first: Vec<_> = lexical
            .into_iter()
            .take(16)
            .map(|candidate| candidate.token)
            .collect();
        assert!(!lexical_first.contains(&"could"));
        assert!(ranked
            .iter()
            .any(|candidate| !lexical_first.contains(&candidate.text.as_str())));
        assert_eq!(
            prefix_candidates("co", "please install ", usize::MAX),
            Some(ranked)
        );
    }

    #[test]
    fn lookup_is_case_insensitive_and_deduplicates_code_and_general_tokens() {
        let too_long = format!("co{}", "a".repeat(64));
        let code = encode_asset(vec![
            unigram("co"),
            unigram("cohere"),
            unigram("company"),
            unigram(&too_long),
        ]);
        let general = encode_asset(vec![unigram("cohere"), unigram("computer")]);
        let result = prefix_candidates_from_assets("CO", "", 16, assets(&code, &general)).unwrap();

        assert!(contains_token(&result, "cohere"));
        assert!(!contains_token(&result, "co"));
        assert!(!contains_token(&result, &too_long));
        assert_eq!(
            result.iter().filter(|word| word.text == "cohere").count(),
            1
        );
        assert!(result.iter().all(|word| word.text.starts_with("co")));
    }

    #[test]
    fn prefix_sources_preserve_single_origins_and_choose_the_dominant_duplicate_model() {
        let code_only_asset = encode_asset(vec![unigram("codeonly")]);
        let empty = empty_asset();
        let code_only =
            prefix_candidates_from_assets("co", "", 16, assets(&code_only_asset, &empty)).unwrap();
        assert_eq!(code_only.len(), 1);
        assert_eq!(code_only[0].text, "codeonly");
        assert_eq!(code_only[0].source, SuggestionSource::Oasst2Code);

        let general_only_asset = encode_asset(vec![unigram("generalonly")]);
        let empty = empty_asset();
        let general_only =
            prefix_candidates_from_assets("ge", "", 16, assets(&empty, &general_only_asset))
                .unwrap();
        assert_eq!(general_only.len(), 1);
        assert_eq!(general_only[0].text, "generalonly");
        assert_eq!(general_only[0].source, SuggestionSource::Oasst2General);

        let code = encode_asset(vec![unigram("code"), unigram("could")]);
        let general = encode_asset(vec![unigram("code"), unigram("could")]);
        let duplicates =
            prefix_candidates_from_assets("co", "", 16, assets(&code, &general)).unwrap();
        let code_dominant = duplicates
            .iter()
            .find(|candidate| candidate.text == "code")
            .unwrap();
        assert_eq!(code_dominant.source, SuggestionSource::Oasst2Code);

        let general_dominant = duplicates
            .iter()
            .find(|candidate| candidate.text == "could")
            .unwrap();
        assert_eq!(general_dominant.source, SuggestionSource::Oasst2General);
    }

    #[test]
    fn next_word_uses_trigrams_when_present_without_bigram_fallback() {
        let code = encode_asset(vec![
            bigram("need", "weather"),
            trigram("we", "need", "'''"),
            trigram("we", "need", &"x".repeat(65)),
            trigram("we", "need", "code"),
            trigram("we", "need", "help"),
        ]);
        let general = empty_asset();
        let result =
            next_word_candidates_from_assets("WE NEED ", 16, assets(&code, &general)).unwrap();

        assert_eq!(result.len(), 2);
        assert!(contains_token(&result, "code"));
        assert!(contains_token(&result, "help"));
        assert!(!contains_token(&result, "weather"));
        assert!(result
            .iter()
            .all(|candidate| candidate.source == SuggestionSource::Oasst2Code));
    }

    #[test]
    fn next_word_falls_back_to_bigrams_when_trigrams_are_absent() {
        let code = encode_asset(vec![bigram("need", "coffee"), bigram("need", "help")]);
        let general = empty_asset();
        let result =
            next_word_candidates_from_assets("WE NEED ", 16, assets(&code, &general)).unwrap();

        assert_eq!(result.len(), 2);
        assert!(contains_token(&result, "coffee"));
        assert!(contains_token(&result, "help"));
        assert!(result
            .iter()
            .all(|candidate| candidate.source == SuggestionSource::Oasst2Code));
    }

    #[test]
    fn one_word_context_uses_bigram_candidates() {
        let code = empty_asset();
        let general = encode_asset(vec![bigram("please", "continue")]);
        let result =
            next_word_candidates_from_assets("PLEASE ", 16, assets(&code, &general)).unwrap();
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].text, "continue");
        assert_eq!(result[0].source, SuggestionSource::Oasst2General);
        assert_eq!(result[0].rank, 0);
    }

    #[test]
    fn malformed_or_ineligible_inputs_abstain_without_slicing_unchecked_data() {
        let code = encode_asset(vec![unigram("cohere")]);
        let general = empty_asset();
        assert_eq!(
            prefix_candidates_from_assets("éé", "", 16, assets(&code, &general)),
            None
        );
        assert_eq!(
            prefix_candidates_from_assets(&"c".repeat(65), "", 16, assets(&code, &general)),
            None
        );
        assert_eq!(
            next_word_candidates_from_assets("💥 ", 16, assets(&code, &general)),
            None
        );

        let malformed = encode_asset(vec!["U\tcohere\tbad-count".to_owned()]);
        assert_eq!(
            prefix_candidates_from_assets("co", "", 16, assets(&malformed, &general)),
            None
        );

        let mut bad_index = code.1.clone();
        bad_index[..4].copy_from_slice(&u32::MAX.to_le_bytes());
        let bad_index_asset = (code.0.clone(), bad_index);
        assert_eq!(
            prefix_candidates_from_assets("co", "", 16, assets(&bad_index_asset, &general)),
            None
        );
    }

    #[test]
    fn incomplete_indexes_abstain_when_first_middle_or_last_rows_are_omitted() {
        let code = encode_asset(vec![
            unigram("cohere"),
            unigram("coconut"),
            unigram("computer"),
        ]);
        let general = empty_asset();

        let omitted_first = (code.0.clone(), code.1[4..].to_vec());
        assert_eq!(
            prefix_candidates_from_assets("co", "", 16, assets(&omitted_first, &general)),
            None
        );

        let mut omitted_middle_index = Vec::new();
        omitted_middle_index.extend_from_slice(&code.1[..4]);
        omitted_middle_index.extend_from_slice(&code.1[8..]);
        let omitted_middle = (code.0.clone(), omitted_middle_index);
        assert_eq!(
            prefix_candidates_from_assets("co", "", 16, assets(&omitted_middle, &general)),
            None
        );

        let omitted_last = (code.0.clone(), code.1[..code.1.len() - 4].to_vec());
        assert_eq!(
            prefix_candidates_from_assets("co", "", 16, assets(&omitted_last, &general)),
            None
        );
    }

    #[test]
    fn matching_range_scan_is_capped_at_2048_records_per_source_and_kind() {
        let rows: Vec<_> = (0..=MAX_ENUMERATION_SCAN_RECORDS)
            .map(numbered_co_word)
            .map(|word| unigram(&word))
            .collect();
        let (table, index) = encode_asset(rows);
        let asset = CandidateAsset {
            table: &table,
            index: &index,
            source: AssetOrigin::Code,
        };

        let exactly_capped = encode_asset(
            (0..MAX_ENUMERATION_SCAN_RECORDS)
                .map(numbered_co_word)
                .map(|word| unigram(&word))
                .collect(),
        );
        let exactly_capped_asset = CandidateAsset {
            table: &exactly_capped.0,
            index: &exactly_capped.1,
            source: AssetOrigin::Code,
        };
        let mut candidates = Vec::new();
        collect_prefix_candidates(exactly_capped_asset, "co", &mut candidates).unwrap();
        assert_eq!(candidates.len(), MAX_ENUMERATION_SCAN_RECORDS);

        let mut candidates = Vec::new();
        assert_eq!(
            collect_prefix_candidates(asset, "co", &mut candidates),
            None
        );
        assert!(candidates.is_empty());

        let trigram_rows: Vec<_> = (0..=MAX_ENUMERATION_SCAN_RECORDS)
            .map(numbered_co_word)
            .map(|word| trigram("we", "need", &word))
            .collect();
        let (table, index) = encode_asset(trigram_rows);
        let asset = CandidateAsset {
            table: &table,
            index: &index,
            source: AssetOrigin::Code,
        };
        let mut candidates = Vec::new();
        let mut matching_records_found = false;
        assert_eq!(
            collect_context_candidates(
                asset,
                b"T",
                &["we", "need"],
                2,
                &mut candidates,
                &mut matching_records_found,
            ),
            None
        );
    }

    #[test]
    fn result_order_is_repeatable_and_score_ties_use_lexical_order() {
        let first = prefix_candidates("co", "please install ", 16).unwrap();
        let second = prefix_candidates("co", "please install ", 16).unwrap();
        assert_eq!(first, second);

        let mut tied = [
            ScoredCandidate {
                token: "zebra",
                source: SuggestionSource::Oasst2Code,
                score: -1.0,
            },
            ScoredCandidate {
                token: "apple",
                source: SuggestionSource::Oasst2General,
                score: -1.0,
            },
            ScoredCandidate {
                token: "mango",
                source: SuggestionSource::Oasst2Code,
                score: -1.0,
            },
        ];
        sort_scored_candidates(&mut tied);
        assert_eq!(
            tied.map(|candidate| candidate.token),
            ["apple", "mango", "zebra"]
        );
    }

    #[test]
    fn index_rejects_records_that_are_not_sorted_by_kind_and_key() {
        let rows: [&[u8]; 2] = [b"U\tzebra\t5", b"U\tapple\t5"];
        let (table, index) = indexed_asset(&rows);
        assert!(!index_covers_table(&table, &index));

        let rows: [&[u8]; 2] = [b"B\tthe\tworld\t5", b"U\tapple\t5"];
        let (table, index) = indexed_asset(&rows);
        assert!(!index_covers_table(&table, &index));
    }
}
