import Foundation

/// A validated, same-capitalization replacement for the trailing word before the caret.
public struct CorrectionPlan: Equatable, Sendable {
    public let original: String
    public let replacement: String

    /// Characters to replace before the caret. Words are ASCII, so this equals the UTF-8 byte count.
    public var replacedCount: Int {
        original.count
    }
}

/// Conservative autocorrect policy, ported from `src/spell/correction_policy.rs`.
///
/// A word is corrected only when it is a 3-64 character ASCII token of letters and apostrophes,
/// is not a protected technical term, uses Lower, Title, or Upper capitalization, and the
/// replacement is a 1- or 2-edit Damerau-Levenshtein neighbour with the same capitalization.
public enum CorrectionPolicy {
    public static let minimumWordLength = 3
    public static let maximumWordLength = 64
    /// Spellchecker candidates considered for one word. Bounds work before any edit-distance calculation.
    public static let maximumCandidates = 16

    /// Technical vocabulary that must never be autocorrected. Matched case-insensitively.
    public static let protectedTechnicalTerms: Set<String> = [
        "actix", "asyncio", "axum", "biome", "bun", "clickhouse", "clippy", "cloudflare", "cloudfront",
        "cpython", "deno", "dotenv", "esbuild", "eslint", "fastapi", "git", "github", "gitlab", "graph",
        "graphql", "gunicorn", "heroku", "inngest", "jest", "jinja", "kafka", "kotlin", "kubernetes",
        "kustomize", "langchain", "logcat", "malloc", "meltano", "next", "nextjs", "node", "nodejs", "numpy",
        "nuxt", "oauth", "opentelemetry", "pandas", "pnpm", "postgresql", "prisma", "pydantic", "pyright",
        "pytest", "qdrant", "react", "reactjs", "reqwest", "rust", "rustfmt", "serde", "sql", "sqlite", "sqlx",
        "supabase", "svelte", "sveltekit", "tailwind", "tailwindcss", "terraform", "tokio", "traefik",
        "uvicorn", "valibot", "vite", "vitest", "webassembly", "webpack", "worktree", "zod",
    ]

    /// Unambiguous coding-prompt typos. Applied before the spellchecker is consulted.
    static let exactCorrections: [String: String] = [
        "accomodate": "accommodate", "accomodation": "accommodation", "acquitance": "acquaintance",
        "adress": "address", "authntication": "authentication", "componant": "component",
        "configuraton": "configuration", "consistant": "consistent", "definately": "definitely",
        "definatly": "definitely", "deply": "deploy", "dependecy": "dependency",
        "environemnt": "environment", "errror": "error", "explian": "explain", "explainn": "explain",
        "functon": "function", "handeling": "handling", "improvment": "improvement",
        "independant": "independent", "knowlege": "knowledge", "langauge": "language",
        "manuever": "maneuver", "minumum": "minimum", "mispeling": "misspelling", "neurel": "neural",
        "occured": "occurred", "occurence": "occurrence", "paramater": "parameter", "paramter": "parameter",
        "pleaes": "please", "recieve": "receive", "refractor": "refactor", "repositry": "repository",
        "responce": "response", "seperately": "separately", "seperation": "separation",
        "serialise": "serialize", "servcie": "service", "succesful": "successful", "teh": "the",
        "tommorow": "tomorrow", "treshold": "threshold", "wich": "which",
    ]

    /// Returns the trailing word and confirms the character before it is not part of a larger token.
    ///
    /// Returns nil when the prefix does not end in a word, or the word follows a letter, digit, or underscore.
    public static func trailingWord(in prefix: String) -> String? {
        let word = WordScanner.trailingWord(in: prefix)
        guard !word.isEmpty else { return nil }
        if let before = prefix.dropLast(word.count).last, before.isLetter || before.isNumber || before == "_" {
            return nil
        }
        return word
    }

    /// Proposes a correction for the word at the end of `prefix`.
    ///
    /// `suggest` is the spellchecker lookup, called only for words that pass every earlier gate.
    /// It may return nil. The returned suggestion is still validated by `accepts`.
    public static func plan(prefix: String, suggest: (String) -> String?) -> CorrectionPlan? {
        plan(prefix: prefix, candidates: { word in suggest(word).map { [$0] } ?? [] })
    }

    /// Proposes a correction for the word at the end of `prefix`, choosing the first valid candidate.
    ///
    /// `candidates` is the spellchecker lookup. It is called only for words that pass every earlier gate.
    /// At most `maximumCandidates` are considered, in order, and each one is validated by `accepts`.
    public static func plan(prefix: String, candidates: (String) -> [String]) -> CorrectionPlan? {
        guard let word = trailingWord(in: prefix), isEligibleToken(word), !isProtected(word) else {
            return nil
        }
        let style = CapitalizationStyle(word)
        guard style != .mixed else { return nil }

        if let exact = exactCorrection(for: word) {
            guard accepts(original: word, suggestion: exact) else { return nil }
            return CorrectionPlan(original: word, replacement: exact)
        }
        guard allowsNativeLookup(word) else { return nil }
        let replacement = candidates(word).prefix(maximumCandidates).first {
            accepts(original: word, suggestion: $0)
        }
        guard let replacement else { return nil }
        return CorrectionPlan(original: word, replacement: replacement)
    }

