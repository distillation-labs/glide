//! Filters command text down to bounded ASCII word candidates and byte spans.

use super::correction_policy::{is_ascii_word, MAX_WORD_BYTES};
use super::protocol_report::TextSpan;

const SKIP_COMMANDS: &[&str] = &[
    "git",
    "kubectl",
    "npm",
    "pnpm",
    "yarn",
    "cargo",
    "make",
    "docker",
    "docker-compose",
    "terraform",
    "aws",
    "gcloud",
    "claude",
    "codex",
    "gemini",
    "python",
    "python3",
    "node",
    "npx",
    "go",
    "uv",
    "pip",
    "pip3",
    "brew",
    "ssh",
    "scp",
    "rsync",
    "ls",
    "cd",
    "cat",
];

/// Returns spans for at most `max_words` eligible tokens nearest the end of `text`.
pub(super) fn recent_word_spans(text: &str, max_words: usize) -> Vec<TextSpan> {
    let mut spans = Vec::new();
    let mut token_start = None;
    let mut token_index = 0usize;

    for (offset, character) in text.char_indices() {
        if character.is_whitespace() {
            if let Some(start) = token_start.take() {
                push_token(text, start..offset, token_index, &mut spans);
                token_index += 1;
            }
        } else if token_start.is_none() {
            token_start = Some(offset);
        }
    }

    if let Some(start) = token_start {
        push_token(text, start..text.len(), token_index, &mut spans);
    }

    let first_kept = spans.len().saturating_sub(max_words);
    spans.drain(..first_kept);
    spans
}

/// Reports whether a complete token is safe and useful to send to the backend.
pub(super) fn is_candidate(token: &str, is_first_token: bool) -> bool {
    (3..=MAX_WORD_BYTES).contains(&token.len())
        && (!is_first_token || !SKIP_COMMANDS.contains(&token))
        && is_ascii_word(token)
}

fn push_token(
    text: &str,
    range: std::ops::Range<usize>,
    token_index: usize,
    spans: &mut Vec<TextSpan>,
) {
    if let Some(token) = text.get(range.clone()) {
        if is_candidate(token, token_index == 0) {
            spans.push(TextSpan { range });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{is_candidate, recent_word_spans, MAX_WORD_BYTES};

    fn words(text: &str) -> Vec<&str> {
        recent_word_spans(text, usize::MAX)
            .iter()
            .filter_map(|span| text.get(span.range.clone()))
            .collect()
    }

    #[test]
    fn returns_no_candidates_for_blank_or_filtered_tokens() {
        assert!(recent_word_spans(" \n\t", 4).is_empty());
        assert!(recent_word_spans("./path foo/bar key=value", 4).is_empty());
    }

    #[test]
    fn rejects_punctuation_paths_code_tokens_and_initial_commands() {
        assert_eq!(
            words("git status ./src/file.rs foo/bar key=value $HOME --flag foo.bar a_b"),
            ["status"]
        );
        assert!(!is_candidate("foo-bar", false));
        assert!(!is_candidate("123abc", false));
        assert!(!is_candidate("'''", false));
        assert!(!is_candidate("cargo", true));
        assert!(is_candidate("can't", false));
    }

    #[test]
    fn rejects_tokens_longer_than_the_policy_limit() {
        assert!(!is_candidate(&"a".repeat(MAX_WORD_BYTES + 1), false));
    }

    #[test]
    fn counts_unicode_whitespace_and_keeps_utf8_boundaries() {
        let text = "éclair\u{2003}teh\u{00a0}later";
        let spans = recent_word_spans(text, 4);

        assert_eq!(
            spans
                .iter()
                .filter_map(|span| text.get(span.range.clone()))
                .collect::<Vec<_>>(),
            ["teh", "later"]
        );
        assert!(spans.iter().all(|span| {
            text.is_char_boundary(span.range.start) && text.is_char_boundary(span.range.end)
        }));
    }

    #[test]
    fn never_slices_inside_unicode_characters_or_panics_on_unicode_input() {
        for text in ["é", "😀word", "word😀", "a\u{2003}teh", "\u{2028}hello"] {
            for span in recent_word_spans(text, 4) {
                assert!(text.get(span.range.clone()).is_some());
            }
        }
    }

    #[test]
    fn retains_the_last_four_eligible_tokens_not_the_last_four_tokens() {
        let spans = recent_word_spans("one, two three four/five six seven eight", 4);
        let text = "one, two three four/five six seven eight";

        assert_eq!(
            spans
                .iter()
                .filter_map(|span| text.get(span.range.clone()))
                .collect::<Vec<_>>(),
            ["three", "six", "seven", "eight"]
        );
    }
}
