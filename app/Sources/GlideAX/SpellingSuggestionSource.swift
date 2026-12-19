//! Spellchecker candidates for autocorrect, from NSSpellChecker.

import AppKit
import GlideCore

/// Offers ASCII guesses for a misspelled word, bounded by `CorrectionPolicy.maximumCandidates`.
///
/// Returns nothing when the spellchecker accepts the word, so a correct word is never proposed for change.
/// Candidates are validated by `CorrectionPolicy` in GlideCore before any edit is made.
/// NSSpellChecker is an AppKit object: call from the main thread only.
public final class SpellingSuggestionSource {
    private let spellDocumentTag: Int

    public init() {
        spellDocumentTag = NSSpellChecker.uniqueSpellDocumentTag()
    }

    public func candidates(for word: String) -> [String] {
        let range = NSRange(location: 0, length: word.utf16.count)
        guard range.length > 0 else {
            return []
        }
        let checker = NSSpellChecker.shared
        guard checker.checkSpelling(of: word, startingAt: 0) == range else {
            return []
        }
        let guesses = checker.guesses(
            forWordRange: range,
            in: word,
            language: nil,
            inSpellDocumentWithTag: spellDocumentTag
        ) ?? []
        return guesses
            .filter { $0.utf8.allSatisfy { $0 < 0x80 } }
            .prefix(CorrectionPolicy.maximumCandidates)
            .map { $0 }
    }
}
