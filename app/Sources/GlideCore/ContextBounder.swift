import Foundation

/// Bounds text that may leave the device or be stored in a `FieldSnapshot`.
public enum ContextBounder {
    /// Maximum prefix size in UTF-8 bytes (spec section 2, rule 5).
    public static let maxPrefixBytes = 256

    /// Returns the last `maxBytes` UTF-8 bytes of `text`, moved forward to a scalar boundary.
    ///
    /// The result is never longer than `maxBytes` and is always valid UTF-8. A multi-byte
    /// scalar that straddles the cut is dropped entirely rather than split.
    public static func boundedPrefix(_ text: String, maxBytes: Int = maxPrefixBytes) -> String {
        let utf8 = text.utf8
        guard utf8.count > maxBytes, maxBytes > 0 else {
            return maxBytes > 0 ? text : ""
        }
        var start = utf8.index(utf8.endIndex, offsetBy: -maxBytes)
        while start < utf8.endIndex, (utf8[start] & 0xC0) == 0x80 {
            start = utf8.index(after: start)
        }
        return String(decoding: utf8[start...], as: UTF8.self)
    }
}
