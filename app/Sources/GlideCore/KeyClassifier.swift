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

/// Maps key-downs to `KeyClass`. Only a plain Tab is `.tab`.
public enum KeyClassifier {
    /// Virtual key code for Tab (kVK_Tab).
    public static let tabKeyCode: Int64 = 48

    /// Shift, Control, Option, or Command with Tab is `.other`, so system shortcuts such as Command-Tab
    /// and Shift-Tab are never consumed.
    public static func classify(keyCode: Int64, modifiers: KeyModifiers = []) -> KeyClass {
        guard keyCode == tabKeyCode, modifiers.isEmpty else { return .other }
        return .tab
    }
}
