import Foundation

/// On-disk shape of `Resources/tier0.json`, produced by `app/scripts/build-tier0.py`.
public struct Tier0Table: Codable, Equatable, Sendable {
    public let version: Int
    public let source: String
    public let minCount: Int
    public let unigrams: [String: Int]
    public let bigrams: [String: [String: Int]]

    public init(version: Int, source: String, minCount: Int, unigrams: [String: Int], bigrams: [String: [String: Int]]) {
        self.version = version
        self.source = source
        self.minCount = minCount
        self.unigrams = unigrams
        self.bigrams = bigrams
    }

    public static let empty = Tier0Table(version: 1, source: "", minCount: 0, unigrams: [:], bigrams: [:])
}

/// Instant, offline next-word and word-completion predictor. Returns a suffix only.
///
/// Order of rules for a prefix:
/// 1. Partial word non-empty: a bigram continuation of the previous word that starts with the partial word.
/// 2. Partial word is a known word with followers: " " plus its most likely follower.
/// 3. Partial word non-empty: the most frequent unigram that extends it.
/// 4. Partial word empty after whitespace: the most likely follower of the previous word.
public struct Tier0Predictor: Sendable {
    private struct Ranked: Sendable {
        let word: String
        let count: Int
    }

    /// The table bundled with GlideCore. Empty if the resource cannot be decoded.
    public static let bundled: Tier0Predictor = {
        guard
            let url = Bundle.module.url(forResource: "tier0", withExtension: "json"),
            let data = try? Data(contentsOf: url),
            let table = try? JSONDecoder().decode(Tier0Table.self, from: data)
        else {
            return Tier0Predictor(table: .empty)
        }
        return Tier0Predictor(table: table)
    }()

    private let unigrams: [String: Int]
    private let followers: [String: [Ranked]]

    public init(table: Tier0Table) {
        unigrams = table.unigrams
        followers = table.bigrams.mapValues { next in
            next.map { Ranked(word: $0.key, count: $0.value) }
                .sorted { lhs, rhs in
                    lhs.count != rhs.count ? lhs.count > rhs.count : lhs.word < rhs.word
                }
        }
    }

    /// True when the table has no words, so the predictor never suggests anything.
    public var isEmpty: Bool {
        unigrams.isEmpty
    }

    /// Returns the suffix to insert after `prefix`, or nil when there is no confident prediction.
    public func suffix(for prefix: String) -> String? {
        let partial = WordScanner.trailingWord(in: prefix)
        let context = prefix.dropLast(partial.count)
        let precedingWord = Self.precedingWord(inContextBefore: context)

        if partial.isEmpty {
            guard let precedingWord, let next = followers[precedingWord]?.first else { return nil }
            return next.word
        }

        if partial.count >= 2, partial == partial.uppercased() {
            return nil
        }
        let lowerPartial = partial.lowercased()

        if let precedingWord, let next = followers[precedingWord]?.first(where: {
            $0.word.hasPrefix(lowerPartial) && $0.word.count > lowerPartial.count
        }) {
            return String(next.word.dropFirst(lowerPartial.count))
        }

        if unigrams[lowerPartial] != nil, let next = followers[lowerPartial]?.first {
            return " " + next.word
        }

        var best: Ranked?
        for (word, count) in unigrams where word.hasPrefix(lowerPartial) && word.count > lowerPartial.count {
            let candidate = Ranked(word: word, count: count)
            if let current = best {
                if candidate.count > current.count || (candidate.count == current.count && candidate.word < current.word) {
                    best = candidate
                }
            } else {
                best = candidate
            }
        }
        guard let best else { return nil }
        return String(best.word.dropFirst(lowerPartial.count))
    }

    /// The lowercased word before the caret, when it is separated from the partial word by whitespace.
    private static func precedingWord(inContextBefore context: Substring) -> String? {
        guard let last = context.last, last.isWhitespace else { return nil }
        let word = WordScanner.trailingWord(in: String(context).trimmingTrailingWhitespace())
        return word.isEmpty ? nil : word.lowercased()
    }
}

private extension String {
    func trimmingTrailingWhitespace() -> String {
        var trimmed = self
        while let last = trimmed.last, last.isWhitespace {
            trimmed.removeLast()
        }
        return trimmed
    }
}
