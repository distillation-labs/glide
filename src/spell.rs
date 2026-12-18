//! Spell-check orchestration, from candidate selection through protocol output.
//!
//! The facade coordinates the native backend, conservative correction policy, and
//! byte-range-safe protocol report without exposing native or wire types to callers.

mod candidate_filter;
mod completion_policy;
mod completion_ranker;
mod correction_policy;
mod native_backend;
mod prediction_protocol;
#[allow(dead_code)] // The typed contracts are consumed by the prediction seam below.
mod prediction_types;
mod protocol_report;
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::error::Error as StdError;
use std::fmt;
use std::mem::size_of;

use candidate_filter::{is_candidate, recent_word_spans};
use completion_policy::{
    bounded_completion_context, complete_candidate, contextual_protected_completion,
    is_completion_prefix, is_valid_completion, select_completion,
    trailing_completion_prefix_and_context, MAX_COMPLETION_CANDIDATES, MAX_COMPLETION_WORD_BYTES,
};
use completion_ranker::{next_word_candidates, prefix_candidates, rank_candidate, RankedToken};
use correction_policy::{
    accept_suggestion, allows_native_lookup, exact_correction, ExactCorrection,
};
use native_backend::{NativeBackend, SpellBackend};
use prediction_types::{
    AdapterIdentity, Suggestion, SuggestionKind, SuggestionRequest, SuggestionSource, Surface,
    TextEdit,
};
use protocol_report::{apply_corrections, CheckReport, Correction, TextSpan};

const RECENT_WORD_LIMIT: usize = 16;

const COMPLETION_CACHE_LIMIT: usize = 64;

const SUGGESTION_CACHE_LIMIT: usize = 64;

const PREDICTION_CACHE_LIMIT: usize = 64;

const PREDICTION_PROVIDER_REVISION: &str =
    concat!("glide-", env!("CARGO_PKG_VERSION"), "-predict-v1");

#[allow(dead_code)] // The bounded cache is staged before a transport has callers.
const PREDICTION_CACHE_BYTES: usize = 1024 * 1024;

#[allow(dead_code)] // The bounded cache is staged before a transport has callers.
const PREDICTION_PROVIDER_CANDIDATE_LIMIT: usize = MAX_COMPLETION_CANDIDATES;

#[allow(dead_code)] // The bounded cache is staged before a transport has callers.
const PREDICTION_MERGED_CANDIDATE_LIMIT: usize = 48;

/// A safe reason why the prediction core returned no candidate.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(dead_code)] // The result contract is intentionally not wired to a CLI surface yet.
pub(crate) enum PredictionAbstainReason {
    /// The selected source had no usable result.
    NoCandidates,
    /// The request is outside the supported input shape for this source.
    UnsupportedInput,
    /// Correction policy intentionally protects this token from native lookup.
    ProtectedContext,
    /// A provider row failed source, shape, or policy validation.
    InvalidCandidate,
    /// A provider failed; the engine did not expose a partial invalid result.
    ProviderUnavailable,
    /// A candidate was well-formed but did not pass the existing correction policy.
    PolicyRejected,
    /// The kind remains disabled until its independent fixture gate passes.
    FeatureNotEnabled,
    /// The request is no longer identical to the current input snapshot.
    StaleRequest,
}

/// A bounded typed response tied to the exact request correlation and generation.
///
/// Candidate ranks are deterministic ordering only. They are not confidence or
/// permission to apply an edit; callers must revalidate candidates against the
/// current request at display and acceptance time.
#[derive(Clone, Debug, Eq, PartialEq)]
#[allow(dead_code, private_interfaces)] // Kept crate-private until the adapter transport is added.
pub(crate) struct SuggestionBatch {
    pub(crate) request_id: String,
    pub(crate) generation: u64,
    pub(crate) kind: SuggestionKind,
    pub(crate) candidates: Vec<Suggestion>,
    pub(crate) abstain_reason: Option<PredictionAbstainReason>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
#[allow(dead_code)] // Cache entries are only reachable through the staged predict API.
struct PredictionCandidate {
    text: String,
    source: SuggestionSource,
    rank: u8,
}

#[derive(Clone, Debug, Eq, PartialEq)]
#[allow(dead_code)] // Cache entries are only reachable through the staged predict API.
struct PredictionCacheKey {
    kind: SuggestionKind,
    anchor: std::ops::Range<usize>,
    anchor_text: String,
    context: String,
    configuration_revision: String,
    provider_revision: String,
    profile_revision: Option<u64>,
    adapter: prediction_types::AdapterIdentity,
    surface: prediction_types::Surface,
}

#[allow(dead_code)] // Cache entries are only reachable through the staged predict API.
impl PredictionCacheKey {
    fn for_request(request: &SuggestionRequest) -> Self {
        let anchor = request.anchor();
        let anchor_text = request
            .snapshot()
            .buffer()
            .get(anchor.clone())
            .expect("validated prediction request has a valid anchor")
            .to_owned();
        let snapshot = request.snapshot();
        Self {
            kind: request.kind(),
            anchor,
            anchor_text,
            context: request.context().to_owned(),
            configuration_revision: snapshot.configuration_revision().as_str().to_owned(),
            provider_revision: snapshot.provider_revision().as_str().to_owned(),
            profile_revision: snapshot.profile_revision(),
            adapter: snapshot.adapter(),
            surface: snapshot.surface(),
        }
    }

    fn retained_bytes(&self) -> usize {
        size_of::<Self>()
            .saturating_add(self.anchor_text.capacity())
            .saturating_add(self.context.capacity())
            .saturating_add(self.configuration_revision.capacity())
            .saturating_add(self.provider_revision.capacity())
    }
}

#[derive(Clone, Debug)]
#[allow(dead_code)] // Cache entries are only reachable through the staged predict API.
struct PredictionCacheEntry {
    key: PredictionCacheKey,
    candidates: Vec<PredictionCandidate>,
}

#[allow(dead_code)] // Cache entries are only reachable through the staged predict API.
impl PredictionCacheEntry {
    fn retained_bytes(&self) -> usize {
        self.key
            .retained_bytes()
            .saturating_add(size_of::<Self>())
            .saturating_add(self.candidates.capacity() * size_of::<PredictionCandidate>())
            .saturating_add(
                self.candidates
                    .iter()
                    .map(|candidate| candidate.text.capacity())
                    .sum::<usize>(),
            )
    }
}

/// FIFO candidate cache. It never retains a ready-to-apply edit or request ID.
#[allow(dead_code)] // Cache entries are only reachable through the staged predict API.
struct PredictionCandidateCache {
    entries: VecDeque<PredictionCacheEntry>,
    retained_bytes: usize,
}

#[allow(dead_code)] // Cache entries are only reachable through the staged predict API.
impl PredictionCandidateCache {
    fn new() -> Self {
        Self {
            entries: VecDeque::with_capacity(PREDICTION_CACHE_LIMIT),
            retained_bytes: size_of::<Self>()
                + PREDICTION_CACHE_LIMIT * size_of::<PredictionCacheEntry>(),
        }
    }

    fn get(&self, key: &PredictionCacheKey) -> Option<Vec<PredictionCandidate>> {
        self.entries
            .iter()
            .find(|entry| entry.key == *key)
            .map(|entry| entry.candidates.clone())
    }

    fn remove(&mut self, key: &PredictionCacheKey) {
        if let Some(position) = self.entries.iter().position(|entry| entry.key == *key) {
            if let Some(entry) = self.entries.remove(position) {
                self.retained_bytes = self.retained_bytes.saturating_sub(entry.retained_bytes());
            }
        }
    }

    fn insert(&mut self, key: PredictionCacheKey, candidates: Vec<PredictionCandidate>) {
        if candidates.is_empty() || candidates.len() > PREDICTION_MERGED_CANDIDATE_LIMIT {
            return;
        }

        let entry = PredictionCacheEntry { key, candidates };
        let entry_bytes = entry.retained_bytes();
        if let Some(position) = self
            .entries
            .iter()
            .position(|existing| existing.key == entry.key)
        {
            if let Some(existing) = self.entries.remove(position) {
                self.retained_bytes = self
                    .retained_bytes
                    .saturating_sub(existing.retained_bytes());
            }
        }

        while self.entries.len() >= PREDICTION_CACHE_LIMIT
            || self.retained_bytes.saturating_add(entry_bytes) > PREDICTION_CACHE_BYTES
        {
            let Some(oldest) = self.entries.pop_front() else {
                return;
            };
            self.retained_bytes = self.retained_bytes.saturating_sub(oldest.retained_bytes());
        }

        self.retained_bytes = self.retained_bytes.saturating_add(entry_bytes);
        self.entries.push_back(entry);
    }

