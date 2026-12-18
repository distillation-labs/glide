//! Pure decisions the engine adapter makes. Imports only GlideCore so the rules are unit-tested without AppKit.

import GlideCore

enum EngineRules {
    /// True when `current` is the same field the suggestion was made for: same app, same text before the caret,
    /// and not secure. Used before accepting a suggestion, so a field that changed underneath is never edited.
    static func isSameField(_ expected: FieldSnapshot, _ current: FieldSnapshot) -> Bool {
        !current.isSecure && expected.bundleID == current.bundleID && expected.prefix == current.prefix
    }

    /// The last character of `prefix` when it ends a word boundary, otherwise nil.
    static func trailingBoundary(in prefix: String) -> Character? {
        guard let last = prefix.last, KeyClassifier.isWordBoundaryCharacter(last) else {
            return nil
        }
        return last
    }

    /// The edit that corrects the word before a boundary the user typed.
    ///
    /// - Parameters:
    ///   - before: The prefix without the boundary character.
    ///   - boundary: The boundary character that follows the word. It is kept in the replacement.
    ///   - candidates: Spellchecker lookup, passed through to `CorrectionPolicy`.
    /// - Returns: The text to insert and the number of UTF-16 units to replace before the caret (the word and
    ///   the boundary), or nil when the policy has no validated correction.
    static func autocorrectEdit(
        before: String,
        boundary: Character,
        candidates: (String) -> [String]
    ) -> (text: String, replacingLast: Int)? {
        guard let plan = CorrectionPolicy.plan(prefix: before, candidates: candidates) else {
            return nil
        }
        let boundaryText = String(boundary)
        return (plan.replacement + boundaryText, (plan.original + boundaryText).utf16.count)
    }
}
