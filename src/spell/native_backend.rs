//! Native spell-check adapter with validated boundaries and platform lifetime handling.
//!
//! Native ranges are trusted only when they identify the entire input word; document
//! tags and checker resources stay confined to this module.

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

fn best_expected_length(location: usize, length: usize, words: &[WordRange], joined_length: usize) -> usize {
    let observed_end = location.saturating_add(length);
    words
        .iter()
        .filter(|word| location <= word.end() && observed_end >= word.location)
        .min_by_key(|word| {
            location.abs_diff(word.location) + observed_end.abs_diff(word.end())
        })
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

#[cfg(target_os = "macos")]
mod platform {
    use std::cell::OnceCell;

    use objc2::rc::Retained;
    use objc2_app_kit::NSSpellChecker;
    use objc2_foundation::{NSInteger, NSRange, NSString, NSUInteger};

    use super::{joined_word_index, SpellBackend, SpellError, WordRange};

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
            Ok(self.first_suggestions(&[word])?.into_iter().next().flatten())
        }

        fn first_suggestions(&self, words: &[&str]) -> Result<Vec<Option<String>>, SpellError> {
            let mut joined = String::new();
            let mut ranges = Vec::with_capacity(words.len());
            for word in words {
                if !joined.is_empty() {
                    joined.push('\n');
                }
                let range = WordRange {
                    location: joined.len(),
                    length: word.len(),
                };
                joined.push_str(word);
                ranges.push(range);
            }

            let mut suggestions = vec![None; words.len()];
            if words.is_empty() {
                return Ok(suggestions);
            }

            let resources = self.resources.get_or_init(NativeResources::new);
            let native_words = NSString::from_str(&joined);
            let mut starting_at = 0;

            loop {
                let misspelled = resources
                    .checker
                    .checkSpellingOfString_startingAt(&native_words, starting_at);
                let Some(index) = joined_word_index(
                    misspelled.location,
                    misspelled.length,
                    &ranges,
                    joined.len(),
                    NSNotFound as NSUInteger,
                )? else {
                    break;
                };

                let range_end = misspelled.location.saturating_add(misspelled.length);
                if range_end <= starting_at || suggestions[index].is_some() {
                    return Err(SpellError::InvalidNativeRange {
                        location: misspelled.location,
                        length: misspelled.length,
                        expected_length: ranges[index].length,
                    });
                }

                suggestions[index] = Some(
                    resources
                        .checker
                        .correctionForWordRange_inString_language_inSpellDocumentWithTag(
                            NSRange::new(misspelled.location, misspelled.length),
                            &native_words,
                            &resources.language,
                            resources.document_tag,
                        )
                        .map(|correction| correction.to_string()),
                );
                starting_at = range_end;
            }

            Ok(suggestions.into_iter().map(Option::flatten).collect())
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
            Ok(self.first_suggestions(&[word])?.into_iter().next().flatten())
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
    use super::{is_not_found, joined_word_index, WordRange};
    use crate::spell::SpellError;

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

        assert_eq!(joined_word_index(4, 5, &words, 9, isize::MAX as usize), Ok(Some(1)));
        assert_eq!(joined_word_index(0, 3, &words, 9, isize::MAX as usize), Ok(Some(0)));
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
