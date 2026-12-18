import Foundation

/// Modifier keys relevant to key classification. The platform layer maps CGEventFlags onto these.
public struct KeyModifiers: OptionSet, Sendable {
    public let rawValue: UInt

    public init(rawValue: UInt) {
        self.rawValue = rawValue
    }

    public static let shift = KeyModifiers(rawValue: 1 << 0)
    public static let control = KeyModifiers(rawValue: 1 << 1)
    public static let option = KeyModifiers(rawValue: 1 << 2)
    public static let command = KeyModifiers(rawValue: 1 << 3)
}

/// Maps key-downs to `KeyClass`.
///
/// Only a plain Tab is `.tab`. Space, Return, keypad Enter, and ASCII punctuation are `.wordBoundary`
/// unless Command, Control, or Option is held, because those combinations are shortcuts, not text.
public enum KeyClassifier {
    /// Virtual key code for Tab (kVK_Tab).
    public static let tabKeyCode: Int64 = 48

    /// Virtual key codes whose key always ends a word: Return (36), keypad Enter (76), and Space (49).
    static let boundaryKeyCodes: Set<Int64> = [36, 76, 49]

    /// Classifies a key-down.
    ///
    /// - Parameters:
    ///   - keyCode: Virtual key code of the event.
    ///   - modifiers: Modifiers held with the key.
    ///   - producedText: The text the key produces under the active layout, when known. Punctuation is
    ///     recognized from this text because punctuation key codes move between keyboard layouts.
    ///     Without it, only Space and Return are boundaries.
    public static func classify(keyCode: Int64, modifiers: KeyModifiers = [], producedText: String? = nil) -> KeyClass {
        if keyCode == tabKeyCode {
            return modifiers.isEmpty ? .tab : .other
        }
        guard modifiers.isDisjoint(with: [.control, .option, .command]) else {
            return .other
        }
        if boundaryKeyCodes.contains(keyCode) {
            return .wordBoundary
        }
        guard let producedText, isWordBoundaryText(producedText) else {
            return .other
        }
        return .wordBoundary
    }

    /// True when `text` is exactly one character and that character ends a word.
    public static func isWordBoundaryText(_ text: String) -> Bool {
        guard text.count == 1, let character = text.first else {
            return false
        }
        return isWordBoundaryCharacter(character)
    }

    /// True for whitespace and ASCII punctuation that ends a word. Letters, digits, apostrophes, and underscores
    /// are word characters, so they are not boundaries. Non-ASCII characters are not boundaries.
    public static func isWordBoundaryCharacter(_ character: Character) -> Bool {
        if character == "\n" || character == "\r" || character == " " {
            return true
        }
        guard character.isASCII, character != "'", character != "_" else {
            return false
        }
        guard let value = character.asciiValue else {
            return false
        }
        return (0x21...0x2F).contains(value)
            || (0x3A...0x40).contains(value)
            || (0x5B...0x60).contains(value)
            || (0x7B...0x7E).contains(value)
    }
}
