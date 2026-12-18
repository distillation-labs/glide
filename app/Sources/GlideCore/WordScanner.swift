import Foundation

/// Shared word-boundary scanning for prefixes. Words are runs of ASCII letters and apostrophes.
enum WordScanner {
    static func isWordCharacter(_ character: Character) -> Bool {
        character == "'" || (character.isASCII && character.isLetter)
    }

    /// The maximal run of word characters at the end of `text`, possibly empty.
    static func trailingWord(in text: String) -> String {
        var reversed: [Character] = []
        for character in text.reversed() {
            guard isWordCharacter(character) else { break }
            reversed.append(character)
        }
        return String(reversed.reversed())
    }
}
