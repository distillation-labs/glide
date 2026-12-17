//! Spell-check orchestration, from candidate selection through protocol output.
//!
//! The facade coordinates the native backend, conservative correction policy, and
//! byte-range-safe protocol report without exposing native or wire types to callers.

mod candidate_filter;
mod correction_policy;
mod native_backend;
mod protocol_report;

use std::cell::RefCell;
use std::collections::HashMap;
use std::error::Error as StdError;
use std::fmt;

use candidate_filter::{is_candidate, recent_word_spans};
use correction_policy::{
    accept_suggestion, allows_native_lookup, exact_correction, ExactCorrection,
};
use native_backend::{NativeBackend, SpellBackend};
use protocol_report::{apply_corrections, CheckReport, Correction};

const RECENT_WORD_LIMIT: usize = 16;

/// Errors caused by native spell-check output, correction policy, or report construction.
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
        }
    }

    #[cfg(test)]
    pub(crate) fn with_backend(backend: B) -> Self {
        Self::from_backend(backend)
    }

    fn cache_suggestion(&self, word: &str, suggestion: Option<String>) {
        const MAX_CACHE_ENTRIES: usize = 64;
        let mut cache = self.suggestion_cache.borrow_mut();
        if cache.len() >= MAX_CACHE_ENTRIES {
            cache.clear();
        }
        cache.insert(word.to_owned(), suggestion);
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

    /// Checks one complete prompt token using the same policy as full-text checks.
    pub(crate) fn suggest_prompt_word(&self, word: &str) -> Result<Option<String>, SpellError> {
        self.accepted_suggestion(word)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::VecDeque;

    use super::{SpellBackend, SpellEngine, SpellError};
    use crate::spell::correction_policy::MAX_WORD_BYTES;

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
            Ok(Some("mispelling".to_owned())),
            Ok(Some("Ordinary".to_owned())),
        ]);
        let engine = SpellEngine::with_backend(backend);

        assert_eq!(
            engine.suggest_prompt_word("mispeling").expect("lower typo"),
            Some("mispelling".into())
        );
        assert_eq!(
            engine.suggest_prompt_word("Ordinry").expect("title typo"),
            Some("Ordinary".into())
        );
        assert_eq!(
            engine.backend.calls.borrow().as_slice(),
            ["mispeling", "Ordinry"]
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
                .suggest_prompt_word("mispeling")
                .expect("valid candidate"),
            None
        );
        assert!(engine
            .check("mispeling")
            .expect("cached rejected candidate")
            .corrections
            .is_empty());

        assert_eq!(
            engine.backend.calls.borrow().as_slice(),
            ["seperate", "mispeling"]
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
