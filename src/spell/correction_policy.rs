//! Applies conservative, bounded validation to native spelling suggestions.

use super::SpellError;

/// Maximum accepted word length in bytes, enforced before native or distance processing.
pub(super) const MAX_WORD_BYTES: usize = 64;

pub(super) const PROTECTED_TECHNICAL_TERMS: &[&str] = &[
    "actix",
    "asyncio",
    "axum",
    "biome",
    "bun",
    "clickhouse",
    "clippy",
    "cloudflare",
    "cloudfront",
    "cpython",
    "deno",
    "dotenv",
    "esbuild",
    "eslint",
    "fastapi",
    "git",
    "github",
    "gitlab",
    "graph",
    "graphql",
    "gunicorn",
    "heroku",
    "inngest",
    "jest",
    "jinja",
    "kafka",
    "kotlin",
    "kubernetes",
    "kustomize",
    "langchain",
    "logcat",
    "malloc",
    "Meltano",
    "next",
    "nextjs",
    "node",
    "nodejs",
    "numpy",
    "nuxt",
    "oauth",
    "opentelemetry",
    "pandas",
    "pnpm",
    "PostgreSQL",
    "prisma",
    "pydantic",
    "pyright",
    "pytest",
    "qdrant",
    "react",
    "reactjs",
    "reqwest",
    "rust",
    "rustfmt",
    "serde",
    "sql",
    "sqlite",
    "sqlx",
    "supabase",
    "svelte",
    "sveltekit",
    "tailwind",
    "tailwindcss",
    "terraform",
    "tokio",
    "traefik",
    "uvicorn",
    "valibot",
    "vite",
    "vitest",
    "webassembly",
    "webpack",
    "worktree",
    "zod",
];
/// Result of the bounded exact lookup performed before consulting the native backend.
pub(super) enum ExactCorrection {
    NotFound,
    RejectedCapitalization,
    Accepted(String),
}

/// Looks up unambiguous coding-prompt typos and preserves supported capitalization.
pub(super) fn exact_correction(word: &str) -> ExactCorrection {
    let style = capitalization_style(word);
    let lowercase;
    let lookup = if style == CapitalizationStyle::Lower {
        word
    } else {
        lowercase = word.to_ascii_lowercase();
        &lowercase
    };

    let correction = match lookup {
        "accomodate" => "accommodate",
        "accomodation" => "accommodation",
        "acquitance" => "acquaintance",
        "adress" => "address",
        "authntication" => "authentication",
        "componant" => "component",
        "configuraton" => "configuration",
        "consistant" => "consistent",
        "definately" => "definitely",
        "definatly" => "definitely",
        "deply" => "deploy",
        "dependecy" => "dependency",
        "environemnt" => "environment",
        "errror" => "error",
        "explian" => "explain",
        "explainn" => "explain",
        "functon" => "function",
        "handeling" => "handling",
        "improvment" => "improvement",
        "independant" => "independent",
        "knowlege" => "knowledge",
        "langauge" => "language",
        "manuever" => "maneuver",
        "minumum" => "minimum",
        "mispeling" => "misspelling",
        "neurel" => "neural",
        "occured" => "occurred",
        "occurence" => "occurrence",
        "paramater" => "parameter",
        "paramter" => "parameter",
        "pleaes" => "please",
        "recieve" => "receive",
        "refractor" => "refactor",
        "repositry" => "repository",
        "responce" => "response",
        "seperately" => "separately",
        "seperation" => "separation",
        "serialise" => "serialize",
        "servcie" => "service",
        "succesful" => "successful",
        "teh" => "the",
        "tommorow" => "tomorrow",
        "treshold" => "threshold",
        "wich" => "which",
        _ => return ExactCorrection::NotFound,
    };

    match style {
        CapitalizationStyle::Lower => ExactCorrection::Accepted(correction.to_owned()),
        CapitalizationStyle::Upper => ExactCorrection::Accepted(correction.to_ascii_uppercase()),
        CapitalizationStyle::Title => {
            let mut correction = correction.to_owned();
            correction
                .get_mut(..1)
                .expect("exact corrections are nonempty")
                .make_ascii_uppercase();
            ExactCorrection::Accepted(correction)
        }
        CapitalizationStyle::Mixed => ExactCorrection::RejectedCapitalization,
    }
}

/// Limits native lookup to safe capitalization styles and nontechnical vocabulary.
pub(super) fn allows_native_lookup(word: &str) -> bool {
    matches!(
        capitalization_style(word),
        CapitalizationStyle::Lower | CapitalizationStyle::Title
    ) && !PROTECTED_TECHNICAL_TERMS
        .iter()
        .any(|term| word.eq_ignore_ascii_case(term))
}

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

    let Some(distance) = damerau_levenshtein(original, suggestion) else {
        return Ok(false);
    };
    Ok((1..=2).contains(&distance))
}