    /// A word is eligible when it is 3-64 ASCII letters and apostrophes with at least one letter.
    static func isEligibleToken(_ word: String) -> Bool {
        let bytes = Array(word.utf8)
        guard (minimumWordLength...maximumWordLength).contains(bytes.count) else { return false }
        var hasLetter = false
        for byte in bytes {
            if isASCIILetter(byte) {
                hasLetter = true
            } else if byte != UInt8(ascii: "'") {
                return false
            }
        }
        return hasLetter
    }

    static func isProtected(_ word: String) -> Bool {
        protectedTechnicalTerms.contains(word.lowercased())
    }

    /// Exact typo fix with the original capitalization applied, or nil when the word is not in the table.
    static func exactCorrection(for word: String) -> String? {
        let style = CapitalizationStyle(word)
        guard style != .mixed, let correction = exactCorrections[word.lowercased()] else { return nil }
        switch style {
        case .lower, .mixed:
            return correction
        case .upper:
            return correction.uppercased()
        case .title:
            return correction.prefix(1).uppercased() + correction.dropFirst()
        }
    }

    /// Spellchecker lookup is allowed only for Lower or Title words that are not protected terms.
    static func allowsNativeLookup(_ word: String) -> Bool {
        let style = CapitalizationStyle(word)
        return (style == .lower || style == .title) && !isProtected(word)
    }

    /// True when `suggestion` is an eligible word, keeps the original capitalization, and is 1 or 2 edits away.
    static func accepts(original: String, suggestion: String) -> Bool {
        guard isEligibleToken(original), isEligibleToken(suggestion) else { return false }
        let style = CapitalizationStyle(original)
        guard style != .mixed, style == CapitalizationStyle(suggestion) else { return false }
        guard let distance = damerauLevenshtein(original, suggestion) else { return false }
        return (1...2).contains(distance)
    }

    /// Unrestricted Damerau-Levenshtein distance over ASCII-case-insensitive bytes.
    /// Returns nil when either word exceeds `maximumWordLength`.
    static func damerauLevenshtein(_ left: String, _ right: String) -> Int? {
        let a = Array(left.utf8).map(asciiLowercase)
        let b = Array(right.utf8).map(asciiLowercase)
        guard a.count <= maximumWordLength, b.count <= maximumWordLength else { return nil }

        let n = a.count
        let m = b.count
        let maxDistance = n + m
        var matrix = Array(repeating: Array(repeating: 0, count: m + 2), count: n + 2)
        matrix[0][0] = maxDistance
        for i in 0...n {
            matrix[i + 1][0] = maxDistance
            matrix[i + 1][1] = i
        }
        for j in 0...m {
            matrix[0][j + 1] = maxDistance
            matrix[1][j + 1] = j
        }

        var lastSeen = [Int](repeating: 0, count: 256)
        for i in stride(from: 1, through: n, by: 1) {
            var lastMatchColumn = 0
            for j in stride(from: 1, through: m, by: 1) {
                let previousRow = lastSeen[Int(b[j - 1])]
                let previousColumn = lastMatchColumn
                let cost = a[i - 1] == b[j - 1] ? 0 : 1
                if cost == 0 {
                    lastMatchColumn = j
                }
                let substitution = matrix[i][j] + cost
                let insertion = matrix[i + 1][j] + 1
                let deletion = matrix[i][j + 1] + 1
                let transposition = matrix[previousRow][previousColumn]
                    + (i - previousRow - 1) + 1 + (j - previousColumn - 1)
                matrix[i + 1][j + 1] = min(substitution, insertion, deletion, transposition)
            }
            lastSeen[Int(a[i - 1])] = i
        }
        return matrix[n + 1][m + 1]
    }

    private static func isASCIILetter(_ byte: UInt8) -> Bool {
        (byte >= 65 && byte <= 90) || (byte >= 97 && byte <= 122)
    }

    private static func asciiLowercase(_ byte: UInt8) -> UInt8 {
        (byte >= 65 && byte <= 90) ? byte + 32 : byte
    }
}

/// Capitalization of an ASCII word. Mixed covers every other shape and is never corrected.
enum CapitalizationStyle: Equatable {
    case lower
    case upper
    case title
    case mixed

    init(_ word: String) {
        var letters = word.utf8.filter { ($0 >= 65 && $0 <= 90) || ($0 >= 97 && $0 <= 122) }[...]
        guard let first = letters.popFirst() else {
            self = .mixed
            return
        }
        var hasLower = first >= 97
        var hasUpper = first <= 90
        var restAreLower = true
        for letter in letters {
            let isLower = letter >= 97
            hasLower = hasLower || isLower
            hasUpper = hasUpper || !isLower
            restAreLower = restAreLower && isLower
        }

        if !hasUpper {
            self = .lower
        } else if !hasLower {
            self = .upper
        } else if first <= 90 && restAreLower {
            self = .title
        } else {
            self = .mixed
        }
    }
}
