//! Spell-check orchestration, from candidate selection through protocol output.
//!
//! The facade coordinates the native backend, conservative correction policy, and
//! byte-range-safe protocol report without exposing native or wire types to callers.

mod candidate_filter;
mod completion_policy;
mod completion_ranker;
mod correction_policy;
mod native_backend;
mod protocol_report;
use std::cell::RefCell;
use std::collections::HashMap;
use std::error::Error as StdError;
use std::fmt;

use candidate_filter::{is_candidate, recent_word_spans};
use completion_policy::{
    bounded_completion_context, contextual_protected_completion, is_completion_prefix,
    select_completion, trailing_completion_prefix_and_context, MAX_COMPLETION_WORD_BYTES,
};
use completion_ranker::rank_candidate;
use correction_policy::{
    accept_suggestion, allows_native_lookup, exact_correction, ExactCorrection,
};
use native_backend::{NativeBackend, SpellBackend};
use protocol_report::{apply_corrections, CheckReport, Correction, TextSpan};

const RECENT_WORD_LIMIT: usize = 16;

const COMPLETION_CACHE_LIMIT: usize = 64;

const SUGGESTION_CACHE_LIMIT: usize = 64;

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

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::VecDeque;

    use super::{SpellBackend, SpellEngine, SpellError};
    use crate::spell::completion_policy::MAX_COMPLETION_WORD_BYTES;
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