/// Checks for a nonempty ASCII word containing letters and apostrophes only.
pub(super) fn is_ascii_word(word: &str) -> bool {
    let mut has_letter = false;
    for byte in word.bytes() {
        if byte.is_ascii_alphabetic() {
            has_letter = true;
        } else if byte != b'\'' {
            return false;
        }
    }
    has_letter
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum CapitalizationStyle {
    Lower,
    Upper,
    Title,
    Mixed,
}

fn capitalization_style(word: &str) -> CapitalizationStyle {
    let mut letters = word.bytes().filter(u8::is_ascii_alphabetic);
    let Some(first) = letters.next() else {
        return CapitalizationStyle::Mixed;
    };
    let mut has_lower = first.is_ascii_lowercase();
    let mut has_upper = first.is_ascii_uppercase();
    let mut rest_are_lower = true;

    for letter in letters {
        has_lower |= letter.is_ascii_lowercase();
        has_upper |= letter.is_ascii_uppercase();
        rest_are_lower &= letter.is_ascii_lowercase();
    }

    if !has_upper {
        CapitalizationStyle::Lower
    } else if !has_lower {
        CapitalizationStyle::Upper
    } else if first.is_ascii_uppercase() && rest_are_lower {
        CapitalizationStyle::Title
    } else {
        CapitalizationStyle::Mixed
    }
}

fn damerau_levenshtein(left: &str, right: &str) -> Option<usize> {
    const MATRIX_WIDTH: usize = MAX_WORD_BYTES + 2;

    let left = left.as_bytes();
    let right = right.as_bytes();
    let left_len = left.len();
    let right_len = right.len();
    if left_len > MAX_WORD_BYTES || right_len > MAX_WORD_BYTES {
        return None;
    }
    let max_distance = left_len + right_len;
    let mut matrix = [0usize; MATRIX_WIDTH * MATRIX_WIDTH];
    let mut last_seen = [0usize; 256];
    let cell = |row: usize, column: usize| row * MATRIX_WIDTH + column;

    matrix[0] = max_distance;
    for index in 0..=left_len {
        matrix[cell(index + 1, 0)] = max_distance;
        matrix[cell(index + 1, 1)] = index;
    }
    for index in 0..=right_len {
        matrix[cell(0, index + 1)] = max_distance;
        matrix[cell(1, index + 1)] = index;
    }

    for left_index in 1..=left_len {
        let mut last_match_column = 0usize;
        for right_index in 1..=right_len {
            let right_byte = right[right_index - 1];
            let previous_row = last_seen[right_byte.to_ascii_lowercase() as usize];
            let previous_column = last_match_column;
            let substitution_cost =
                usize::from(!left[left_index - 1].eq_ignore_ascii_case(&right_byte));
            if substitution_cost == 0 {
                last_match_column = right_index;
            }

            let substitution = matrix[cell(left_index, right_index)] + substitution_cost;
            let insertion = matrix[cell(left_index + 1, right_index)] + 1;
            let deletion = matrix[cell(left_index, right_index + 1)] + 1;
            let transposition = matrix[cell(previous_row, previous_column)]
                + (left_index - previous_row - 1)
                + 1
                + (right_index - previous_column - 1);
            matrix[cell(left_index + 1, right_index + 1)] =
                substitution.min(insertion).min(deletion).min(transposition);
        }
        last_seen[left[left_index - 1].to_ascii_lowercase() as usize] = left_index;
    }

    Some(matrix[cell(left_len + 1, right_len + 1)])
}

#[cfg(test)]
mod tests {
    use super::{
        accept_suggestion, allows_native_lookup, damerau_levenshtein, exact_correction,
        ExactCorrection, MAX_WORD_BYTES,
    };
    use crate::spell::SpellError;

    #[test]
    fn exact_corrections_preserve_supported_capitalization() {
        for (original, expected) in [
            ("refractor", "refactor"),
            ("REFRACTOR", "REFACTOR"),
            ("Refractor", "Refactor"),
            ("independant", "independent"),
            ("INDEPENDANT", "INDEPENDENT"),
            ("Independant", "Independent"),
            ("treshold", "threshold"),
            ("TRESHOLD", "THRESHOLD"),
            ("Treshold", "Threshold"),
            ("responce", "response"),
            ("RESPONCE", "RESPONSE"),
            ("Responce", "Response"),
            ("consistant", "consistent"),
            ("CONSISTANT", "CONSISTENT"),
            ("Consistant", "Consistent"),
            ("minumum", "minimum"),
            ("MINUMUM", "MINIMUM"),
            ("Minumum", "Minimum"),
            ("seperation", "separation"),
            ("SEPERATION", "SEPARATION"),
            ("Seperation", "Separation"),
            ("acquitance", "acquaintance"),
            ("ACQUITANCE", "ACQUAINTANCE"),
            ("Acquitance", "Acquaintance"),
            ("knowlege", "knowledge"),
            ("KNOWLEGE", "KNOWLEDGE"),
            ("Knowlege", "Knowledge"),
            ("manuever", "maneuver"),
            ("MANUEVER", "MANEUVER"),
            ("Manuever", "Maneuver"),
            ("succesful", "successful"),
            ("SUCCESFUL", "SUCCESSFUL"),
            ("Succesful", "Successful"),
            ("accomodation", "accommodation"),
            ("ACCOMODATION", "ACCOMMODATION"),
            ("Accomodation", "Accommodation"),
            ("definately", "definitely"),
            ("DEFINATELY", "DEFINITELY"),
            ("Definately", "Definitely"),
            ("mispeling", "misspelling"),
            ("MISPELING", "MISSPELLING"),
            ("Mispeling", "Misspelling"),
            ("seperately", "separately"),
            ("SEPERATELY", "SEPARATELY"),
            ("Seperately", "Separately"),
            ("tommorow", "tomorrow"),
            ("TOMMOROW", "TOMORROW"),
            ("Tommorow", "Tomorrow"),
        ] {
            assert!(matches!(
                exact_correction(original),
                ExactCorrection::Accepted(correction) if correction == expected
            ));
        }
    }

    #[test]
    fn exact_corrections_reject_mixed_capitalization_and_leave_unknown_words_alone() {
        assert!(matches!(
            exact_correction("ReFractor"),
            ExactCorrection::RejectedCapitalization
        ));
        for word in [
            "IndepEndant",
            "TreshOld",
            "ResponCe",
            "ConsIstant",
            "MinuMum",
            "SeperAtion",
            "AcquitAnce",
            "KnowlEge",
            "ManUever",
            "SuccEsful",
            "AcComodation",
            "DefInately",
            "MisPeling",
            "SeperAtely",
            "ToMmorow",
        ] {
            assert!(matches!(
                exact_correction(word),
                ExactCorrection::RejectedCapitalization
            ));
        }
        assert!(matches!(
            exact_correction("ordinary"),
            ExactCorrection::NotFound
        ));
    }

    #[test]
    fn native_lookup_rejects_only_unsafe_styles_and_exact_technical_terms() {
        for word in [
            "webpack",
            "Webpack",
            "actix",
            "asyncio",
            "esbuild",
            "eslint",
            "jinja",
            "oauth",
            "opentelemetry",
            "postgresql",
            "PostgreSQL",
            "supabase",
            "webassembly",
            "worktree",
            "nuxt",
            "Nuxt",
            "gunicorn",
            "inngest",
            "kustomize",
            "meltano",
            "next",
            "nextjs",
            "node",
            "nodejs",
            "pytest",
            "qdrant",
            "traefik",
            "react",
            "reactjs",
            "rust",
            "rustfmt",
            "sql",
            "sqlite",
            "sqlx",
            "valibot",
            "zod",
            "clickhouse",
            "cloudflare",
            "cloudfront",
            "git",
            "github",
            "gitlab",
            "graph",
            "graphql",
            "kubernetes",
            "langchain",
            "svelte",
            "sveltekit",
            "tailwind",
            "tailwindcss",
            "terraform",
            "mixedCase",
            "HTTP",
        ] {
            assert!(!allows_native_lookup(word), "{word:?}");
        }

        for word in ["ordinary", "Ordinary", "webpacks", "oauthing"] {
            assert!(allows_native_lookup(word), "{word:?}");
        }
    }

    #[test]
    fn required_exact_corrections_pass_the_existing_policy() {
        for (original, expected) in [
            ("explian", "explain"),
            ("neurel", "neural"),
            ("pleaes", "please"),
            ("refractor", "refactor"),
            ("functon", "function"),
            ("teh", "the"),
            ("authntication", "authentication"),
            ("recieve", "receive"),
            ("serialise", "serialize"),
            ("explainn", "explain"),
            ("componant", "component"),
            ("deply", "deploy"),
            ("servcie", "service"),
            ("definatly", "definitely"),
            ("errror", "error"),
            ("handeling", "handling"),
            ("improvment", "improvement"),
            ("accomodate", "accommodate"),
            ("adress", "address"),
            ("wich", "which"),
            ("occurence", "occurrence"),
            ("paramater", "parameter"),
            ("configuraton", "configuration"),
            ("independant", "independent"),
            ("responce", "response"),
            ("treshold", "threshold"),
            ("consistant", "consistent"),
            ("minumum", "minimum"),
            ("seperation", "separation"),
            ("acquitance", "acquaintance"),
            ("knowlege", "knowledge"),
            ("manuever", "maneuver"),
            ("succesful", "successful"),
            ("accomodation", "accommodation"),
            ("definately", "definitely"),
            ("mispeling", "misspelling"),
            ("seperately", "separately"),
            ("tommorow", "tomorrow"),
        ] {
            let ExactCorrection::Accepted(correction) = exact_correction(original) else {
                panic!("missing exact correction for {original:?}");
            };
            assert_eq!(correction, expected);
            assert!(accept_suggestion(original, &correction).expect("valid suggestion"));
        }
    }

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
    fn preserves_current_capitalization_policy() {
        for (original, suggestion, expected) in [
            ("word", "wrod", true),
            ("WORD", "WROD", true),
            ("Word", "Wrod", true),
            ("wORd", "wROd", true),
            ("Word", "word", false),
            ("word", "WORD", false),
        ] {
            assert_eq!(
                accept_suggestion(original, suggestion),
                Ok(expected),
                "{original:?} -> {suggestion:?}"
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