    #[cfg(test)]
    fn contains(&self, key: &PredictionCacheKey) -> bool {
        self.entries.iter().any(|entry| entry.key == *key)
    }
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum SpellError {
    #[cfg(not(target_os = "macos"))]
    UnsupportedPlatform,
    InvalidNativeRange {
        location: usize,
        length: usize,
        expected_length: usize,
    },
    InvalidSuggestion(&'static str),
    PolicyFailure(&'static str),
}

impl fmt::Display for SpellError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            #[cfg(not(target_os = "macos"))]
            Self::UnsupportedPlatform => {
                formatter.write_str("the native spellchecker is only available on macOS")
            }
            Self::InvalidNativeRange {
                location,
                length,
                expected_length,
            } => write!(
                formatter,
                "spellchecker returned range {location}..{} for a {expected_length}-byte word",
                location.saturating_add(*length)
            ),
            Self::InvalidSuggestion(message) => {
                write!(
                    formatter,
                    "spellchecker returned an invalid suggestion: {message}"
                )
            }
            Self::PolicyFailure(message) => {
                write!(formatter, "spell correction policy failed: {message}")
            }
        }
    }
}

impl StdError for SpellError {}

impl From<SpellError> for crate::diagnostics::Error {
    fn from(error: SpellError) -> Self {
        Self::operation("spell check failed", error)
    }
}

/// Coordinates candidate selection, backend lookup, and correction policy.
pub(crate) struct SpellEngine<B: SpellBackend = NativeBackend> {
    backend: B,
    suggestion_cache: RefCell<HashMap<String, Option<String>>>,
    completion_cache: RefCell<HashMap<String, HashMap<String, Option<String>>>>,
    #[allow(dead_code)] // Used by the crate-private prediction API staged for adapters.
    prediction_cache: RefCell<PredictionCandidateCache>,
}

impl SpellEngine<NativeBackend> {
    /// Creates an engine backed by the platform spell checker.
    pub(crate) fn new() -> Self {
        Self::from_backend(NativeBackend::new())
    }
}

impl<B: SpellBackend> SpellEngine<B> {
    fn from_backend(backend: B) -> Self {
        Self {
            backend,
            suggestion_cache: RefCell::new(HashMap::new()),
            completion_cache: RefCell::new(HashMap::new()),
            prediction_cache: RefCell::new(PredictionCandidateCache::new()),
        }
    }

    #[cfg(test)]
    pub(crate) fn with_backend(backend: B) -> Self {
        Self::from_backend(backend)
    }

    fn cache_suggestion(&self, word: &str, suggestion: Option<String>) {
        let mut cache = self.suggestion_cache.borrow_mut();
        if cache.len() >= SUGGESTION_CACHE_LIMIT {
            cache.clear();
        }
        cache.insert(word.to_owned(), suggestion);
    }

    fn cache_completion(&self, context: &str, prefix: &str, completion: Option<String>) {
        let mut cache = self.completion_cache.borrow_mut();
        let cached_entries = cache.values().map(HashMap::len).sum::<usize>();
        if cached_entries >= COMPLETION_CACHE_LIMIT {
            cache.clear();
        }
        cache
            .entry(context.to_owned())
            .or_default()
            .insert(prefix.to_owned(), completion);
    }

    /// Returns the cached or newly accepted suggestion for one eligible word.
    fn accepted_suggestion(&self, word: &str) -> Result<Option<String>, SpellError> {
        if !is_candidate(word, false) {
            return Ok(None);
        }

        if let Some(suggestion) = self.suggestion_cache.borrow().get(word) {
            return Ok(suggestion.clone());
        }

        let suggestion = match exact_correction(word) {
            ExactCorrection::Accepted(suggestion) => {
                accept_suggestion(word, &suggestion)?.then_some(suggestion)
            }
            ExactCorrection::RejectedCapitalization => None,
            ExactCorrection::NotFound if !allows_native_lookup(word) => None,
            ExactCorrection::NotFound => {
                if let Some(suggestion) = self.backend.first_suggestion(word)? {
                    accept_suggestion(word, &suggestion)?.then_some(suggestion)
                } else {
                    None
                }
            }
        };

        self.cache_suggestion(word, suggestion.clone());
        Ok(suggestion)
    }

    /// Produces bounded, typed suggestions without changing the existing CLI APIs.
    ///
    /// All prediction kinds currently abstain until their individual fixture gates pass.
    /// This method has no access to the host's current buffer after the request
    /// is captured. Callers must still compare the request with their current
    /// snapshot and revalidate each edit before display or acceptance.
    #[allow(dead_code, private_interfaces)] // Consumed by a later adapter/transport phase.
    pub(crate) fn predict(&self, request: &SuggestionRequest) -> SuggestionBatch {
        suggestion_batch(
            request,
            Vec::new(),
            PredictionAbstainReason::FeatureNotEnabled,
        )
    }

    /// Rejects a result request if a newer host snapshot has already replaced it.
    #[allow(dead_code, private_interfaces)] // Used by adapters once prediction is transported.
    pub(crate) fn predict_if_fresh(
        &self,
        request: &SuggestionRequest,
        current: &SuggestionRequest,
    ) -> SuggestionBatch {
        if request.ensure_fresh_against(current).is_err() {
            return suggestion_batch(request, Vec::new(), PredictionAbstainReason::StaleRequest);
        }
        self.predict(request)
    }

    /// Runs the private, one-request JSONL prediction protocol for the Claude Mod host.
    pub(crate) fn run_prediction_jsonl<R, W>(
        &self,
        input: R,
        output: W,
    ) -> Result<(), crate::diagnostics::Error>
    where
        R: std::io::Read,
        W: std::io::Write,
    {
        prediction_protocol::run_jsonl_v1(
            input,
            output,
            PREDICTION_PROVIDER_REVISION,
            None,
            AdapterIdentity::ClaudeCodeMod,
            Surface::RunningTui,
            |request| self.predict(request),
        )
        .map_err(|error| crate::diagnostics::Error::operation("prediction protocol failed", error))
    }

    /// Exercises the typed prediction core in unit tests before its fixture gates pass.
    #[cfg(test)]
    fn predict_ungated(&self, request: &SuggestionRequest) -> SuggestionBatch {
        self.predict_inner(request)
    }

    #[allow(dead_code)] // Rooted in the staged crate-private predict API.
    fn predict_inner(&self, request: &SuggestionRequest) -> SuggestionBatch {
        if request.kind() == SuggestionKind::PhraseCompletion {
            return suggestion_batch(
                request,
                Vec::new(),
                PredictionAbstainReason::FeatureNotEnabled,
            );
        }

        let key = PredictionCacheKey::for_request(request);
        let cached = { self.prediction_cache.borrow().get(&key) };
        if let Some(cached) = cached {
            let materialized = materialize_prediction_candidates(request, cached);
            if !materialized.suggestions.is_empty() {
                return suggestion_batch(
                    request,
                    materialized.suggestions,
                    PredictionAbstainReason::NoCandidates,
                );
            }
            self.prediction_cache.borrow_mut().remove(&key);
        }

        let (candidates, no_candidate_reason) = self.prediction_candidates(request);
        let materialized = materialize_prediction_candidates(request, candidates);
        if !materialized.cacheable.is_empty() {
            self.prediction_cache
                .borrow_mut()
                .insert(key, materialized.cacheable.clone());
        }

        let reason = if materialized.suggestions.is_empty() {
            if materialized.invalid_candidate {
                PredictionAbstainReason::InvalidCandidate
            } else if materialized.protected_context {
                PredictionAbstainReason::ProtectedContext
            } else if materialized.policy_rejected {
                PredictionAbstainReason::PolicyRejected
            } else {
                no_candidate_reason
            }
        } else {
            PredictionAbstainReason::NoCandidates
        };
        suggestion_batch(request, materialized.suggestions, reason)
    }

    #[allow(dead_code)] // Rooted in the staged crate-private predict API.
    fn prediction_candidates(
        &self,
        request: &SuggestionRequest,
    ) -> (Vec<PredictionCandidate>, PredictionAbstainReason) {
        match request.kind() {
            SuggestionKind::Correction => self.correction_prediction_candidate(request),
            SuggestionKind::PrefixCompletion => self.prefix_prediction_candidates(request),
            SuggestionKind::NextWord => self.next_word_prediction_candidates(request),
            SuggestionKind::PhraseCompletion => {
                (Vec::new(), PredictionAbstainReason::FeatureNotEnabled)
            }
        }
    }

    #[allow(dead_code)] // Rooted in the staged crate-private predict API.
    fn correction_prediction_candidate(
        &self,
        request: &SuggestionRequest,
    ) -> (Vec<PredictionCandidate>, PredictionAbstainReason) {
        let expected = request
            .snapshot()
            .buffer()
            .get(request.anchor())
            .expect("validated correction request has a valid anchor");
        if !is_candidate(expected, false) {
            return (Vec::new(), PredictionAbstainReason::UnsupportedInput);
        }

        match exact_correction(expected) {
            ExactCorrection::Accepted(replacement) => (
                vec![PredictionCandidate {
                    text: replacement,
                    source: SuggestionSource::GlidePolicy,
                    rank: 0,
                }],
                PredictionAbstainReason::NoCandidates,
            ),
            ExactCorrection::RejectedCapitalization => {
                (Vec::new(), PredictionAbstainReason::PolicyRejected)
            }
            ExactCorrection::NotFound if !allows_native_lookup(expected) => {
                (Vec::new(), PredictionAbstainReason::ProtectedContext)
            }
            ExactCorrection::NotFound => match self.backend.first_suggestion(expected) {
                Ok(Some(replacement)) => (
                    vec![PredictionCandidate {
                        text: replacement,
                        source: SuggestionSource::NsspellChecker,
                        rank: 0,
                    }],
                    PredictionAbstainReason::NoCandidates,
                ),
                Ok(None) => (Vec::new(), PredictionAbstainReason::NoCandidates),
                Err(_) => (Vec::new(), PredictionAbstainReason::ProviderUnavailable),
            },
        }
    }

