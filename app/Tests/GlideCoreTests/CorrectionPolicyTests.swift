import XCTest
@testable import GlideCore

/// Ports the test cases from `src/spell/correction_policy.rs`, with the spec's stricter rules
/// (3-64 letters, mixed capitalization rejected) applied.
final class CorrectionPolicyTests: XCTestCase {
    func testExactCorrectionsPreserveSupportedCapitalization() {
        for (original, expected) in [
            ("refractor", "refactor"), ("REFRACTOR", "REFACTOR"), ("Refractor", "Refactor"),
            ("independant", "independent"), ("INDEPENDANT", "INDEPENDENT"), ("Independant", "Independent"),
            ("treshold", "threshold"), ("TRESHOLD", "THRESHOLD"), ("Treshold", "Threshold"),
            ("responce", "response"), ("RESPONCE", "RESPONSE"), ("Responce", "Response"),
            ("consistant", "consistent"), ("CONSISTANT", "CONSISTENT"), ("Consistant", "Consistent"),
            ("minumum", "minimum"), ("MINUMUM", "MINIMUM"), ("Minumum", "Minimum"),
            ("seperation", "separation"), ("SEPERATION", "SEPARATION"), ("Seperation", "Separation"),
            ("acquitance", "acquaintance"), ("ACQUITANCE", "ACQUAINTANCE"), ("Acquitance", "Acquaintance"),
            ("knowlege", "knowledge"), ("KNOWLEGE", "KNOWLEDGE"), ("Knowlege", "Knowledge"),
            ("manuever", "maneuver"), ("MANUEVER", "MANEUVER"), ("Manuever", "Maneuver"),
            ("succesful", "successful"), ("SUCCESFUL", "SUCCESSFUL"), ("Succesful", "Successful"),
            ("accomodation", "accommodation"), ("ACCOMODATION", "ACCOMMODATION"), ("Accomodation", "Accommodation"),
            ("definately", "definitely"), ("DEFINATELY", "DEFINITELY"), ("Definately", "Definitely"),
            ("mispeling", "misspelling"), ("MISPELING", "MISSPELLING"), ("Mispeling", "Misspelling"),
            ("seperately", "separately"), ("SEPERATELY", "SEPARATELY"), ("Seperately", "Separately"),
            ("tommorow", "tomorrow"), ("TOMMOROW", "TOMORROW"), ("Tommorow", "Tomorrow"),
        ] {
            XCTAssertEqual(CorrectionPolicy.exactCorrection(for: original), expected, original)
        }
    }

    func testExactCorrectionsRejectMixedCapitalizationAndIgnoreUnknownWords() {
        XCTAssertNil(CorrectionPolicy.exactCorrection(for: "ReFractor"))
        for word in [
            "IndepEndant", "TreshOld", "ResponCe", "ConsIstant", "MinuMum", "SeperAtion", "AcquitAnce",
            "KnowlEge", "ManUever", "SuccEsful", "AcComodation", "DefInately", "MisPeling", "SeperAtely", "ToMmorow",
        ] {
            XCTAssertNil(CorrectionPolicy.exactCorrection(for: word), word)
        }
        XCTAssertNil(CorrectionPolicy.exactCorrection(for: "ordinary"))
    }

    func testNativeLookupRejectsUnsafeStylesAndProtectedTerms() {
        for word in [
            "webpack", "Webpack", "actix", "asyncio", "esbuild", "eslint", "jinja", "oauth", "opentelemetry",
            "postgresql", "PostgreSQL", "supabase", "webassembly", "worktree", "nuxt", "Nuxt", "gunicorn",
            "inngest", "kustomize", "meltano", "next", "nextjs", "node", "nodejs", "pytest", "qdrant",
            "traefik", "react", "reactjs", "rust", "rustfmt", "sql", "sqlite", "sqlx", "valibot", "zod",
            "clickhouse", "cloudflare", "cloudfront", "git", "github", "gitlab", "graph", "graphql",
            "kubernetes", "langchain", "svelte", "sveltekit", "tailwind", "tailwindcss", "terraform",
            "mixedCase", "HTTP",
        ] {
            XCTAssertFalse(CorrectionPolicy.allowsNativeLookup(word), word)
        }
        for word in ["ordinary", "Ordinary", "webpacks", "oauthing"] {
            XCTAssertTrue(CorrectionPolicy.allowsNativeLookup(word), word)
        }
    }

