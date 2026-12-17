//! Conservative policy for completing a partial ASCII word.

pub(crate) const MAX_COMPLETION_WORD_BYTES: usize = 64;
pub(crate) const MAX_COMPLETION_CANDIDATES: usize = 16;

pub(crate) const MAX_COMPLETION_CONTEXT_BYTES: usize = 256;
const TECHNICAL_CONTEXT_CUES: &[&str] = &[
    "install",
    "deploy",
    "query",
    "configure",
    "database",
    "package",
    "library",
    "framework",
    "server",
    "endpoint",
    "dependency",
    "cargo",
    "npm",
    "pnpm",
    "pip",
    "docker",
    "sql",
    "api",
    "toolchain",
    "table",
    "schema",
];
const MIN_TECHNICAL_COMPLETION_PREFIX_BYTES: usize = 3;

/// Keeps the most recent bounded context without splitting a UTF-8 character.
pub(crate) fn bounded_completion_context(context: &str) -> &str {
    if context.len() <= MAX_COMPLETION_CONTEXT_BYTES {
        return context;
    }

    let mut start = context.len() - MAX_COMPLETION_CONTEXT_BYTES;
    while !context.is_char_boundary(start) {
        start += 1;
    }
    &context[start..]
}

/// Extracts an eligible ASCII completion prefix at the end of the last line and its context.
pub(crate) fn trailing_completion_prefix_and_context(text: &str) -> Option<(&str, &str)> {
    let line_start = text.rfind('\n').map_or(0, |index| index + 1);
    let line = &text[line_start..];
    let bytes = line.as_bytes();
    let mut start = bytes.len();

    if !bytes.last().copied().is_some_and(is_word_byte) {
        return None;
    }

    while start > 0 && is_word_byte(bytes[start - 1]) {
        start -= 1;
        if bytes.len() - start > MAX_COMPLETION_WORD_BYTES {
            return None;
        }
    }

    let prefix = &line[start..];
    if !is_completion_prefix(prefix) {
        return None;
    }

    Some((prefix, &line[..start]))
}

/// Returns whether a prefix is eligible for native word completion.
pub(crate) fn is_completion_prefix(prefix: &str) -> bool {
    (2..=MAX_COMPLETION_WORD_BYTES).contains(&prefix.len())
        && prefix.bytes().all(is_word_byte)
        && prefix.bytes().any(|byte| byte.is_ascii_alphabetic())
}

/// Checks whether a candidate is a bounded, strict extension of this prefix.
pub(crate) fn is_valid_completion(prefix: &str, candidate: &str) -> bool {
    is_completion_prefix(prefix)
        && candidate.len() <= MAX_COMPLETION_WORD_BYTES
        && candidate.len() > prefix.len()
        && candidate.bytes().all(is_word_byte)
        && candidate
            .get(..prefix.len())
            .is_some_and(|candidate_prefix| candidate_prefix.eq_ignore_ascii_case(prefix))
}

/// Builds a completion while retaining the capitalization style in the typed prefix.
pub(crate) fn complete_candidate(prefix: &str, candidate: &str) -> Option<String> {
    if !is_valid_completion(prefix, candidate) {
        return None;
    }

    let suffix = &candidate[prefix.len()..];
    let style = capitalization_style(prefix);
    let mut completed = String::with_capacity(candidate.len());
    completed.push_str(prefix);
    for byte in suffix.bytes() {
        let byte = match style {
            CapitalizationStyle::Uppercase => byte.to_ascii_uppercase(),
            CapitalizationStyle::Lowercase | CapitalizationStyle::TitleCase => {
                byte.to_ascii_lowercase()
            }
            CapitalizationStyle::Mixed => byte,
        };
        completed.push(char::from(byte));
    }
    Some(completed)
}

/// Prefers an unambiguous protected term only when bounded preceding context is technical.
pub(crate) fn select_completion(
    prefix: &str,
    context: &str,
    native_candidate: Option<&str>,
) -> Option<String> {
    let protected_candidate = unique_protected_technical_candidate(prefix);
    if has_technical_context_cue(context) {
        if let Some(candidate) = protected_candidate {
            return complete_candidate(prefix, candidate);
        }
        if has_ambiguous_protected_technical_prefix(prefix) {
            let candidate = native_candidate?;
            if is_protected_technical_candidate(prefix, candidate) {
                return complete_candidate(prefix, candidate);
            }
            return None;
        }
    }

    native_candidate
        .and_then(|candidate| complete_candidate(prefix, candidate))
        .or_else(|| protected_candidate.and_then(|candidate| complete_candidate(prefix, candidate)))
}