    #[allow(dead_code)] // Rooted in the staged crate-private predict API.
    fn prefix_prediction_candidates(
        &self,
        request: &SuggestionRequest,
    ) -> (Vec<PredictionCandidate>, PredictionAbstainReason) {
        let expected = request
            .snapshot()
            .buffer()
            .get(request.anchor())
            .expect("validated prefix request has a valid anchor");
        if let Some(completion) = contextual_protected_completion(expected, request.context()) {
            return (
                vec![PredictionCandidate {
                    text: completion,
                    source: SuggestionSource::GlidePolicy,
                    rank: 0,
                }],
                PredictionAbstainReason::NoCandidates,
            );
        }

        let mut invalid_native_row = false;
        let mut protected_candidate_filtered = false;
        let mut native_provider_unavailable = false;
        let native_candidates = match self
            .backend
            .completion_candidates_for_prefix_in_context(expected, request.context())
        {
            Ok(candidates) => candidates,
            Err(_) => {
                native_provider_unavailable = true;
                Vec::new()
            }
        };

        let native_candidates: Vec<String> = native_candidates
            .into_iter()
            .take(PREDICTION_PROVIDER_CANDIDATE_LIMIT)
            .filter_map(|candidate| {
                if is_valid_completion(expected, &candidate) {
                    if select_completion(expected, request.context(), Some(&candidate)).is_some() {
                        Some(candidate)
                    } else {
                        protected_candidate_filtered = true;
                        None
                    }
                } else {
                    invalid_native_row = true;
                    None
                }
            })
            .collect();

        let mut ordered_native = Vec::with_capacity(native_candidates.len());
        if let Some(preferred) = rank_candidate(expected, request.context(), &native_candidates) {
            ordered_native.push(preferred.to_owned());
        }
        for candidate in &native_candidates {
            if !ordered_native
                .iter()
                .any(|existing| existing.eq_ignore_ascii_case(candidate))
            {
                ordered_native.push(candidate.clone());
            }
        }

        let mut merged = Vec::with_capacity(PREDICTION_MERGED_CANDIDATE_LIMIT);
        for candidate in ordered_native {
            let rank = u8::try_from(merged.len()).expect("candidate cap fits in a u8");
            push_ranked_token(
                &mut merged,
                RankedToken {
                    text: candidate,
                    source: SuggestionSource::NsspellChecker,
                    rank,
                },
            );
        }

        let local_candidates = prefix_candidates(
            expected,
            request.context(),
            PREDICTION_PROVIDER_CANDIDATE_LIMIT,
        );
        let mut local_provider_unavailable = false;
        if let Some(candidates) = local_candidates {
            for candidate in candidates
                .into_iter()
                .take(PREDICTION_PROVIDER_CANDIDATE_LIMIT)
            {
                if select_completion(expected, request.context(), Some(&candidate.text)).is_some() {
                    push_ranked_token(&mut merged, candidate);
                } else {
                    protected_candidate_filtered = true;
                }
            }
        } else {
            local_provider_unavailable = true;
        }

        if merged.is_empty() {
            if let Some(completion) = select_completion(expected, request.context(), None) {
                push_ranked_token(
                    &mut merged,
                    RankedToken {
                        text: completion,
                        source: SuggestionSource::GlidePolicy,
                        rank: 0,
                    },
                );
            }
        }

        let merged = merged
            .into_iter()
            .take(PREDICTION_MERGED_CANDIDATE_LIMIT)
            .enumerate()
            .map(|(rank, candidate)| PredictionCandidate {
                text: candidate.text,
                source: candidate.source,
                rank: u8::try_from(rank).expect("merged candidate cap fits in a u8"),
            })
            .collect::<Vec<_>>();
        let reason = if merged.is_empty() && invalid_native_row {
            PredictionAbstainReason::InvalidCandidate
        } else if merged.is_empty() && protected_candidate_filtered {
            PredictionAbstainReason::ProtectedContext
        } else if merged.is_empty() && (native_provider_unavailable || local_provider_unavailable) {
            PredictionAbstainReason::ProviderUnavailable
        } else {
            PredictionAbstainReason::NoCandidates
        };
        (merged, reason)
    }

    #[allow(dead_code)] // Rooted in the staged crate-private predict API.
    fn next_word_prediction_candidates(
        &self,
        request: &SuggestionRequest,
    ) -> (Vec<PredictionCandidate>, PredictionAbstainReason) {
        match next_word_candidates(request.context(), PREDICTION_PROVIDER_CANDIDATE_LIMIT) {
            Some(candidates) => (
                candidates
                    .into_iter()
                    .take(PREDICTION_PROVIDER_CANDIDATE_LIMIT)
                    .map(|candidate| PredictionCandidate {
                        text: candidate.text,
                        source: candidate.source,
                        rank: candidate.rank,
                    })
                    .collect(),
                PredictionAbstainReason::NoCandidates,
            ),
            None => (Vec::new(), next_word_failure_reason(request.context())),
        }
    }

    /// Checks the most recent eligible words and returns safe, applicable corrections.
    pub(crate) fn check(&self, text: &str) -> Result<CheckReport, SpellError> {
        let spans = recent_word_spans(text, RECENT_WORD_LIMIT);
        let mut resolved = Vec::with_capacity(spans.len());
        let mut pending_words = Vec::new();
        let mut pending_indices = Vec::new();

        for span in spans {
            let Some(original) = text.get(span.range.clone()) else {
                return Err(SpellError::PolicyFailure(
                    "token scanner produced a non-boundary byte range",
                ));
            };

            if !is_candidate(original, false) {
                continue;
            }

            if let Some(suggestion) = self.suggestion_cache.borrow().get(original) {
                resolved.push((span, original.to_owned(), suggestion.clone()));
                continue;
            }

            match exact_correction(original) {
                ExactCorrection::Accepted(suggestion) => {
                    let suggestion =
                        accept_suggestion(original, &suggestion)?.then_some(suggestion);
                    self.cache_suggestion(original, suggestion.clone());
                    resolved.push((span, original.to_owned(), suggestion));
                }
                ExactCorrection::RejectedCapitalization => {
                    self.cache_suggestion(original, None);
                    resolved.push((span, original.to_owned(), None));
                }
                ExactCorrection::NotFound if !allows_native_lookup(original) => {
                    self.cache_suggestion(original, None);
                    resolved.push((span, original.to_owned(), None));
                }
                ExactCorrection::NotFound => {
                    pending_words.push(original);
                    pending_indices.push(resolved.len());
                    resolved.push((span, original.to_owned(), None));
                }
            }
        }

        if !pending_words.is_empty() {
            let suggestions = self.backend.first_suggestions(&pending_words)?;
            if suggestions.len() != pending_words.len() {
                return Err(SpellError::PolicyFailure(
                    "spell backend returned the wrong number of batch results",
                ));
            }

            for ((word, index), suggestion) in pending_words
                .into_iter()
                .zip(pending_indices)
                .zip(suggestions)
            {
                let suggestion = if let Some(suggestion) = suggestion {
                    accept_suggestion(word, &suggestion)?.then_some(suggestion)
                } else {
                    None
                };
                self.cache_suggestion(word, suggestion.clone());
                resolved[index].2 = suggestion;
            }
        }

        let corrections = resolved
            .into_iter()
            .filter_map(|(span, original, suggestion)| {
                suggestion.map(|replacement| Correction {
                    original,
                    replacement,
                    span,
                })
            })
            .collect::<Vec<_>>();
        let corrected_text = apply_corrections(text, &corrections)?;
        Ok(CheckReport {
            corrections,
            corrected_text,
        })
    }

    /// Returns corrections, preferring context-aware completion for a trailing partial word.
    pub(crate) fn suggest_prompt(&self, text: &str) -> Result<String, SpellError> {
        if let Some((prefix, context)) = trailing_completion_prefix_and_context(text) {
            if let Some(preceding_text) = text.strip_suffix(prefix) {
                let preceding_report = self.check(preceding_text)?;
                if !preceding_report.corrections.is_empty() {
                    let corrected_text = apply_corrections(text, &preceding_report.corrections)?;
                    return Ok(CheckReport {
                        corrections: preceding_report.corrections,
                        corrected_text,
                    }
                    .to_protocol_string());
                }

                if let ExactCorrection::Accepted(replacement) = exact_correction(prefix) {
                    if accept_suggestion(prefix, &replacement)? {
                        let corrections = vec![Correction {
                            original: prefix.to_owned(),
                            replacement,
                            span: TextSpan {
                                range: preceding_text.len()..text.len(),
                            },
                        }];
                        let corrected_text = apply_corrections(text, &corrections)?;
                        return Ok(CheckReport {
                            corrections,
                            corrected_text,
                        }
                        .to_protocol_string());
                    }
                }

                if let Some(completion) = self.complete_prompt_word_in_context(prefix, context)? {
                    return Ok(format!("COMPLETION {completion}\n"));
                }
            }
        }

        Ok(self.check(text)?.to_protocol_string())
    }

    /// Checks one complete prompt token using the same policy as full-text checks.
    pub(crate) fn suggest_prompt_word(&self, word: &str) -> Result<Option<String>, SpellError> {
        self.accepted_suggestion(word)
    }

    /// Returns a bounded native completion for an eligible partial word.
    pub(crate) fn complete_prompt_word(&self, prefix: &str) -> Result<Option<String>, SpellError> {
        self.complete_prompt_word_in_context(prefix, "")
    }

