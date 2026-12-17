mod backend;
mod filters;
mod policy;
mod report;

use std::error::Error as StdError;
use std::fmt;

use backend::{NativeBackend, SpellBackend};
use filters::{is_candidate, recent_word_spans};
use policy::accept_suggestion;
use report::{apply_corrections, CheckReport, Correction};

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum SpellError {
    Backend(String),
    UnsupportedPlatform,
    InvalidNativeRange {
        location: usize,
        length: usize,
        expected_length: usize,
    },
    InvalidNativeResult(&'static str),
    InvalidSuggestion(&'static str),
    PolicyFailure(&'static str),
}

impl fmt::Display for SpellError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Backend(message) => write!(formatter, "spell backend failed: {message}"),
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
            Self::InvalidNativeResult(message) => {
                write!(formatter, "spellchecker returned an invalid result: {message}")
            }
            Self::InvalidSuggestion(message) => {
                write!(formatter, "spellchecker returned an invalid suggestion: {message}")
            }
            Self::PolicyFailure(message) => {
                write!(formatter, "spell correction policy failed: {message}")
            }
        }
    }
}

impl StdError for SpellError {}

impl From<SpellError> for String {
    fn from(error: SpellError) -> Self {
        error.to_string()
    }
}

impl From<SpellError> for crate::error::Error {
    fn from(error: SpellError) -> Self {
        Self::operation("spell check failed", error)
    }
}

pub(crate) struct SpellEngine<B: SpellBackend = NativeBackend> {
    backend: B,
}

impl SpellEngine<NativeBackend> {
    pub(crate) fn new() -> Self {
        Self {
            backend: NativeBackend::new(),
        }
    }
}

impl<B: SpellBackend> SpellEngine<B> {
    pub(crate) fn with_backend(backend: B) -> Self {
        Self { backend }
    }

    pub(crate) fn check(&self, text: &str) -> Result<CheckReport, SpellError> {
        let spans = recent_word_spans(text, 4);
        let mut corrections = Vec::new();

        for span in spans {
            let Some(original) = text.get(span.range.clone()) else {
                return Err(SpellError::PolicyFailure(
                    "token scanner produced a non-boundary byte range",
                ));
            };

            let Some(suggestion) = self.backend.first_suggestion(original)? else {
                continue;
            };

            if accept_suggestion(original, &suggestion)? {
                corrections.push(Correction {
                    original: original.to_owned(),
                    replacement: suggestion,
                    span,
                });
            }
        }

        let corrected_text = apply_corrections(text, &corrections)?;
        Ok(CheckReport {
            corrections,
            corrected_text,
        })
    }

    pub(crate) fn check_text(&self, text: &str) -> Result<String, SpellError> {
        self.check(text).map(|report| report.to_protocol_string())
    }

    pub(crate) fn suggest_prompt_word(
        &self,
        word: &str,
    ) -> Result<Option<String>, SpellError> {
        if !is_candidate(word, false) {
            return Ok(None);
        }

        let Some(suggestion) = self.backend.first_suggestion(word)? else {
            return Ok(None);
        };

        if accept_suggestion(word, &suggestion)? {
            Ok(Some(suggestion))
        } else {
            Ok(None)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::VecDeque;

    use super::{SpellBackend, SpellEngine, SpellError};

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
            self.responses
                .borrow_mut()
                .pop_front()
                .unwrap_or(Ok(None))
        }
    }

    #[test]
    fn blank_and_filtered_text_do_not_touch_the_backend() {
        let backend = FakeBackend::new([]);
        let engine = SpellEngine::with_backend(backend);

        let report = engine.check(" \n\t./path foo/bar\n").expect("check succeeds");
        assert!(report.corrections.is_empty());
        assert_eq!(report.to_protocol_string(), "");
        assert_eq!(engine.backend.calls.borrow().as_slice(), []);
    }

    #[test]
    fn check_uses_only_the_last_four_eligible_words() {
        let backend = FakeBackend::new([
            Ok(None),
            Ok(None),
            Ok(None),
            Ok(None),
        ]);
        let engine = SpellEngine::with_backend(backend);

        let report = engine
            .check("one two three four five six")
            .expect("check succeeds");

        assert_eq!(
            engine.backend.calls.borrow().as_slice(),
            ["three", "four", "five", "six"]
        );
        assert!(report.corrections.is_empty());
    }

    #[test]
    fn preserves_only_the_first_suggestion_and_never_tries_a_later_guess() {
        let backend = FakeBackend::new([Ok(Some("definitely".to_owned()))]);
        let engine = SpellEngine::with_backend(backend);

        let report = engine.check("teh").expect("check succeeds");

        assert!(report.corrections.is_empty());
        assert_eq!(engine.backend.calls.borrow().as_slice(), ["teh"]);
    }

    #[test]
    fn backend_errors_are_returned_without_becoming_corrections() {
        let backend = FakeBackend::new([Err(SpellError::Backend(
            "dictionary unavailable".to_owned(),
        ))]);
        let engine = SpellEngine::with_backend(backend);

        assert_eq!(
            engine.check("teh"),
            Err(SpellError::Backend("dictionary unavailable".to_owned()))
        );
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn native_backend_reports_unsupported_platform_for_a_valid_candidate() {
        assert_eq!(SpellEngine::new().check("teh"), Err(SpellError::UnsupportedPlatform));
    }

    #[test]
    fn interactive_suggestion_checks_one_complete_token_with_the_same_policy() {
        let backend = FakeBackend::new([
            Ok(Some("the".to_owned())),
            Ok(Some("the".to_owned())),
        ]);
        let engine = SpellEngine::with_backend(backend);

        assert_eq!(engine.suggest_prompt_word("teh").expect("valid candidate"), Some("the".into()));
        assert_eq!(engine.suggest_prompt_word("teh word").expect("filtered token"), None);
        assert_eq!(engine.backend.calls.borrow().as_slice(), ["teh"]);
    }

    #[test]
    fn error_conversion_keeps_spell_error_as_the_application_error_source() {
        use std::error::Error as _;

        let error = crate::error::Error::from(SpellError::Backend(
            "dictionary unavailable".to_owned(),
        ));

        assert_eq!(
            error.source().map(ToString::to_string).as_deref(),
            Some("spell backend failed: dictionary unavailable")
        );
    }
}
