//! Applies conservative, bounded validation to native spelling suggestions.

use super::SpellError;

/// Maximum accepted word length in bytes, enforced before native or distance processing.
pub(super) const MAX_WORD_BYTES: usize = 64;

/// Accepts only close, same-capitalization ASCII suggestions suitable for autocorrection.
pub(super) fn accept_suggestion(original: &str, suggestion: &str) -> Result<bool, SpellError> {
    if !is_ascii_word(original) {
        return Err(SpellError::PolicyFailure(
            "the source word is not an eligible ASCII token",
        ));
    }
    if original.len() > MAX_WORD_BYTES {
        return Ok(false);
    }
    if suggestion.len() > MAX_WORD_BYTES {
        return Err(SpellError::InvalidSuggestion(
            "suggestion exceeds the maximum word length",
        ));
    }
    if !is_ascii_word(suggestion) {
        return Err(SpellError::InvalidSuggestion(
            "suggestion must contain only ASCII letters and apostrophes",
        ));
    }
    if capitalization_style(original) != capitalization_style(suggestion) {
        return Ok(false);
    }

    let original_folded = original.to_ascii_lowercase();
    let suggestion_folded = suggestion.to_ascii_lowercase();
    let Some(distance) = damerau_levenshtein(&original_folded, &suggestion_folded) else {
        return Ok(false);
    };
    Ok((1..=2).contains(&distance))
}

/// Checks for a nonempty ASCII word containing letters and apostrophes only.
pub(super) fn is_ascii_word(word: &str) -> bool {
    !word.is_empty()
        && word.bytes().any(|byte| byte.is_ascii_alphabetic())
        && word
            .bytes()
            .all(|byte| byte.is_ascii_alphabetic() || byte == b'\'')
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum CapitalizationStyle {
    Lower,
    Upper,
    Title,
    Mixed,
}

fn capitalization_style(word: &str) -> CapitalizationStyle {
    let letters = word
        .bytes()
        .filter(u8::is_ascii_alphabetic)
        .collect::<Vec<_>>();
    if letters.iter().all(u8::is_ascii_lowercase) {
        CapitalizationStyle::Lower
    } else if letters.iter().all(u8::is_ascii_uppercase) {
        CapitalizationStyle::Upper
    } else if letters.first().is_some_and(u8::is_ascii_uppercase)
        && letters
            .get(1..)
            .is_some_and(|rest| rest.iter().all(u8::is_ascii_lowercase))
    {
        CapitalizationStyle::Title
    } else {
        CapitalizationStyle::Mixed
    }
}

fn damerau_levenshtein(left: &str, right: &str) -> Option<usize> {
    let left = left.as_bytes();
    let right = right.as_bytes();
    let left_len = left.len();
    let right_len = right.len();
    if left_len > MAX_WORD_BYTES || right_len > MAX_WORD_BYTES {
        return None;
    }
    let max_distance = left_len + right_len;
    let mut matrix = vec![vec![0usize; right_len + 2]; left_len + 2];
    let mut last_seen = [0usize; 256];

    matrix[0][0] = max_distance;
    for index in 0..=left_len {
        matrix[index + 1][0] = max_distance;
        matrix[index + 1][1] = index;
    }
    for index in 0..=right_len {
        matrix[0][index + 1] = max_distance;
        matrix[1][index + 1] = index;
    }

    for left_index in 1..=left_len {
        let mut last_match_column = 0usize;
        for right_index in 1..=right_len {
            let previous_row = last_seen[right[right_index - 1] as usize];
            let previous_column = last_match_column;
            let substitution_cost = if left[left_index - 1] == right[right_index - 1] {
                0
            } else {
                1
            };
            if substitution_cost == 0 {
                last_match_column = right_index;
            }

            let substitution = matrix[left_index][right_index] + substitution_cost;
            let insertion = matrix[left_index + 1][right_index] + 1;
            let deletion = matrix[left_index][right_index + 1] + 1;
            let transposition = matrix[previous_row][previous_column]
                + (left_index - previous_row - 1)
                + 1
                + (right_index - previous_column - 1);
            matrix[left_index + 1][right_index + 1] =
                substitution.min(insertion).min(deletion).min(transposition);
        }
        last_seen[left[left_index - 1] as usize] = left_index;
    }

    Some(matrix[left_len + 1][right_len + 1])
}

#[cfg(test)]
mod tests {
    use super::{accept_suggestion, damerau_levenshtein, MAX_WORD_BYTES};
    use crate::spell::SpellError;

    #[test]
    fn accepts_one_or_two_damerau_edits_including_transposition() {
        assert!(accept_suggestion("teh", "the").expect("valid suggestion"));
        assert!(accept_suggestion("speling", "spelling").expect("valid suggestion"));
        assert!(accept_suggestion("abcdef", "abxyef").expect("valid suggestion"));
        assert_eq!(damerau_levenshtein("ca", "abc"), Some(2));
        assert!(accept_suggestion("teh", "thee").expect("valid suggestion"));
    }

    #[test]
    fn rejects_exact_far_and_case_changed_suggestions() {
        assert!(!accept_suggestion("the", "the").expect("valid suggestion"));
        assert!(!accept_suggestion("teh", "definitely").expect("valid suggestion"));
        assert!(!accept_suggestion("teh", "The").expect("valid suggestion"));
        assert!(accept_suggestion("Teh", "The").expect("valid suggestion"));
    }

    #[test]
    fn rejects_empty_non_ascii_and_control_bearing_suggestions() {
        for suggestion in ["", "café", "the\n", "the\t", "the\u{7f}"] {
            assert_eq!(
                accept_suggestion("teh", suggestion),
                Err(SpellError::InvalidSuggestion(
                    "suggestion must contain only ASCII letters and apostrophes"
                ))
            );
        }
    }

    #[test]
    fn rejects_oversized_suggestions_before_distance_calculation() {
        let suggestion = "a".repeat(MAX_WORD_BYTES + 1);
        assert_eq!(
            accept_suggestion("teh", &suggestion),
            Err(SpellError::InvalidSuggestion(
                "suggestion exceeds the maximum word length"
            ))
        );
        assert_eq!(damerau_levenshtein("teh", &suggestion), None);
    }

    #[test]
    fn reports_an_invalid_source_as_a_policy_failure() {
        assert_eq!(
            accept_suggestion("foo bar", "foo"),
            Err(SpellError::PolicyFailure(
                "the source word is not an eligible ASCII token"
            ))
        );
    }
}