    /// Returns a bounded native completion using the most recent prompt context.
    pub(crate) fn complete_prompt_word_in_context(
        &self,
        prefix: &str,
        context: &str,
    ) -> Result<Option<String>, SpellError> {
        if !is_completion_prefix(prefix) || prefix.len() == MAX_COMPLETION_WORD_BYTES {
            return Ok(None);
        }

        let context = bounded_completion_context(context);
        if let Some(completion) = self
            .completion_cache
            .borrow()
            .get(context)
            .and_then(|prefixes| prefixes.get(prefix))
        {
            return Ok(completion.clone());
        }

        let completion =
            if let Some(technical_completion) = contextual_protected_completion(prefix, context) {
                Some(technical_completion)
            } else {
                let native_candidates = self
                    .backend
                    .completion_candidates_for_prefix_in_context(prefix, context)?;
                let native_candidate = rank_candidate(prefix, context, &native_candidates);
                select_completion(prefix, context, native_candidate)
            };
        self.cache_completion(context, prefix, completion.clone());
        Ok(completion)
    }
}

#[allow(dead_code)] // Rooted in the staged crate-private predict API.
fn suggestion_batch(
    request: &SuggestionRequest,
    candidates: Vec<Suggestion>,
    abstain_reason: PredictionAbstainReason,
) -> SuggestionBatch {
    let abstain_reason = candidates.is_empty().then_some(abstain_reason);
    SuggestionBatch {
        request_id: request.snapshot().request_id().as_str().to_owned(),
        generation: request.snapshot().buffer_generation(),
        kind: request.kind(),
        candidates,
        abstain_reason,
    }
}

#[allow(dead_code)] // Rooted in the staged crate-private predict API.
fn push_ranked_token(candidates: &mut Vec<RankedToken>, candidate: RankedToken) {
    if candidates.len() >= PREDICTION_MERGED_CANDIDATE_LIMIT
        || candidates
            .iter()
            .any(|existing| existing.text.eq_ignore_ascii_case(&candidate.text))
    {
        return;
    }
    candidates.push(candidate);
}

fn next_word_failure_reason(context: &str) -> PredictionAbstainReason {
    let bounded_context = bounded_completion_context(context);
    if bounded_context
        .bytes()
        .any(|byte| byte.is_ascii_alphabetic() || byte == b'\'')
    {
        // The ranker's context parser accepts these bytes as token content. A
        // `None` result after this check therefore signals an unavailable or
        // unusable asset/index rather than an unsupported input shape.
        PredictionAbstainReason::ProviderUnavailable
    } else {
        PredictionAbstainReason::UnsupportedInput
    }
}

#[allow(dead_code)] // Rooted in the staged crate-private predict API.
struct MaterializedPredictionCandidates {
    suggestions: Vec<Suggestion>,
    cacheable: Vec<PredictionCandidate>,
    invalid_candidate: bool,
    protected_context: bool,
    policy_rejected: bool,
}

#[derive(Clone, Copy)]
#[allow(dead_code)] // Rooted in the staged crate-private predict API.
enum CandidateRejection {
    Invalid,
    Protected,
    Policy,
}

#[allow(dead_code)] // Rooted in the staged crate-private predict API.
fn materialize_prediction_candidates(
    request: &SuggestionRequest,
    mut candidates: Vec<PredictionCandidate>,
) -> MaterializedPredictionCandidates {
    candidates.sort_by_key(|candidate| candidate.rank);
    let mut result = MaterializedPredictionCandidates {
        suggestions: Vec::with_capacity(candidates.len()),
        cacheable: Vec::with_capacity(candidates.len()),
        invalid_candidate: false,
        protected_context: false,
        policy_rejected: false,
    };

    for candidate in candidates
        .into_iter()
        .take(PREDICTION_MERGED_CANDIDATE_LIMIT)
    {
        match materialize_prediction_candidate(request, &candidate) {
            Ok(suggestion) if suggestion.validate_for(request).is_ok() => {
                result.suggestions.push(Suggestion::new(
                    suggestion.kind(),
                    suggestion.source(),
                    suggestion.edit().clone(),
                    u8::try_from(result.suggestions.len())
                        .expect("merged candidate cap fits in a u8"),
                ));
                result.cacheable.push(candidate);
            }
            Ok(_) | Err(CandidateRejection::Invalid) => result.invalid_candidate = true,
            Err(CandidateRejection::Protected) => result.protected_context = true,
            Err(CandidateRejection::Policy) => result.policy_rejected = true,
        }
    }
    result
}

#[allow(dead_code)] // Rooted in the staged crate-private predict API.
fn materialize_prediction_candidate(
    request: &SuggestionRequest,
    candidate: &PredictionCandidate,
) -> Result<Suggestion, CandidateRejection> {
    let snapshot = request.snapshot();
    let anchor = request.anchor();
    let expected = snapshot
        .buffer()
        .get(anchor.clone())
        .ok_or(CandidateRejection::Invalid)?;

    let replacement = match request.kind() {
        SuggestionKind::Correction => {
            if !is_candidate(expected, false) {
                return Err(CandidateRejection::Invalid);
            }
            match candidate.source {
                SuggestionSource::GlidePolicy => match exact_correction(expected) {
                    ExactCorrection::Accepted(expected_replacement)
                        if expected_replacement == candidate.text => {}
                    ExactCorrection::RejectedCapitalization => {
                        return Err(CandidateRejection::Policy);
                    }
                    ExactCorrection::Accepted(_) | ExactCorrection::NotFound => {
                        return Err(CandidateRejection::Invalid);
                    }
                },
                SuggestionSource::NsspellChecker => {
                    if !allows_native_lookup(expected) {
                        return Err(CandidateRejection::Protected);
                    }
                }
                SuggestionSource::Oasst2General
                | SuggestionSource::Oasst2Code
                | SuggestionSource::ProfileUser => return Err(CandidateRejection::Invalid),
            }
            match accept_suggestion(expected, &candidate.text) {
                Ok(true) => candidate.text.clone(),
                Ok(false) => return Err(CandidateRejection::Policy),
                Err(_) => return Err(CandidateRejection::Invalid),
            }
        }
        SuggestionKind::PrefixCompletion => {
            if candidate.source == SuggestionSource::GlidePolicy {
                if select_completion(expected, request.context(), None).as_deref()
                    != Some(candidate.text.as_str())
                {
                    return Err(CandidateRejection::Invalid);
                }
            } else {
                if !matches!(
                    candidate.source,
                    SuggestionSource::NsspellChecker
                        | SuggestionSource::Oasst2General
                        | SuggestionSource::Oasst2Code
                ) {
                    return Err(CandidateRejection::Invalid);
                }
                if select_completion(expected, request.context(), Some(&candidate.text)).is_none() {
                    return Err(CandidateRejection::Protected);
                }
            }
            complete_candidate(expected, &candidate.text).ok_or(CandidateRejection::Invalid)?
        }
        SuggestionKind::NextWord => {
            if !matches!(
                candidate.source,
                SuggestionSource::Oasst2General | SuggestionSource::Oasst2Code
            ) {
                return Err(CandidateRejection::Invalid);
            }
            let preceding = snapshot.buffer()[..snapshot.cursor_byte()]
                .chars()
                .next_back();
            let separator = if preceding.is_some_and(char::is_whitespace) {
                ""
            } else {
                " "
            };
            format!("{separator}{}", candidate.text)
        }
        SuggestionKind::PhraseCompletion => return Err(CandidateRejection::Invalid),
    };

    Ok(Suggestion::new(
        request.kind(),
        candidate.source,
        TextEdit::new(anchor, expected, replacement),
        candidate.rank,
    ))
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::VecDeque;

    use super::{
        next_word_failure_reason, PredictionAbstainReason, PredictionCacheKey, SpellBackend,
        SpellEngine, SpellError,
    };
    use crate::spell::completion_policy::MAX_COMPLETION_WORD_BYTES;
    use crate::spell::correction_policy::MAX_WORD_BYTES;
    use crate::spell::prediction_types::{
        AdapterIdentity, InputSnapshot, RequestId, Revision, SuggestionKind, SuggestionRequest,
        SuggestionSource, Surface, ValidationError,
    };

    struct FakeBackend {
        responses: RefCell<VecDeque<Result<Option<String>, SpellError>>>,
        calls: RefCell<Vec<String>>,
    }

    impl FakeBackend {
        fn new(responses: impl IntoIterator<Item = Result<Option<String>, SpellError>>) -> Self {
            Self {
                responses: RefCell::new(responses.into_iter().collect()),
                calls: RefCell::new(Vec::new()),
            }
        }
    }

    impl SpellBackend for FakeBackend {
        fn first_suggestion(&self, word: &str) -> Result<Option<String>, SpellError> {
            self.calls.borrow_mut().push(word.to_owned());
            self.responses.borrow_mut().pop_front().unwrap_or(Ok(None))
        }
    }

    #[derive(Default)]
    struct FakePredictionBackend {
        correction_responses: RefCell<VecDeque<Result<Option<String>, SpellError>>>,
        completion_responses: RefCell<VecDeque<Result<Vec<String>, SpellError>>>,
        correction_calls: RefCell<Vec<String>>,
        completion_calls: RefCell<Vec<(String, String)>>,
    }

    impl SpellBackend for FakePredictionBackend {
        fn first_suggestion(&self, word: &str) -> Result<Option<String>, SpellError> {
            self.correction_calls.borrow_mut().push(word.to_owned());
            self.correction_responses
                .borrow_mut()
                .pop_front()
                .unwrap_or(Ok(None))
        }

        fn completion_candidates_for_prefix_in_context(
            &self,
            prefix: &str,
            context: &str,
        ) -> Result<Vec<String>, SpellError> {
            self.completion_calls
                .borrow_mut()
                .push((prefix.to_owned(), context.to_owned()));
            self.completion_responses
                .borrow_mut()
                .pop_front()
                .unwrap_or(Ok(Vec::new()))
        }
    }

    fn prediction_request(
        kind: SuggestionKind,
        buffer: &str,
        cursor_byte: usize,
        anchor: std::ops::Range<usize>,
        context: &str,
    ) -> SuggestionRequest {
        prediction_request_with_revisions(
            kind,
            buffer,
            cursor_byte,
            anchor,
            context,
            "request-1",
            1,
            "provider-1",
            "config-1",
            Some(1),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn prediction_request_with_revisions(
        kind: SuggestionKind,
        buffer: &str,
        cursor_byte: usize,
        anchor: std::ops::Range<usize>,
        context: &str,
        request_id: &str,
        generation: u64,
        provider_revision: &str,
        configuration_revision: &str,
        profile_revision: Option<u64>,
    ) -> SuggestionRequest {
        let snapshot = InputSnapshot::new(
            buffer,
            cursor_byte,
            RequestId::new(request_id).unwrap(),
            generation,
            profile_revision,
            Revision::new(provider_revision).unwrap(),
            Revision::new(configuration_revision).unwrap(),
            AdapterIdentity::Zle,
            Surface::ShellPrompt,
        )
        .unwrap();
        SuggestionRequest::new(kind, snapshot, anchor, context).unwrap()
    }

    #[test]
    fn every_prediction_kind_stays_disabled_until_its_fixture_gate_passes() {
        let engine = SpellEngine::with_backend(FakePredictionBackend::default());
        let requests = [
            prediction_request(SuggestionKind::Correction, "teh", 3, 0..3, ""),
            prediction_request(SuggestionKind::PrefixCompletion, "co", 2, 0..2, ""),
            prediction_request(SuggestionKind::NextWord, "hello ", 6, 6..6, "hello "),
            prediction_request(SuggestionKind::PhraseCompletion, "hello", 5, 5..5, "hello"),
        ];

        for request in &requests {
            for batch in [
                engine.predict(request),
                engine.predict_if_fresh(request, request),
            ] {
                assert!(batch.candidates.is_empty());
                assert_eq!(batch.kind, request.kind());
                assert_eq!(
                    batch.abstain_reason,
                    Some(PredictionAbstainReason::FeatureNotEnabled)
                );
            }
        }
        assert!(engine.backend.correction_calls.borrow().is_empty());
        assert!(engine.backend.completion_calls.borrow().is_empty());
    }

    #[test]
    fn typed_prediction_correction_uses_the_exact_map_and_glide_source() {
        let engine = SpellEngine::with_backend(FakePredictionBackend::default());
        let request = prediction_request(SuggestionKind::Correction, "teh", 3, 0..3, "");

        let batch = engine.predict_ungated(&request);

        assert_eq!(batch.request_id, "request-1");
        assert_eq!(batch.generation, 1);
        assert_eq!(batch.kind, SuggestionKind::Correction);
        assert_eq!(batch.abstain_reason, None);
        assert_eq!(batch.candidates.len(), 1);
        assert_eq!(batch.candidates[0].source(), SuggestionSource::GlidePolicy);
        assert_eq!(batch.candidates[0].edit().range(), 0..3);
        assert_eq!(batch.candidates[0].edit().expected(), "teh");
        assert_eq!(batch.candidates[0].edit().replacement(), "the");
        assert_eq!(batch.candidates[0].validate_for(&request), Ok(()));
        assert!(engine.backend.correction_calls.borrow().is_empty());
    }

    #[test]
    fn typed_prediction_uses_native_correction_and_abstains_for_protected_terms() {
        let backend = FakePredictionBackend::default();
        backend
            .correction_responses
            .borrow_mut()
            .push_back(Ok(Some("separate".into())));
        let engine = SpellEngine::with_backend(backend);
        let native_request =
            prediction_request(SuggestionKind::Correction, "seperate", 8, 0..8, "");

        let native_batch = engine.predict_ungated(&native_request);
        assert_eq!(native_batch.candidates.len(), 1);
        assert_eq!(
            native_batch.candidates[0].source(),
            SuggestionSource::NsspellChecker
        );
        assert_eq!(native_batch.candidates[0].edit().replacement(), "separate");
        assert_eq!(
            native_batch.candidates[0].validate_for(&native_request),
            Ok(())
        );

        let protected_request =
            prediction_request(SuggestionKind::Correction, "webpack", 7, 0..7, "");
        let protected_batch = engine.predict_ungated(&protected_request);
        assert!(protected_batch.candidates.is_empty());
        assert_eq!(
            protected_batch.abstain_reason,
            Some(PredictionAbstainReason::ProtectedContext)
        );
        assert_eq!(
            engine.backend.correction_calls.borrow().as_slice(),
            ["seperate"]
        );
    }

    #[test]
    fn typed_prediction_abstains_on_backend_errors_and_invalid_correction_rows() {
        let backend = FakePredictionBackend::default();
        backend
            .correction_responses
            .borrow_mut()
            .push_back(Err(SpellError::InvalidSuggestion("backend unavailable")));
        let engine = SpellEngine::with_backend(backend);
        let request = prediction_request(SuggestionKind::Correction, "seperate", 8, 0..8, "");

        let batch = engine.predict_ungated(&request);
        assert!(batch.candidates.is_empty());
        assert_eq!(
            batch.abstain_reason,
            Some(PredictionAbstainReason::ProviderUnavailable)
        );

        let backend = FakePredictionBackend::default();
        backend
            .correction_responses
            .borrow_mut()
            .push_back(Ok(Some("café".into())));
        let engine = SpellEngine::with_backend(backend);
        let batch = engine.predict_ungated(&request);
        assert!(batch.candidates.is_empty());
        assert_eq!(
            batch.abstain_reason,
            Some(PredictionAbstainReason::InvalidCandidate)
        );

        let backend = FakePredictionBackend::default();
        backend
            .completion_responses
            .borrow_mut()
            .push_back(Err(SpellError::InvalidSuggestion("completion unavailable")));
        let engine = SpellEngine::with_backend(backend);
        let prefix_request =
            prediction_request(SuggestionKind::PrefixCompletion, "zzzz", 4, 0..4, "");
        let batch = engine.predict_ungated(&prefix_request);
        assert!(batch.candidates.is_empty());
        assert_eq!(
            batch.abstain_reason,
            Some(PredictionAbstainReason::ProviderUnavailable)
        );
    }

    #[test]
    fn typed_prefix_uses_local_oasst_candidates_when_native_completion_fails() {
        let backend = FakePredictionBackend::default();
        backend
            .completion_responses
            .borrow_mut()
            .push_back(Err(SpellError::InvalidSuggestion("completion unavailable")));
        let engine = SpellEngine::with_backend(backend);
        let request = prediction_request(SuggestionKind::PrefixCompletion, "co", 2, 0..2, "");

        let batch = engine.predict_ungated(&request);

        assert!(!batch.candidates.is_empty());
        assert!(batch.candidates.iter().any(|candidate| matches!(
            candidate.source(),
            SuggestionSource::Oasst2Code | SuggestionSource::Oasst2General
        )));
        assert!(batch
            .candidates
            .iter()
            .all(|candidate| candidate.validate_for(&request).is_ok()));
        assert_eq!(
            engine.backend.completion_calls.borrow().as_slice(),
            [("co".into(), "".into())]
        );
    }

    #[test]
    fn next_word_failure_reason_distinguishes_context_from_provider_failure() {
        assert_eq!(
            next_word_failure_reason("  💥  "),
            PredictionAbstainReason::UnsupportedInput
        );
        assert_eq!(
            next_word_failure_reason("hello "),
            PredictionAbstainReason::ProviderUnavailable
        );

        let engine = SpellEngine::with_backend(FakePredictionBackend::default());
        let request = prediction_request(SuggestionKind::NextWord, "", 0, 0..0, "");
        let batch = engine.predict_ungated(&request);
        assert!(batch.candidates.is_empty());
        assert_eq!(
            batch.abstain_reason,
            Some(PredictionAbstainReason::UnsupportedInput)
        );
    }

    #[test]
    fn typed_prefix_preserves_the_existing_contextual_protected_term_policy() {
        let engine = SpellEngine::with_backend(FakePredictionBackend::default());
        let request = prediction_request(
            SuggestionKind::PrefixCompletion,
            "install qdr",
            11,
            8..11,
            "install ",
        );

        let batch = engine.predict_ungated(&request);

        assert_eq!(batch.candidates.len(), 1);
        assert_eq!(batch.candidates[0].source(), SuggestionSource::GlidePolicy);
        assert_eq!(batch.candidates[0].edit().replacement(), "qdrant");
        assert_eq!(batch.candidates[0].validate_for(&request), Ok(()));
        assert!(engine.backend.completion_calls.borrow().is_empty());
    }

    #[test]
    fn typed_prefix_merges_native_and_oasst_candidates_with_valid_provenance() {
        let local = super::completion_ranker::prefix_candidates("co", "", 16)
            .expect("bundled prefix index is available");
        let duplicate = local
            .iter()
            .find(|candidate| candidate.text != "computer")
            .expect("there is a local token besides computer")
            .text
            .clone();
        let backend = FakePredictionBackend::default();
        backend.completion_responses.borrow_mut().push_back(Ok(vec![
            "computer".into(),
            duplicate.clone(),
            "c-ommand".into(),
            "co".into(),
        ]));
        let engine = SpellEngine::with_backend(backend);
        let request = prediction_request(SuggestionKind::PrefixCompletion, "co", 2, 0..2, "");

        let batch = engine.predict_ungated(&request);

        let native = batch
            .candidates
            .iter()
            .find(|candidate| candidate.edit().replacement() == "computer")
            .expect("native candidate retained");
        assert_eq!(native.source(), SuggestionSource::NsspellChecker);
        let duplicate_rows = batch
            .candidates
            .iter()
            .filter(|candidate| candidate.edit().replacement() == duplicate)
            .collect::<Vec<_>>();
        assert_eq!(duplicate_rows.len(), 1);
        assert_eq!(duplicate_rows[0].source(), SuggestionSource::NsspellChecker);
        assert!(batch.candidates.iter().any(|candidate| matches!(
            candidate.source(),
            SuggestionSource::Oasst2Code | SuggestionSource::Oasst2General
        )));
        assert!(batch.candidates.iter().all(|candidate| {
            candidate.edit().replacement().starts_with("co")
                && candidate.edit().replacement().len() > 2
                && candidate.validate_for(&request).is_ok()
        }));
        assert_eq!(
            engine.backend.completion_calls.borrow().as_slice(),
            [("co".into(), "".into())]
        );
    }

    #[test]
    fn typed_next_word_builds_exact_separator_from_the_current_snapshot() {
        let engine = SpellEngine::with_backend(FakePredictionBackend::default());
        let without_separator =
            prediction_request(SuggestionKind::NextWord, "hello", 5, 5..5, "hello");
        let with_separator =
            prediction_request(SuggestionKind::NextWord, "hello ", 6, 6..6, "hello ");

        let without_batch = engine.predict_ungated(&without_separator);
        let with_batch = engine.predict_ungated(&with_separator);

        let spaced = without_batch
            .candidates
            .iter()
            .find(|candidate| candidate.edit().replacement() == " world")
            .expect("missing separator is inserted before the predicted word");
        let unspaced = with_batch
            .candidates
            .iter()
            .find(|candidate| candidate.edit().replacement() == "world")
            .expect("existing whitespace is not duplicated");
        assert!(matches!(
            spaced.source(),
            SuggestionSource::Oasst2Code | SuggestionSource::Oasst2General
        ));
        assert_eq!(spaced.edit().range(), 5..5);
        assert_eq!(spaced.edit().expected(), "");
        assert_eq!(spaced.validate_for(&without_separator), Ok(()));
        assert_eq!(unspaced.edit().range(), 6..6);
        assert_eq!(unspaced.edit().expected(), "");
        assert_eq!(unspaced.validate_for(&with_separator), Ok(()));
    }

    #[test]
    fn typed_prediction_rejects_invalid_and_stale_requests_without_backend_work() {
        let snapshot = InputSnapshot::new(
            "seperate",
            8,
            RequestId::new("request-1").unwrap(),
            1,
            Some(1),
            Revision::new("provider-1").unwrap(),
            Revision::new("config-1").unwrap(),
            AdapterIdentity::Zle,
            Surface::ShellPrompt,
        )
        .unwrap();
        assert_eq!(
            SuggestionRequest::new(SuggestionKind::Correction, snapshot, 0..0, ""),
            Err(ValidationError::InvalidAnchorForKind)
        );

        let engine = SpellEngine::with_backend(FakePredictionBackend::default());
        let original = prediction_request(SuggestionKind::Correction, "seperate", 8, 0..8, "");
        let current = prediction_request_with_revisions(
            SuggestionKind::Correction,
            "seperate",
            8,
            0..8,
            "",
            "request-1",
            2,
            "provider-1",
            "config-1",
            Some(1),
        );
        assert_eq!(
            original.ensure_fresh_against(&current),
            Err(ValidationError::StaleSnapshot)
        );

        let batch = engine.predict_if_fresh(&original, &current);
        assert!(batch.candidates.is_empty());
        assert_eq!(batch.request_id, "request-1");
        assert_eq!(batch.generation, 1);
        assert_eq!(
            batch.abstain_reason,
            Some(PredictionAbstainReason::StaleRequest)
        );
        assert!(engine.backend.correction_calls.borrow().is_empty());
    }

    #[test]
    fn phrase_completion_explicitly_abstains_until_its_fixture_gate_passes() {
        let engine = SpellEngine::with_backend(FakePredictionBackend::default());
        let request =
            prediction_request(SuggestionKind::PhraseCompletion, "hello", 5, 5..5, "hello");

        let batch = engine.predict_ungated(&request);

        assert!(batch.candidates.is_empty());
        assert_eq!(
            batch.abstain_reason,
            Some(PredictionAbstainReason::FeatureNotEnabled)
        );
        assert!(engine.backend.correction_calls.borrow().is_empty());
        assert!(engine.backend.completion_calls.borrow().is_empty());
    }

    #[test]
    fn prediction_cache_separates_revisions_but_refreshes_request_authority() {
        let backend = FakePredictionBackend::default();
        backend
            .correction_responses
            .borrow_mut()
            .extend((0..4).map(|_| Ok(Some("separate".into()))));
        let engine = SpellEngine::with_backend(backend);
        let first = prediction_request_with_revisions(
            SuggestionKind::Correction,
            "seperate",
            8,
            0..8,
            "",
            "request-1",
            1,
            "provider-1",
            "config-1",
            Some(1),
        );
        let first_batch = engine.predict_ungated(&first);
        let fresh_same_revision = prediction_request_with_revisions(
            SuggestionKind::Correction,
            "seperate",
            8,
            0..8,
            "",
            "request-2",
            2,
            "provider-1",
            "config-1",
            Some(1),
        );
        let fresh_batch = engine.predict_ungated(&fresh_same_revision);
        assert_eq!(first_batch.candidates.len(), 1);
        assert_eq!(fresh_batch.request_id, "request-2");
        assert_eq!(fresh_batch.generation, 2);
        assert_eq!(
            fresh_batch.candidates[0].validate_for(&fresh_same_revision),
            Ok(())
        );
        assert_eq!(engine.backend.correction_calls.borrow().len(), 1);

        for (request_id, provider, configuration, profile) in [
            ("request-3", "provider-2", "config-1", Some(1)),
            ("request-4", "provider-2", "config-2", Some(1)),
            ("request-5", "provider-2", "config-2", Some(2)),
        ] {
            let request = prediction_request_with_revisions(
                SuggestionKind::Correction,
                "seperate",
                8,
                0..8,
                "",
                request_id,
                3,
                provider,
                configuration,
                profile,
            );
            assert_eq!(engine.predict_ungated(&request).candidates.len(), 1);
        }
        assert_eq!(engine.backend.correction_calls.borrow().len(), 4);
    }

    #[test]
    fn prediction_cache_evicts_old_entries_within_both_plan_bounds() {
        let engine = SpellEngine::with_backend(FakePredictionBackend::default());
        let first = prediction_request_with_revisions(
            SuggestionKind::Correction,
            "teh",
            3,
            0..3,
            "",
            "request-0",
            0,
            "provider-1",
            "config-0",
            Some(1),
        );
        let first_key = PredictionCacheKey::for_request(&first);
        assert_eq!(engine.predict_ungated(&first).candidates.len(), 1);

        let mut last_key = first_key.clone();
        for index in 1..=super::PREDICTION_CACHE_LIMIT {
            let request = prediction_request_with_revisions(
                SuggestionKind::Correction,
                "teh",
                3,
                0..3,
                "",
                &format!("request-{index}"),
                index as u64,
                "provider-1",
                &format!("config-{index}"),
                Some(1),
            );
            last_key = PredictionCacheKey::for_request(&request);
            assert_eq!(engine.predict_ungated(&request).candidates.len(), 1);
        }

        let cache = engine.prediction_cache.borrow();
        assert_eq!(cache.entries.len(), super::PREDICTION_CACHE_LIMIT);
        assert!(cache.retained_bytes <= super::PREDICTION_CACHE_BYTES);
        assert!(!cache.contains(&first_key));
        assert!(cache.contains(&last_key));
    }

    #[test]
    fn prediction_cache_rebuilds_edits_for_the_current_snapshot() {
        let engine = SpellEngine::with_backend(FakePredictionBackend::default());
        let original = prediction_request_with_revisions(
            SuggestionKind::NextWord,
            "hello",
            5,
            5..5,
            "hello",
            "request-1",
            1,
            "provider-1",
            "config-1",
            Some(1),
        );
        let first_batch = engine.predict_ungated(&original);
        assert!(first_batch
            .candidates
            .iter()
            .any(|candidate| candidate.edit().replacement() == " world"));

        let current = prediction_request_with_revisions(
            SuggestionKind::NextWord,
            "hello ",
            5,
            5..5,
            "hello",
            "request-2",
            2,
            "provider-1",
            "config-1",
            Some(1),
        );
        let current_batch = engine.predict_ungated(&current);

        assert_eq!(current_batch.request_id, "request-2");
        assert_eq!(current_batch.generation, 2);
        assert!(current_batch
            .candidates
            .iter()
            .any(|candidate| candidate.edit().replacement() == " world"));
        assert!(current_batch
            .candidates
            .iter()
            .all(|candidate| candidate.validate_for(&current).is_ok()));
    }

    struct FakeCompletionBackend {
        responses: RefCell<VecDeque<Option<String>>>,
        calls: RefCell<Vec<String>>,
    }

    impl FakeCompletionBackend {
        fn new(responses: impl IntoIterator<Item = Option<String>>) -> Self {
            Self {
                responses: RefCell::new(responses.into_iter().collect()),
                calls: RefCell::new(Vec::new()),
            }
        }
    }

    impl SpellBackend for FakeCompletionBackend {
        fn first_suggestion(&self, _word: &str) -> Result<Option<String>, SpellError> {
            Ok(None)
        }

        fn completion_candidates_for_prefix(
            &self,
            prefix: &str,
        ) -> Result<Vec<String>, SpellError> {
            self.calls.borrow_mut().push(prefix.to_owned());
            Ok(self
                .responses
                .borrow_mut()
                .pop_front()
                .flatten()
                .into_iter()
                .collect())
        }
    }

    struct ContextualFakeCompletionBackend {
        calls: RefCell<Vec<(String, String)>>,
        spell_calls: RefCell<Vec<String>>,
    }

    impl SpellBackend for ContextualFakeCompletionBackend {
        fn first_suggestion(&self, word: &str) -> Result<Option<String>, SpellError> {
            self.spell_calls.borrow_mut().push(word.to_owned());
            Ok((word == "receiv").then(|| String::from("received")))
        }

        fn completion_candidates_for_prefix_in_context(
            &self,
            prefix: &str,
            context: &str,
        ) -> Result<Vec<String>, SpellError> {
            self.calls
                .borrow_mut()
                .push((context.to_owned(), prefix.to_owned()));
            Ok(match context {
                "please " => vec!["receive".into()],
                "try " => vec!["received".into()],
                _ => Vec::new(),
            })
        }
    }

    struct CorrectionFirstBackend {
        completion_calls: RefCell<Vec<String>>,
    }

    impl SpellBackend for CorrectionFirstBackend {
        fn first_suggestion(&self, word: &str) -> Result<Option<String>, SpellError> {
            Ok((word == "seperate").then(|| "separate".into()))
        }

        fn completion_candidates_for_prefix_in_context(
            &self,
            prefix: &str,
            _context: &str,
        ) -> Result<Vec<String>, SpellError> {
            self.completion_calls.borrow_mut().push(prefix.into());
            Ok(vec!["receive".into()])
        }
    }

    #[test]
    fn prompt_suggest_returns_corrections_without_also_completing() {
        let backend = CorrectionFirstBackend {
            completion_calls: RefCell::new(Vec::new()),
        };
        let engine = SpellEngine::with_backend(backend);

        let output = engine.suggest_prompt("seperate receiv").unwrap();
        assert!(output.starts_with("MESSAGE seperate separate "));
        assert!(output.contains("\nAPPLY separate receiv\n"));
        assert!(output
            .lines()
            .nth(2)
            .is_some_and(|line| line.starts_with("APPLY64 ")));
        assert!(!output.contains("COMPLETION"));
        assert!(engine.backend.completion_calls.borrow().is_empty());
    }

    #[test]
    fn prompt_suggest_skips_completion_lookup_for_exact_final_typos() {
        let backend = CorrectionFirstBackend {
            completion_calls: RefCell::new(Vec::new()),
        };
        let engine = SpellEngine::with_backend(backend);

        let output = engine.suggest_prompt("please teh").unwrap();
        assert!(output.starts_with("MESSAGE teh the "));
        assert!(output.contains("\nAPPLY please the\n"));
        assert!(engine.backend.completion_calls.borrow().is_empty());
    }

    #[test]
    fn prompt_suggest_completes_only_the_final_prefix_with_context() {
        let backend = ContextualFakeCompletionBackend {
            calls: RefCell::new(Vec::new()),
            spell_calls: RefCell::new(Vec::new()),
        };
        let engine = SpellEngine::with_backend(backend);

        assert_eq!(
            engine
                .suggest_prompt("earlier line\nplease receiv")
                .unwrap(),
            "COMPLETION receive\n"
        );
        assert_eq!(
            engine.backend.calls.borrow().as_slice(),
            [("please ".into(), "receiv".into())]
        );
        assert!(!engine
            .backend
            .spell_calls
            .borrow()
            .iter()
            .any(|word| word == "receiv"));
        assert_eq!(engine.suggest_prompt("please ").unwrap(), "");
        assert_eq!(engine.suggest_prompt("please receiv!").unwrap(), "");
        assert_eq!(engine.backend.calls.borrow().len(), 1);
    }

    #[test]
    fn contextual_completions_are_passed_to_backend_and_cached_separately() {
        let backend = ContextualFakeCompletionBackend {
            calls: RefCell::new(Vec::new()),
            spell_calls: RefCell::new(Vec::new()),
        };
        let engine = SpellEngine::with_backend(backend);

        assert_eq!(
            engine
                .complete_prompt_word_in_context("receiv", "please ")
                .unwrap(),
            Some("receive".into())
        );
        assert_eq!(
            engine
                .complete_prompt_word_in_context("receiv", "try ")
                .unwrap(),
            Some("received".into())
        );
        assert_eq!(
            engine
                .complete_prompt_word_in_context("receiv", "please ")
                .unwrap(),
            Some("receive".into())
        );
        assert_eq!(engine.complete_prompt_word("receiv").unwrap(), None);
        assert_eq!(
            engine.backend.calls.borrow().as_slice(),
            [
                ("please ".into(), "receiv".into()),
                ("try ".into(), "receiv".into()),
                ("".into(), "receiv".into()),
            ]
        );
    }

    #[test]
    fn contextual_completions_bound_context_on_a_utf8_boundary() {
        let backend = ContextualFakeCompletionBackend {
            calls: RefCell::new(Vec::new()),
            spell_calls: RefCell::new(Vec::new()),
        };
        let engine = SpellEngine::with_backend(backend);
        let context = format!("é{}", "x".repeat(255));

        assert_eq!(
            engine
                .complete_prompt_word_in_context("receiv", &context)
                .unwrap(),
            None
        );
        assert_eq!(
            engine.backend.calls.borrow().as_slice(),
            [("x".repeat(255), "receiv".into())]
        );
    }

    #[test]
    fn prompt_completions_preserve_capitalization_and_cache_results() {
        let backend = FakeCompletionBackend::new([
            Some("hello".into()),
            Some("hello".into()),
            Some("iphone".into()),
        ]);
        let engine = SpellEngine::with_backend(backend);

        assert_eq!(
            engine.complete_prompt_word("HEL").unwrap(),
            Some("HELLO".into())
        );
        assert_eq!(
            engine.complete_prompt_word("HEL").unwrap(),
            Some("HELLO".into())
        );
        assert_eq!(
            engine.complete_prompt_word("Hel").unwrap(),
            Some("Hello".into())
        );
        assert_eq!(
            engine.complete_prompt_word("iPh").unwrap(),
            Some("iPhone".into())
        );
        assert_eq!(
            engine.backend.calls.borrow().as_slice(),
            ["HEL", "Hel", "iPh"]
        );
    }

    #[test]
    fn ineligible_completion_prefixes_never_reach_the_backend() {
        let backend = FakeCompletionBackend::new([]);
        let engine = SpellEngine::with_backend(backend);
        let too_long = "a".repeat(MAX_COMPLETION_WORD_BYTES + 1);

        for prefix in ["a", "éa", "ab!", too_long.as_str()] {
            assert_eq!(
                engine.complete_prompt_word(prefix).unwrap(),
                None,
                "{prefix:?}"
            );
        }
        assert_eq!(engine.backend.calls.borrow().len(), 0);
    }

    #[test]
    fn invalid_native_completions_are_discarded_and_misses_cached() {
        let backend = FakeCompletionBackend::new([Some("world".into()), Some("ab".into())]);
        let engine = SpellEngine::with_backend(backend);

        assert_eq!(engine.complete_prompt_word("he").unwrap(), None);
        assert_eq!(engine.complete_prompt_word("he").unwrap(), None);
        assert_eq!(engine.complete_prompt_word("ab").unwrap(), None);
        assert_eq!(engine.backend.calls.borrow().as_slice(), ["he", "ab"]);
    }

    #[test]
    fn protected_technical_prefixes_fall_back_to_the_unique_term() {
        let backend = FakeCompletionBackend::new([None, None, None, None, None, None, None, None]);
        let engine = SpellEngine::with_backend(backend);
        let cases = [
            ("qdr", "qdrant"),
            ("pyte", "pytest"),
            ("inng", "inngest"),
            ("traef", "traefik"),
            ("kustom", "kustomize"),
            ("valib", "valibot"),
            ("gunic", "gunicorn"),
            ("nux", "nuxt"),
        ];

        for (prefix, expected) in cases {
            assert_eq!(
                engine.complete_prompt_word(prefix).unwrap(),
                Some(expected.into())
            );
        }
        assert_eq!(
            engine.backend.calls.borrow().as_slice(),
            cases.map(|(prefix, _)| prefix)
        );
    }

    #[test]
    fn technical_context_short_circuits_native_completion() {
        let backend = FakeCompletionBackend::new([]);
        let engine = SpellEngine::with_backend(backend);

        assert_eq!(
            engine
                .complete_prompt_word_in_context("melt", "install ")
                .unwrap(),
            Some("meltano".into())
        );
        assert_eq!(
            engine
                .complete_prompt_word_in_context("postgr", "query ")
                .unwrap(),
            Some("postgresql".into())
        );
        assert!(engine.backend.calls.borrow().is_empty());
    }

    #[test]
    fn protected_technical_fallback_preserves_case_and_rejects_ambiguous_prefixes() {
        let backend = FakeCompletionBackend::new([None, None, None]);
        let engine = SpellEngine::with_backend(backend);

        assert_eq!(
            engine.complete_prompt_word("QDR").unwrap(),
            Some("QDRANT".into())
        );
        assert_eq!(
            engine.complete_prompt_word("Pyte").unwrap(),
            Some("Pytest".into())
        );
        assert_eq!(engine.complete_prompt_word("py").unwrap(), None);
    }

    #[test]
    fn protected_technical_fallback_results_are_cached() {
        let backend = FakeCompletionBackend::new([None]);
        let engine = SpellEngine::with_backend(backend);

        assert_eq!(
            engine.complete_prompt_word("qdr").unwrap(),
            Some("qdrant".into())
        );
        assert_eq!(
            engine.complete_prompt_word("qdr").unwrap(),
            Some("qdrant".into())
        );
        assert_eq!(engine.backend.calls.borrow().as_slice(), ["qdr"]);
    }

    #[test]
    fn valid_native_completion_precedes_the_protected_fallback() {
        let backend = FakeCompletionBackend::new([Some("qdranting".into())]);
        let engine = SpellEngine::with_backend(backend);

        assert_eq!(
            engine.complete_prompt_word("qdr").unwrap(),
            Some("qdranting".into())
        );
    }

    #[test]
    fn blank_and_filtered_text_do_not_touch_the_backend() {
        let backend = FakeBackend::new([]);
        let engine = SpellEngine::with_backend(backend);

        let report = engine
            .check(" \n\t./path foo/bar\n")
            .expect("check succeeds");
        assert!(report.corrections.is_empty());
        assert_eq!(report.to_protocol_string(), "");
        assert!(engine.backend.calls.borrow().is_empty());
    }

    #[test]
    fn oversized_user_words_do_not_reach_the_backend() {
        let backend = FakeBackend::new([]);
        let engine = SpellEngine::with_backend(backend);
        let word = "a".repeat(MAX_WORD_BYTES + 1);

        assert!(engine
            .check(&word)
            .expect("oversized input is skipped")
            .corrections
            .is_empty());
        assert_eq!(
            engine
                .suggest_prompt_word(&word)
                .expect("oversized input is skipped"),
            None
        );
        assert!(engine.backend.calls.borrow().is_empty());
    }

    #[test]
    fn oversized_backend_suggestions_are_rejected() {
        let suggestion = "a".repeat(MAX_WORD_BYTES + 1);
        let backend = FakeBackend::new([Ok(Some(suggestion))]);
        let engine = SpellEngine::with_backend(backend);

        assert_eq!(
            engine.check("seperate"),
            Err(SpellError::InvalidSuggestion(
                "suggestion exceeds the maximum word length"
            ))
        );
        assert_eq!(engine.backend.calls.borrow().as_slice(), ["seperate"]);
    }

    #[test]
    fn check_uses_at_most_the_last_sixteen_eligible_words_in_source_order() {
        let backend = FakeBackend::new([]);
        let engine = SpellEngine::with_backend(backend);

        let report = engine
            .check("one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen")
            .expect("check succeeds");

        assert_eq!(
            engine.backend.calls.borrow().as_slice(),
            [
                "two",
                "three",
                "four",
                "five",
                "six",
                "seven",
                "eight",
                "nine",
                "ten",
                "eleven",
                "twelve",
                "thirteen",
                "fourteen",
                "fifteen",
                "sixteen",
                "seventeen",
            ]
        );
        assert!(report.corrections.is_empty());
    }

    #[test]
    fn preserves_only_the_first_suggestion_and_never_tries_a_later_guess() {
        let backend = FakeBackend::new([Ok(Some("definitely".to_owned()))]);
        let engine = SpellEngine::with_backend(backend);

        let report = engine.check("seperate").expect("check succeeds");

        assert!(report.corrections.is_empty());
        assert_eq!(engine.backend.calls.borrow().as_slice(), ["seperate"]);
    }

    #[test]
    fn exact_corrections_bypass_the_native_safety_policy_and_are_cached() {
        let backend = FakeBackend::new([]);
        let engine = SpellEngine::with_backend(backend);

        assert_eq!(
            engine.suggest_prompt_word("TEH").expect("exact candidate"),
            Some("THE".into())
        );
        assert_eq!(
            engine
                .check("TEH")
                .expect("cached exact candidate")
                .corrections
                .len(),
            1
        );
        assert_eq!(
            engine
                .suggest_prompt_word("ReFractor")
                .expect("mixed case exact typo is rejected"),
            None
        );
        assert!(engine.backend.calls.borrow().is_empty());
    }

    #[test]
    fn protected_terms_and_code_identifiers_do_not_touch_the_backend() {
        let backend = FakeBackend::new([]);
        let engine = SpellEngine::with_backend(backend);

        for word in [
            "webpack",
            "Webpack",
            "supabase",
            "opentelemetry",
            "webassembly",
            "camelCase",
            "HTTPServer",
            "UNKNOWN",
        ] {
            assert_eq!(
                engine
                    .suggest_prompt_word(word)
                    .expect("word is safely skipped"),
                None,
                "{word:?}"
            );
        }
        assert!(engine.backend.calls.borrow().is_empty());
    }

    #[test]
    fn unknown_lower_and_title_words_keep_the_native_fallback() {
        let backend = FakeBackend::new([
            Ok(Some("misspelling".to_owned())),
            Ok(Some("Ordinary".to_owned())),
        ]);
        let engine = SpellEngine::with_backend(backend);

        assert_eq!(
            engine
                .suggest_prompt_word("misspeling")
                .expect("lower typo"),
            Some("misspelling".into())
        );
        assert_eq!(
            engine.suggest_prompt_word("Ordinry").expect("title typo"),
            Some("Ordinary".into())
        );
        assert_eq!(
            engine.backend.calls.borrow().as_slice(),
            ["misspeling", "Ordinry"]
        );
    }

    #[test]
    fn caches_accepted_and_rejected_corrections_across_entry_points() {
        let backend = FakeBackend::new([
            Ok(Some("separate".to_owned())),
            Ok(Some("definitely".to_owned())),
        ]);
        let engine = SpellEngine::with_backend(backend);

        assert_eq!(
            engine
                .suggest_prompt_word("seperate")
                .expect("valid candidate"),
            Some("separate".into())
        );
        assert_eq!(
            engine
                .check("seperate")
                .expect("cached candidate")
                .corrections
                .len(),
            1
        );
        assert_eq!(
            engine
                .suggest_prompt_word("ordinary")
                .expect("valid candidate"),
            None
        );
        assert!(engine
            .check("ordinary")
            .expect("cached rejected candidate")
            .corrections
            .is_empty());

        assert_eq!(
            engine.backend.calls.borrow().as_slice(),
            ["seperate", "ordinary"]
        );
    }

    #[test]
    fn backend_errors_are_retried_and_not_cached() {
        let backend = FakeBackend::new([
            Err(SpellError::InvalidSuggestion("dictionary unavailable")),
            Ok(Some("separate".to_owned())),
        ]);
        let engine = SpellEngine::with_backend(backend);

        assert_eq!(
            engine.check("seperate"),
            Err(SpellError::InvalidSuggestion("dictionary unavailable"))
        );
        assert_eq!(
            engine
                .suggest_prompt_word("seperate")
                .expect("backend retry succeeds"),
            Some("separate".into())
        );
        assert_eq!(
            engine.backend.calls.borrow().as_slice(),
            ["seperate", "seperate"]
        );
    }

    #[test]
    fn backend_errors_are_returned_without_becoming_corrections() {
        let backend =
            FakeBackend::new([Err(SpellError::InvalidSuggestion("dictionary unavailable"))]);
        let engine = SpellEngine::with_backend(backend);

        assert_eq!(
            engine.check("seperate"),
            Err(SpellError::InvalidSuggestion("dictionary unavailable"))
        );
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn native_prompt_completion_returns_no_result_off_macos() {
        assert_eq!(SpellEngine::new().complete_prompt_word("wo").unwrap(), None);
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn native_backend_reports_unsupported_platform_for_a_valid_candidate() {
        assert_eq!(
            SpellEngine::new().check("seperate"),
            Err(SpellError::UnsupportedPlatform)
        );
    }

    #[test]
    fn interactive_suggestion_checks_one_complete_token_with_the_same_policy() {
        let backend = FakeBackend::new([Ok(Some("separate".to_owned()))]);
        let engine = SpellEngine::with_backend(backend);

        assert_eq!(
            engine
                .suggest_prompt_word("seperate")
                .expect("valid candidate"),
            Some("separate".into())
        );
        assert_eq!(
            engine
                .suggest_prompt_word("teh word")
                .expect("filtered token"),
            None
        );
        assert_eq!(engine.backend.calls.borrow().as_slice(), ["seperate"]);
    }

    #[test]
    fn error_conversion_keeps_spell_error_as_the_application_error_source() {
        use std::error::Error as _;

        let error = crate::diagnostics::Error::from(SpellError::InvalidSuggestion(
            "dictionary unavailable",
        ));

        assert_eq!(
            error.source().map(ToString::to_string).as_deref(),
            Some("spellchecker returned an invalid suggestion: dictionary unavailable")
        );
    }
}
