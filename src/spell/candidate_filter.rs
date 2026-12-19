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
    if max_words == 0 {
        return Vec::new();
    }

    let mut spans = Vec::new();
    let mut token_end = text.len();
    let mut deferred_command = None;

    while token_end > 0 {
        while token_end > 0 {
            let (offset, character) = text[..token_end]
                .char_indices()
                .next_back()
                .expect("nonempty UTF-8 suffix");
            if !character.is_whitespace() {
                token_end = offset + character.len_utf8();
                break;
            }
            token_end = offset;
        }
        if token_end == 0 {
            break;
        }

        let mut token_start = token_end;
        while token_start > 0 {
            let (offset, character) = text[..token_start]
                .char_indices()
                .next_back()
                .expect("nonempty UTF-8 prefix");
            if character.is_whitespace() {
                break;
            }
            token_start = offset;
        }

        if let Some(command) = deferred_command.take() {
            spans.push(command);
            if spans.len() >= max_words {
                break;
            }
        }

        let range = token_start..token_end;
        if let Some(token) = text.get(range.clone()) {
            if is_candidate(token, false) {
                if SKIP_COMMANDS.contains(&token) {
                    deferred_command = Some(TextSpan { range });
                } else {
                    spans.push(TextSpan { range });
                    if spans.len() >= max_words {
                        break;
                    }
                }
            }
        }
        token_end = token_start;
    }

    spans.reverse();
    spans
}

/// Reports whether a complete token is safe and useful to send to the backend.
pub(super) fn is_candidate(token: &str, is_first_token: bool) -> bool {
    (3..=MAX_WORD_BYTES).contains(&token.len())
        && (!is_first_token || !SKIP_COMMANDS.contains(&token))
        && is_ascii_word(token)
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
    fn returns_the_last_eligible_tokens_in_source_order() {
        let text = format!(
            "ignored {} one two three/four five six seven eight",
            "x".repeat(10_000)
        );
        let spans = recent_word_spans(&text, 4);

        assert_eq!(
            spans
                .iter()
                .filter_map(|span| text.get(span.range.clone()))
                .collect::<Vec<_>>(),
            ["five", "six", "seven", "eight"]
        );
    }

    #[test]
    fn only_skips_a_command_when_it_is_the_first_complete_token() {
        assert_eq!(
            words("git one two three four"),
            ["one", "two", "three", "four"]
        );
        assert_eq!(words("x/git cargo word"), ["cargo", "word"]);
        assert_eq!(recent_word_spans("git", 4).len(), 0);
        assert_eq!(recent_word_spans("git", 0).len(), 0);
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