    func testRequiredExactCorrectionsPassTheAcceptancePolicy() {
        for (original, expected) in [
            ("explian", "explain"), ("neurel", "neural"), ("pleaes", "please"), ("refractor", "refactor"),
            ("functon", "function"), ("teh", "the"), ("authntication", "authentication"), ("recieve", "receive"),
            ("serialise", "serialize"), ("explainn", "explain"), ("componant", "component"), ("deply", "deploy"),
            ("servcie", "service"), ("definatly", "definitely"), ("errror", "error"), ("handeling", "handling"),
            ("improvment", "improvement"), ("accomodate", "accommodate"), ("adress", "address"), ("wich", "which"),
            ("occurence", "occurrence"), ("paramater", "parameter"), ("configuraton", "configuration"),
            ("independant", "independent"), ("responce", "response"), ("treshold", "threshold"),
            ("consistant", "consistent"), ("minumum", "minimum"), ("seperation", "separation"),
            ("acquitance", "acquaintance"), ("knowlege", "knowledge"), ("manuever", "maneuver"),
            ("succesful", "successful"), ("accomodation", "accommodation"), ("definately", "definitely"),
            ("mispeling", "misspelling"), ("seperately", "separately"), ("tommorow", "tomorrow"),
        ] {
            let correction = CorrectionPolicy.exactCorrection(for: original)
            XCTAssertEqual(correction, expected, original)
            XCTAssertTrue(CorrectionPolicy.accepts(original: original, suggestion: expected), original)
        }
    }

    func testAcceptsOneOrTwoDamerauEditsIncludingTransposition() {
        XCTAssertTrue(CorrectionPolicy.accepts(original: "teh", suggestion: "the"))
        XCTAssertTrue(CorrectionPolicy.accepts(original: "speling", suggestion: "spelling"))
        XCTAssertTrue(CorrectionPolicy.accepts(original: "abcdef", suggestion: "abxyef"))
        XCTAssertEqual(CorrectionPolicy.damerauLevenshtein("ca", "abc"), 2)
        XCTAssertTrue(CorrectionPolicy.accepts(original: "teh", suggestion: "thee"))
    }

    func testRejectsExactFarAndCaseChangedSuggestions() {
        XCTAssertFalse(CorrectionPolicy.accepts(original: "the", suggestion: "the"))
        XCTAssertFalse(CorrectionPolicy.accepts(original: "teh", suggestion: "definitely"))
        XCTAssertFalse(CorrectionPolicy.accepts(original: "teh", suggestion: "The"))
        XCTAssertTrue(CorrectionPolicy.accepts(original: "Teh", suggestion: "The"))
    }

    func testRejectsEmptyNonAsciiAndControlBearingSuggestions() {
        for suggestion in ["", "café", "the\n", "the\t", "the\u{7f}", "th"] {
            XCTAssertFalse(CorrectionPolicy.accepts(original: "teh", suggestion: suggestion), suggestion.debugDescription)
        }
    }

    func testCapitalizationPolicyMatchesStyles() {
        for (original, suggestion, expected) in [
            ("word", "wrod", true),
            ("WORD", "WROD", true),
            ("Word", "Wrod", true),
            ("Word", "word", false),
            ("word", "WORD", false),
            // The Rust policy accepts matching mixed styles. The spec rejects mixed case outright.
            ("wORd", "wROd", false),
        ] {
            XCTAssertEqual(CorrectionPolicy.accepts(original: original, suggestion: suggestion), expected, "\(original) -> \(suggestion)")
        }
    }

    func testRejectsOversizedSuggestionsBeforeDistanceCalculation() {
        let suggestion = String(repeating: "a", count: CorrectionPolicy.maximumWordLength + 1)
        XCTAssertFalse(CorrectionPolicy.accepts(original: "teh", suggestion: suggestion))
        XCTAssertNil(CorrectionPolicy.damerauLevenshtein("teh", suggestion))
    }

    func testRejectsWordsOutsideTheThreeToSixtyFourLetterWindow() {
        XCTAssertFalse(CorrectionPolicy.accepts(original: "ox", suggestion: "o"))
        XCTAssertFalse(CorrectionPolicy.accepts(original: "a", suggestion: "b"))
        XCTAssertFalse(CorrectionPolicy.accepts(original: "foo bar", suggestion: "foo"))
        XCTAssertFalse(CorrectionPolicy.accepts(original: "1234", suggestion: "1235"))
    }