fn has_technical_context_cue(context: &str) -> bool {
    context
        .split(|character: char| !character.is_ascii_alphanumeric())
        .any(|token| {
            TECHNICAL_CONTEXT_CUES
                .iter()
                .any(|cue| token.eq_ignore_ascii_case(cue))
        })
}

fn has_ambiguous_protected_technical_prefix(prefix: &str) -> bool {
    if prefix.len() < MIN_TECHNICAL_COMPLETION_PREFIX_BYTES {
        return false;
    }

    let mut matches = super::correction_policy::PROTECTED_TECHNICAL_TERMS
        .iter()
        .copied()
        .filter(|candidate| {
            candidate.eq_ignore_ascii_case(prefix) || is_valid_completion(prefix, candidate)
        });
    matches.next().is_some() && matches.next().is_some()
}

fn is_protected_technical_candidate(prefix: &str, candidate: &str) -> bool {
    super::correction_policy::PROTECTED_TECHNICAL_TERMS
        .iter()
        .any(|term| term.eq_ignore_ascii_case(candidate) && is_valid_completion(prefix, term))
}

/// Returns a uniquely matched technical term only in a recognized coding context.
pub(super) fn contextual_protected_completion(prefix: &str, context: &str) -> Option<String> {
    if !has_technical_context_cue(context) {
        return None;
    }

    unique_protected_technical_candidate(prefix)
        .and_then(|candidate| complete_candidate(prefix, candidate))
}

fn unique_protected_technical_candidate(prefix: &str) -> Option<&'static str> {
    if prefix.len() < MIN_TECHNICAL_COMPLETION_PREFIX_BYTES {
        return None;
    }

    let mut matches = super::correction_policy::PROTECTED_TECHNICAL_TERMS
        .iter()
        .copied()
        .filter(|candidate| {
            candidate.eq_ignore_ascii_case(prefix) || is_valid_completion(prefix, candidate)
        });
    let candidate = matches.next()?;
    if matches.next().is_some() || !is_valid_completion(prefix, candidate) {
        return None;
    }
    Some(candidate)
}

fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'\''
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum CapitalizationStyle {
    Lowercase,
    Uppercase,
    TitleCase,
    Mixed,
}

fn capitalization_style(prefix: &str) -> CapitalizationStyle {
    let mut letter_count = 0;
    let mut uppercase_count = 0;
    let mut lowercase_count = 0;
    let mut title_case = true;

    for byte in prefix.bytes().filter(u8::is_ascii_alphabetic) {
        let uppercase = byte.is_ascii_uppercase();
        if letter_count == 0 {
            title_case = uppercase;
        } else if uppercase {
            title_case = false;
        }
        letter_count += 1;
        if uppercase {
            uppercase_count += 1;
        } else {
            lowercase_count += 1;
        }
    }

    if uppercase_count == letter_count {
        CapitalizationStyle::Uppercase
    } else if lowercase_count == letter_count {
        CapitalizationStyle::Lowercase
    } else if title_case {
        CapitalizationStyle::TitleCase
    } else {
        CapitalizationStyle::Mixed
    }
}

#[cfg(test)]
mod context_ranking_tests {
    use super::{contextual_protected_completion, select_completion};

    #[test]
    fn technical_context_overrides_a_conflicting_native_completion() {
        assert_eq!(
            select_completion("melt", "install ", Some("melting")),
            Some("meltano".into())
        );
        assert_eq!(
            select_completion("postgr", "query ", Some("postgraduate")),
            Some("postgresql".into())
        );
        assert_eq!(
            select_completion("Postgr", "query ", Some("postgraduate")),
            Some("Postgresql".into())
        );
        assert_eq!(
            select_completion("POSTGR", "query ", Some("postgraduate")),
            Some("POSTGRESQL".into())
        );
    }

    #[test]
    fn generic_or_ambiguous_context_keeps_native_completion() {
        assert_eq!(
            select_completion("melt", "please ", Some("melting")),
            Some("melting".into())
        );
        assert_eq!(
            select_completion("py", "install ", Some("python")),
            Some("python".into())
        );
    }

    #[test]
    fn technical_context_abstains_for_ambiguous_protected_prefixes() {
        for (prefix, context) in [
            ("grap", "query the "),
            ("cloudf", "configure "),
            ("svelte", "deploy the "),
            ("tailw", "install "),
            ("react", "install "),
            ("rust", "install "),
            ("git", "install "),
            ("sql", "install "),
            ("next", "install "),
            ("node", "server in "),
        ] {
            assert_eq!(contextual_protected_completion(prefix, context), None);
        }
    }

