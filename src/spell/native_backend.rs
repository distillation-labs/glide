//! Native spell-check adapter with validated boundaries and platform lifetime handling.
//!
//! Native ranges are trusted only when they identify the entire input word; document
//! tags and checker resources stay confined to this module.

#[cfg(any(target_os = "macos", test))]
use super::correction_policy::{is_ascii_word, MAX_WORD_BYTES};
use super::SpellError;

/// Abstraction used to query one or more words without exposing platform result types.
pub(crate) trait SpellBackend {
    /// Returns the backend's native correction, or `None` when the word has no result.
    fn first_suggestion(&self, word: &str) -> Result<Option<String>, SpellError>;

    /// Returns one result per word, in input order.
    fn first_suggestions(&self, words: &[&str]) -> Result<Vec<Option<String>>, SpellError> {
        words
            .iter()
            .map(|word| self.first_suggestion(word))
            .collect()
    }

    /// Returns valid native completion candidates in their original order.
    fn completion_candidates_for_prefix_in_context(
        &self,
        prefix: &str,
        _context: &str,
    ) -> Result<Vec<String>, SpellError> {
        self.completion_candidates_for_prefix(prefix)
    }

    /// Returns valid native completion candidates for an eligible partial word.
    fn completion_candidates_for_prefix(&self, _prefix: &str) -> Result<Vec<String>, SpellError> {
        Ok(Vec::new())
    }
}