    func testPlanCorrectsTrailingWordAndReportsReplacedCount() {
        XCTAssertEqual(
            CorrectionPolicy.plan(prefix: "I think teh", suggest: { _ in nil }),
            CorrectionPlan(original: "teh", replacement: "the")
        )
        XCTAssertEqual(CorrectionPolicy.plan(prefix: "TEH", suggest: { _ in nil })?.replacement, "THE")
        XCTAssertEqual(CorrectionPolicy.plan(prefix: "Teh", suggest: { _ in nil })?.replacement, "The")
        XCTAssertEqual(CorrectionPolicy.plan(prefix: "fix teh", suggest: { _ in nil })?.replacedCount, 3)
    }

    func testPlanUsesSpellcheckerOnlyForSafeWords() {
        let plan = CorrectionPolicy.plan(prefix: "helo", suggest: { word in
            XCTAssertEqual(word, "helo")
            return "hello"
        })
        XCTAssertEqual(plan, CorrectionPlan(original: "helo", replacement: "hello"))
    }

    func testPlanChoosesFirstValidCandidateInOrder() {
        let plan = CorrectionPolicy.plan(prefix: "helo", candidates: { _ in ["elephant", "Hello", "hello", "hallo"] })
        XCTAssertEqual(plan, CorrectionPlan(original: "helo", replacement: "hello"))
    }

    func testPlanConsidersAtMostMaximumCandidates() {
        var padded = Array(repeating: "elephant", count: CorrectionPolicy.maximumCandidates)
        padded.append("hello")
        XCTAssertNil(CorrectionPolicy.plan(prefix: "helo", candidates: { _ in padded }))
        let within = Array(repeating: "elephant", count: CorrectionPolicy.maximumCandidates - 1) + ["hello"]
        XCTAssertEqual(CorrectionPolicy.plan(prefix: "helo", candidates: { _ in within })?.replacement, "hello")
    }

    func testPlanDoesNotConsultCandidatesForExactCorrections() {
        var consulted = false
        let plan = CorrectionPolicy.plan(prefix: "teh", candidates: { _ in
            consulted = true
            return []
        })
        XCTAssertEqual(plan?.replacement, "the")
        XCTAssertFalse(consulted)
    }

    func testPlanNeverConsultsSpellcheckerForProtectedOrMixedWords() {
        var consulted = false
        let spy: (String) -> String? = { _ in
            consulted = true
            return "reacts"
        }
        XCTAssertNil(CorrectionPolicy.plan(prefix: "use react", suggest: spy))
        XCTAssertNil(CorrectionPolicy.plan(prefix: "WoRd", suggest: spy))
        XCTAssertFalse(consulted)
    }

    func testPlanRejectsSpellcheckerSuggestionsThatFailValidation() {
        XCTAssertNil(CorrectionPolicy.plan(prefix: "helo", suggest: { _ in "elephant" }))
        XCTAssertNil(CorrectionPolicy.plan(prefix: "helo", suggest: { _ in "Hello" }))
        XCTAssertNil(CorrectionPolicy.plan(prefix: "helo", suggest: { _ in nil }))
    }

    func testPlanIgnoresWordsInsideLargerTokensAndNonAsciiWords() {
        XCTAssertNil(CorrectionPolicy.plan(prefix: "v2teh", suggest: { _ in nil }))
        XCTAssertNil(CorrectionPolicy.plan(prefix: "a_teh", suggest: { _ in nil }))
        XCTAssertNil(CorrectionPolicy.plan(prefix: "café", suggest: { _ in "cafe" }))
        XCTAssertNil(CorrectionPolicy.plan(prefix: "teh ", suggest: { _ in nil }))
        XCTAssertNil(CorrectionPolicy.plan(prefix: "", suggest: { _ in nil }))
    }

    func testTrailingWordAllowsPunctuationBoundaryBeforeWord() {
        XCTAssertEqual(CorrectionPolicy.trailingWord(in: "hello, teh"), "teh")
        XCTAssertEqual(CorrectionPolicy.trailingWord(in: "don't"), "don't")
    }
}
