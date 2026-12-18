//! Offline n-gram reranking for candidates in explicit, long coding contexts.
//!
//! The sorted TSV plus generated offset index are searched directly, so the
//! model is neither parsed nor allocated at runtime.

use std::cmp::Ordering;

use super::completion_policy::{
    bounded_completion_context, is_valid_completion, MAX_COMPLETION_CANDIDATES,
};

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
    let record_count = index.len() / 4;
    let mut low = 0;
    let mut high = record_count;

    while low < high {
        let middle = low + (high - low) / 2;
        let start = index_offset(index, middle);
        let end = if middle + 1 == record_count {
            table.len()
        } else {
            index_offset(index, middle + 1)
        };
        let record = &table[start..end - 1];
        match compare_record(record, kind, parts) {
            Ordering::Less => low = middle + 1,
            Ordering::Greater => high = middle,
            Ordering::Equal => return record_count_value(record),
        }
    }
    0
}

fn index_offset(index: &[u8], record_index: usize) -> usize {
    let start = record_index * 4;
    u32::from_le_bytes([
        index[start],
        index[start + 1],
        index[start + 2],
        index[start + 3],
    ]) as usize
}

fn compare_record(record: &[u8], kind: &[u8], parts: &[&str]) -> Ordering {
    let Some(kind_end) = record.iter().position(|byte| *byte == b'\t') else {
        return Ordering::Less;
    };
    let record_kind = &record[..kind_end];
    match kind_order(record_kind).cmp(&kind_order(kind)) {
        Ordering::Equal if record_kind == kind => {}
        ordering => return ordering,
    }

    let mut field_start = kind_end + 1;
    for part in parts {
        let Some(field_length) = record[field_start..].iter().position(|byte| *byte == b'\t')
        else {
            return Ordering::Less;
        };
        let actual = &record[field_start..field_start + field_length];
        match compare_token(actual, part) {
            Ordering::Equal => field_start += field_length + 1,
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

fn record_count_value(record: &[u8]) -> u32 {
    let count_start = record
        .iter()
        .rposition(|byte| *byte == b'\t')
        .map_or(record.len(), |position| position + 1);
    record[count_start..]
        .iter()
        .fold(0, |count, byte| count * 10 + u32::from(*byte - b'0'))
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
