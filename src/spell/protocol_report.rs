//! Validated correction application and command protocol serialization.
//!
//! Report spans are UTF-8 byte ranges. Before mutation or serialization, corrections
//! must identify ordered, non-overlapping source text with exact original contents.

use std::fmt::Write as _;
use std::ops::Range;

use base64::engine::general_purpose::STANDARD;
use base64::Engine;

use super::SpellError;

/// A UTF-8 byte range identifying one word in the original source text.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct TextSpan {
    pub(crate) range: Range<usize>,
}

/// One policy-approved replacement and its source byte span.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Correction {
    pub(crate) original: String,
    pub(crate) replacement: String,
    pub(crate) span: TextSpan,
}

/// Complete protocol-safe result of a spell check.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct CheckReport {
    pub(crate) corrections: Vec<Correction>,
    /// Corrected protocol text, or an empty sentinel when no corrections were made.
    pub(crate) corrected_text: String,
}

impl CheckReport {
    /// Serializes corrections plus escaped and base64 versions of the corrected text.
    pub(crate) fn to_protocol_string(&self) -> String {
        if self.corrections.is_empty() {
            return String::new();
        }
        let mut output = String::new();
        for correction in &self.corrections {
            writeln!(
                output,
                "MESSAGE {} {} {} {}",
                correction.original,
                correction.replacement,
                correction.span.range.start,
                correction.span.range.end
            )
            .expect("writing to a String cannot fail");
        }
        output.push_str("APPLY ");
        push_escape_apply(&mut output, &self.corrected_text);
        output.push('\n');
        output.push_str("APPLY64 ");
        STANDARD.encode_string(self.corrected_text.as_bytes(), &mut output);
        output.push('\n');
        output
    }
}

/// Applies validated corrections to source text without risking overlapping or invalid ranges.
pub(super) fn apply_corrections(
    text: &str,
    corrections: &[Correction],
) -> Result<String, SpellError> {
    if corrections.is_empty() {
        return Ok(String::new());
    }

    let mut previous_end = 0usize;
    for correction in corrections {
        let range = &correction.span.range;
        if range.start < previous_end
            || text.get(range.clone()) != Some(correction.original.as_str())
        {
            return Err(SpellError::PolicyFailure(
                "correction spans must be ordered, non-overlapping UTF-8 ranges",
            ));
        }
        previous_end = range.end;
    }

    let mut corrected = text.to_owned();
    for correction in corrections.iter().rev() {
        let range = &correction.span.range;
        if corrected.get(range.clone()).is_none() {
            return Err(SpellError::PolicyFailure(
                "correction range is not a valid UTF-8 boundary",
            ));
        }
        corrected.replace_range(range.clone(), &correction.replacement);
    }
    Ok(corrected)
}

fn push_escape_apply(output: &mut String, text: &str) {
    for character in text.chars() {
        match character {
            '\\' => output.push_str("\\\\"),
            '\n' => output.push_str("\\n"),
            '\r' => output.push_str("\\r"),
            '\t' => output.push_str("\\t"),
            '\u{2028}' => output.push_str("\\u{2028}"),
            '\u{2029}' => output.push_str("\\u{2029}"),
            character if character.is_control() => {
                write!(output, "\\u{{{:x}}}", character as u32)
                    .expect("writing to a String cannot fail");
            }
            character => output.push(character),
        }
    }
}

#[cfg(test)]
mod tests {
    use base64::engine::general_purpose::STANDARD;
    use base64::Engine;

    use super::{apply_corrections, CheckReport, Correction, TextSpan};

    #[test]
    fn applies_multiple_byte_ranges_in_reverse_with_length_changes() {
        let text = "teh café recieve";
        let corrections = vec![
            Correction {
                original: "teh".to_owned(),
                replacement: "the".to_owned(),
                span: TextSpan { range: 0..3 },
            },
            Correction {
                original: "recieve".to_owned(),
                replacement: "receive".to_owned(),
                span: TextSpan { range: 10..17 },
            },
        ];

        assert_eq!(
            apply_corrections(text, &corrections).expect("valid ranges"),
            "the café receive"
        );
    }

    #[test]
    fn rejects_ranges_that_do_not_match_text_or_utf8_boundaries() {
        let invalid = [
            Correction {
                original: "x".to_owned(),
                replacement: "y".to_owned(),
                span: TextSpan { range: 1..2 },
            },
            Correction {
                original: "é".to_owned(),
                replacement: "e".to_owned(),
                span: TextSpan { range: 1..2 },
            },
        ];

        assert!(apply_corrections("é", &invalid[..1]).is_err());
        assert!(apply_corrections("é", &invalid[1..]).is_err());
    }

    #[test]
    fn emits_one_line_apply_and_exact_base64_for_multiline_text() {
        let report = CheckReport {
            corrections: vec![
                Correction {
                    original: "teh".to_owned(),
                    replacement: "the".to_owned(),
                    span: TextSpan { range: 0..3 },
                },
                Correction {
                    original: "next".to_owned(),
                    replacement: "nest".to_owned(),
                    span: TextSpan { range: 9..13 },
                },
            ],
            corrected_text: "the\\path\nnext\rline\tend\u{1b}\u{2028}\u{2029}".to_owned(),
        };

        let output = report.to_protocol_string();
        let apply_line = output
            .lines()
            .find(|line| line.starts_with("APPLY "))
            .expect("APPLY record");
        let encoded_line = output
            .lines()
            .find(|line| line.starts_with("APPLY64 "))
            .expect("APPLY64 record");
        let encoded = encoded_line.strip_prefix("APPLY64 ").expect("prefix");

        assert_eq!(
            apply_line,
            "APPLY the\\\\path\\nnext\\rline\\tend\\u{1b}\\u{2028}\\u{2029}"
        );
        assert_eq!(
            STANDARD.decode(encoded).expect("base64 payload"),
            report.corrected_text.as_bytes()
        );
        assert_eq!(
            output.lines().take(2).collect::<Vec<_>>(),
            ["MESSAGE teh the 0 3", "MESSAGE next nest 9 13"]
        );
    }

    #[test]
    fn unchanged_text_does_not_require_a_correction_buffer() {
        assert_eq!(apply_corrections("unchanged", &[]), Ok(String::new()));
    }

    #[test]
    fn no_corrections_produce_empty_protocol_output() {
        let report = CheckReport {
            corrections: Vec::new(),
            corrected_text: "unchanged".to_owned(),
        };

        assert_eq!(report.to_protocol_string(), "");
    }
}