    #[test]
    fn ambiguous_protected_prefixes_only_accept_protected_native_candidates() {
        assert_eq!(
            select_completion("grap", "query the ", Some("graph")),
            Some("graph".into())
        );
        assert_eq!(
            select_completion("cloudf", "configure ", Some("cloudfront")),
            Some("cloudfront".into())
        );
        assert_eq!(
            select_completion("tailw", "install ", Some("tailwind")),
            Some("tailwind".into())
        );
        assert_eq!(
            select_completion("react", "install ", Some("reactor")),
            None
        );
        assert_eq!(
            select_completion("react", "install ", Some("reactjs")),
            Some("reactjs".into())
        );
        assert_eq!(select_completion("rust", "install ", Some("rusted")), None);
        assert_eq!(
            select_completion("git", "install ", Some("github")),
            Some("github".into())
        );
        assert_eq!(
            select_completion("sql", "install ", Some("sqlite")),
            Some("sqlite".into())
        );
        assert_eq!(
            select_completion("next", "install ", Some("nextjs")),
            Some("nextjs".into())
        );

        assert_eq!(select_completion("node", "server in ", Some("nodes")), None);
        assert_eq!(
            select_completion("node", "server in ", Some("nodejs")),
            Some("nodejs".into())
        );
    }

    #[test]
    fn technical_context_uses_protected_fallback_when_native_is_absent() {
        assert_eq!(
            select_completion("postgr", "query ", None),
            Some("postgresql".into())
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{
        complete_candidate, is_completion_prefix, is_valid_completion,
        trailing_completion_prefix_and_context, MAX_COMPLETION_WORD_BYTES,
    };

    #[test]
    fn bounds_prefixes_and_candidate_extensions() {
        let maximum_prefix = "a".repeat(MAX_COMPLETION_WORD_BYTES);
        let too_long = "a".repeat(MAX_COMPLETION_WORD_BYTES + 1);
        assert!(is_completion_prefix("ab"));
        assert!(is_completion_prefix(&maximum_prefix));
        assert!(!is_completion_prefix("a"));
        assert!(!is_completion_prefix("éa"));
        assert!(!is_completion_prefix("ab!"));
        assert!(!is_completion_prefix(&too_long));
        assert!(is_completion_prefix("can'"));
        assert!(!is_valid_completion("ab", "ab"));
        assert!(!is_valid_completion("ab", "acorn"));
        assert!(!is_valid_completion("ab", "a-b"));
        assert!(!is_valid_completion("ab", &too_long));
        assert!(!is_valid_completion(&maximum_prefix, &maximum_prefix));
        let near_limit_prefix = "a".repeat(MAX_COMPLETION_WORD_BYTES - 1);
        let maximum_candidate = format!("{near_limit_prefix}b");
        assert!(is_valid_completion(&near_limit_prefix, &maximum_candidate));
        assert!(is_valid_completion("ab", "about"));
    }

    #[test]
    fn retains_typed_capitalization_style() {
        assert_eq!(complete_candidate("hel", "Hello"), Some("hello".into()));
        assert_eq!(complete_candidate("Hel", "hello"), Some("Hello".into()));
        assert_eq!(complete_candidate("HEL", "hello"), Some("HELLO".into()));
        assert_eq!(complete_candidate("iPh", "iphone"), Some("iPhone".into()));
    }

    #[test]
    fn extracts_only_bounded_ascii_prefixes_at_end_of_last_line() {
        assert_eq!(
            trailing_completion_prefix_and_context("earlier line\nplease receiv"),
            Some(("receiv", "please "))
        );
        assert_eq!(
            trailing_completion_prefix_and_context("line\ncan'"),
            Some(("can'", ""))
        );
        for text in ["", "word ", "word!", "a", "éa", "line\n"] {
            assert_eq!(
                trailing_completion_prefix_and_context(text),
                None,
                "{text:?}"
            );
        }

        let maximum = "a".repeat(MAX_COMPLETION_WORD_BYTES);
        assert_eq!(
            trailing_completion_prefix_and_context(&maximum),
            Some((maximum.as_str(), ""))
        );
        assert_eq!(
            trailing_completion_prefix_and_context(&format!("{maximum}a")),
            None
        );
    }

    #[test]
    fn finds_short_prefix_after_a_long_context() {
        let text = format!("{}-receiv", "a".repeat(1000));
        assert_eq!(
            trailing_completion_prefix_and_context(&text),
            Some(("receiv", &text[..text.len() - "receiv".len()]))
        );
    }
}
