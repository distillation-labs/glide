//! Native spell-check adapter with validated boundaries and platform lifetime handling.
//!
//! Native ranges are trusted only when they identify the entire input word; document
//! tags and checker resources stay confined to this module.

use super::SpellError;

/// Abstraction used to query one word without exposing platform-specific result types.
pub(crate) trait SpellBackend {
    /// Returns the backend's first suggestion, or `None` when the word has no result.
    fn first_suggestion(&self, word: &str) -> Result<Option<String>, SpellError>;
}

fn is_not_found(location: usize, not_found: usize) -> bool {
    location == not_found
}

/// Validates that a native result covers exactly the word or reports no match.
fn validate_native_range(
    location: usize,
    length: usize,
    expected_length: usize,
    not_found: usize,
) -> Result<bool, SpellError> {
    if is_not_found(location, not_found) {
        return Ok(false);
    }
    if location != 0 || length != expected_length {
        return Err(SpellError::InvalidNativeRange {
            location,
            length,
            expected_length,
        });
    }
    Ok(true)
}

/// Converts a native suggestion count and first item into a consistent contract.
fn first_guess(count: usize, first: Option<String>) -> Result<Option<String>, SpellError> {
    if count == 0 {
        return Ok(None);
    }
    first.map(Some).ok_or(SpellError::InvalidNativeResult(
        "nonempty suggestion array has no first object",
    ))
}

#[cfg(target_os = "macos")]
mod platform {
    use std::cell::OnceCell;

    use objc2::rc::Retained;
    use objc2_app_kit::NSSpellChecker;
    use objc2_foundation::{NSInteger, NSRange, NSString, NSUInteger};

    use super::{validate_native_range, SpellBackend, SpellError};

    #[allow(non_upper_case_globals)]
    const NSNotFound: NSInteger = NSInteger::MAX;

    struct NativeResources {
        checker: Retained<NSSpellChecker>,
        document_tag: NSInteger,
    }

    impl NativeResources {
        fn new() -> Self {
            Self {
                checker: NSSpellChecker::sharedSpellChecker(),
                document_tag: NSSpellChecker::uniqueSpellDocumentTag(),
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
            let resources = self.resources.get_or_init(NativeResources::new);
            let native_word = NSString::from_str(word);
            let misspelled = resources
                .checker
                .checkSpellingOfString_startingAt(&native_word, 0);

            if !validate_native_range(
                misspelled.location,
                misspelled.length,
                word.len(),
                NSNotFound as NSUInteger,
            )? {
                return Ok(None);
            }

            let guesses = resources
                .checker
                .guessesForWordRange_inString_language_inSpellDocumentWithTag(
                    NSRange::new(misspelled.location, misspelled.length),
                    &native_word,
                    None,
                    resources.document_tag,
                );
            let Some(guesses) = guesses else {
                return Ok(None);
            };
            let count = guesses.len();
            let first = guesses
                .firstObject()
                .map(|suggestion| suggestion.to_string());
            super::first_guess(count, first)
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
        fn first_suggestion(&self, _word: &str) -> Result<Option<String>, SpellError> {
            Err(SpellError::UnsupportedPlatform)
        }
    }
}

/// The platform-specific implementation of the spelling backend contract.
pub(crate) use platform::NativeBackend;

#[cfg(test)]
mod tests {
    use super::{first_guess, is_not_found, validate_native_range};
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
    fn validates_a_full_native_word_range_without_nsrange_end_overflow() {
        assert_eq!(
            validate_native_range(0, 3, 3, isize::MAX as usize),
            Ok(true)
        );
        assert_eq!(
            validate_native_range(1, 3, 3, isize::MAX as usize),
            Err(SpellError::InvalidNativeRange {
                location: 1,
                length: 3,
                expected_length: 3,
            })
        );
        assert_eq!(
            validate_native_range(usize::MAX, 1, 3, isize::MAX as usize),
            Err(SpellError::InvalidNativeRange {
                location: usize::MAX,
                length: 1,
                expected_length: 3,
            })
        );
    }

    #[test]
    fn treats_empty_suggestion_arrays_as_no_result_and_rejects_missing_objects() {
        assert_eq!(first_guess(0, None), Ok(None));
        assert_eq!(
            first_guess(1, None),
            Err(SpellError::InvalidNativeResult(
                "nonempty suggestion array has no first object"
            ))
        );
        assert_eq!(
            first_guess(1, Some("the".to_owned())),
            Ok(Some("the".to_owned()))
        );
    }
}