#[cfg(any(target_os = "macos", test))]
fn filter_native_suggestion(suggestion: Option<String>) -> Option<String> {
    suggestion.filter(|value| value.len() <= MAX_WORD_BYTES && is_ascii_word(value))
}
fn is_not_found(location: usize, not_found: usize) -> bool {
    location == not_found
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct WordRange {
    location: usize,
    length: usize,
}

impl WordRange {
    fn end(&self) -> usize {
        self.location.saturating_add(self.length)
    }
}

fn best_expected_length(
    location: usize,
    length: usize,
    words: &[WordRange],
    joined_length: usize,
) -> usize {
    let observed_end = location.saturating_add(length);
    words
        .iter()
        .filter(|word| location <= word.end() && observed_end >= word.location)
        .min_by_key(|word| location.abs_diff(word.location) + observed_end.abs_diff(word.end()))
        .map_or(joined_length, |word| word.length)
}

/// Maps a native range to exactly one complete joined word.
fn joined_word_index(
    location: usize,
    length: usize,
    words: &[WordRange],
    joined_length: usize,
    not_found: usize,
) -> Result<Option<usize>, SpellError> {
    if is_not_found(location, not_found) {
        return Ok(None);
    }

    if length != 0 {
        if let Some(index) = words
            .iter()
            .position(|word| word.location == location && word.length == length)
        {
            return Ok(Some(index));
        }
    }

    Err(SpellError::InvalidNativeRange {
        location,
        length,
        expected_length: best_expected_length(location, length, words, joined_length),
    })
}

/// Treat malformed ranges from the native spellchecker as a safe abstention.
fn native_word_index_or_abstain(
    location: usize,
    length: usize,
    words: &[WordRange],
    joined_length: usize,
    not_found: usize,
) -> Result<Option<usize>, SpellError> {
    match joined_word_index(location, length, words, joined_length, not_found) {
        Err(SpellError::InvalidNativeRange { .. }) => Ok(None),
        result => result,
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use std::cell::OnceCell;

    use objc2::rc::Retained;
    use objc2_app_kit::NSSpellChecker;
    use objc2_foundation::{NSInteger, NSRange, NSString, NSUInteger};

    use super::super::completion_policy::{
        is_completion_prefix, is_valid_completion, MAX_COMPLETION_CANDIDATES,
        MAX_COMPLETION_WORD_BYTES,
    };
    use super::{
        filter_native_suggestion, native_word_index_or_abstain, SpellBackend, SpellError, WordRange,
    };

    #[allow(non_upper_case_globals)]
    const NSNotFound: NSInteger = NSInteger::MAX;

    struct NativeResources {
        checker: Retained<NSSpellChecker>,
        document_tag: NSInteger,
        language: Retained<NSString>,
    }

    impl NativeResources {
        fn new() -> Self {
            Self {
                checker: NSSpellChecker::sharedSpellChecker(),
                document_tag: NSSpellChecker::uniqueSpellDocumentTag(),
                language: NSString::from_str(""),
            }
        }
    }

    /// macOS spell-check backend with lazily initialized shared checker resources.
    pub(crate) struct NativeBackend {
        resources: OnceCell<NativeResources>,
    }

    impl NativeBackend {
        /// Defers native checker and document registration until the first query.
        pub(crate) fn new() -> Self {
            Self {
                resources: OnceCell::new(),
            }
        }
    }

    impl SpellBackend for NativeBackend {
        fn first_suggestion(&self, word: &str) -> Result<Option<String>, SpellError> {
            Ok(self
                .first_suggestions(&[word])?
                .into_iter()
                .next()
                .flatten())
        }

        fn first_suggestions(&self, words: &[&str]) -> Result<Vec<Option<String>>, SpellError> {
            if words.is_empty() {
                return Ok(Vec::new());
            }

            let resources = self.resources.get_or_init(NativeResources::new);
            let mut suggestions = Vec::with_capacity(words.len());
            for word in words {
                // Query one word at a time: NSSpellChecker does not reliably
                // advance past a found misspelling within a joined document,
                // so a single-word query keeps each range unambiguous.
                let native_word = NSString::from_str(word);
                let misspelled = resources
                    .checker
                    .checkSpellingOfString_startingAt(&native_word, 0);
                let ranges = [WordRange {
                    location: 0,
                    length: word.len(),
                }];
                let Some(_index) = native_word_index_or_abstain(
                    misspelled.location,
                    misspelled.length,
                    &ranges,
                    word.len(),
                    NSNotFound as NSUInteger,
                )?
                else {
                    suggestions.push(None);
                    continue;
                };

                let suggestion = resources
                    .checker
                    .correctionForWordRange_inString_language_inSpellDocumentWithTag(
                        NSRange::new(misspelled.location, misspelled.length),
                        &native_word,
                        &resources.language,
                        resources.document_tag,
                    )
                    .map(|correction| correction.to_string());
                suggestions.push(filter_native_suggestion(suggestion));
            }

            Ok(suggestions)
        }

        fn completion_candidates_for_prefix(
            &self,
            prefix: &str,
        ) -> Result<Vec<String>, SpellError> {
            self.completion_candidates_for_prefix_in_context(prefix, "")
        }

        fn completion_candidates_for_prefix_in_context(
            &self,
            prefix: &str,
            context: &str,
        ) -> Result<Vec<String>, SpellError> {
            if !is_completion_prefix(prefix) || prefix.len() == MAX_COMPLETION_WORD_BYTES {
                return Ok(Vec::new());
            }

            let resources = self.resources.get_or_init(NativeResources::new);
            let native_input = if context.is_empty() {
                NSString::from_str(prefix)
            } else {
                let mut input = String::with_capacity(context.len() + prefix.len());
                input.push_str(context);
                input.push_str(prefix);
                NSString::from_str(&input)
            };
            let prefix_start = context.encode_utf16().count();
            let prefix_length = prefix.encode_utf16().count();
            let Some(candidates) = resources
                .checker
                .completionsForPartialWordRange_inString_language_inSpellDocumentWithTag(
                    NSRange::new(prefix_start, prefix_length),
                    &native_input,
                    Some(&*resources.language),
                    resources.document_tag,
                )
            else {
                return Ok(Vec::new());
            };

            let candidate_count = candidates.len().min(MAX_COMPLETION_CANDIDATES);
            let mut valid_candidates = Vec::with_capacity(candidate_count);
            for candidate in candidates.objects_in_range(0..candidate_count) {
                if candidate.len_utf16() > MAX_COMPLETION_WORD_BYTES as NSUInteger {
                    continue;
                }

                let candidate = candidate.to_string();
                if is_valid_completion(prefix, &candidate) {
                    valid_candidates.push(candidate);
                }
            }

            Ok(valid_candidates)
        }
    }

    impl Drop for NativeBackend {
        fn drop(&mut self) {
            if let Some(resources) = self.resources.get() {
                resources
                    .checker
                    .closeSpellDocumentWithTag(resources.document_tag);
            }
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod platform {
    use super::{SpellBackend, SpellError};

    /// Unsupported-platform placeholder that preserves the backend contract.
    pub(crate) struct NativeBackend;

    impl NativeBackend {
        pub(crate) fn new() -> Self {
            Self
        }
    }

    impl SpellBackend for NativeBackend {
        fn first_suggestion(&self, word: &str) -> Result<Option<String>, SpellError> {
            Ok(self
                .first_suggestions(&[word])?
                .into_iter()
                .next()
                .flatten())
        }

        fn first_suggestions(&self, _words: &[&str]) -> Result<Vec<Option<String>>, SpellError> {
            Err(SpellError::UnsupportedPlatform)
        }
    }
}

/// The platform-specific implementation of the spelling backend contract.
pub(crate) use platform::NativeBackend;

#[cfg(test)]
mod tests {
    use super::{
        filter_native_suggestion, is_not_found, joined_word_index, native_word_index_or_abstain,
        WordRange, MAX_WORD_BYTES,
    };
    use crate::spell::SpellError;

    #[test]
    fn filters_native_suggestions_that_are_not_single_ascii_words() {
        assert_eq!(filter_native_suggestion(Some("add-on".to_owned())), None);
        assert_eq!(filter_native_suggestion(Some("résumé".to_owned())), None);
        assert_eq!(
            filter_native_suggestion(Some("addition".to_owned())),
            Some("addition".to_owned())
        );
        assert_eq!(filter_native_suggestion(None), None);
    }

    #[test]
    fn filters_native_suggestions_over_the_word_length_limit() {
        assert_eq!(
            filter_native_suggestion(Some("a".repeat(MAX_WORD_BYTES + 1))),
            None
        );
    }
    #[test]
    fn recognizes_signed_nsnotfound_after_unsigned_conversion() {
        let ns_not_found_as_unsigned = isize::MAX as usize;

        assert!(is_not_found(
            ns_not_found_as_unsigned,
            ns_not_found_as_unsigned
        ));
        assert!(!is_not_found(usize::MAX, ns_not_found_as_unsigned));
    }

    #[test]
    fn maps_complete_native_ranges_back_to_joined_word_order() {
        let words = [
            WordRange {
                location: 0,
                length: 3,
            },
            WordRange {
                location: 4,
                length: 5,
            },
        ];

        assert_eq!(
            joined_word_index(4, 5, &words, 9, isize::MAX as usize),
            Ok(Some(1))
        );
        assert_eq!(
            joined_word_index(0, 3, &words, 9, isize::MAX as usize),
            Ok(Some(0))
        );
    }

    #[test]
    fn abstains_on_invalid_native_range_without_weakening_validator() {
        let words = [WordRange {
            location: 0,
            length: 3,
        }];

        assert_eq!(
            native_word_index_or_abstain(1, 2, &words, 3, isize::MAX as usize),
            Ok(None)
        );
        assert_eq!(
            joined_word_index(1, 2, &words, 3, isize::MAX as usize),
            Err(SpellError::InvalidNativeRange {
                location: 1,
                length: 2,
                expected_length: 3,
            })
        );
    }
    #[test]
    fn rejects_partial_and_stalled_native_ranges() {
        let words = [
            WordRange {
                location: 0,
                length: 3,
            },
            WordRange {
                location: 4,
                length: 5,
            },
        ];

        assert_eq!(
            joined_word_index(1, 2, &words, 9, isize::MAX as usize),
            Err(SpellError::InvalidNativeRange {
                location: 1,
                length: 2,
                expected_length: 3,
            })
        );
        assert_eq!(
            joined_word_index(4, 0, &words, 9, isize::MAX as usize),
            Err(SpellError::InvalidNativeRange {
                location: 4,
                length: 0,
                expected_length: 5,
            })
        );
    }
}
