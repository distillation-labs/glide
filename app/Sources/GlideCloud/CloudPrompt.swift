//! Request inputs shared by every cloud provider: the bounded prefix, instructions, and output limits.

enum CloudPrompt {
    /// Only this many trailing UTF-8 bytes of the field text may leave the device (spec section 2, rule 5).
    static let maxPrefixBytes = 256

    /// Upper bound on output tokens (spec section 4, SuggestionController clamp).
    static let maxOutputTokens = 16

    static let instructions = """
        You complete text the user is typing. Reply with only the next few words that continue the text on the same line. \
        Do not add a newline, quotes, or any explanation.
        """

    /// Returns the last `maxPrefixBytes` bytes of `text`, moved forward to a Unicode scalar boundary.
    static func boundedPrefix(_ text: String) -> String {
        let bytes = text.utf8
        guard bytes.count > maxPrefixBytes else {
            return text
        }
        var start = bytes.index(bytes.endIndex, offsetBy: -maxPrefixBytes)
        while start < bytes.endIndex, (bytes[start] & 0xC0) == 0x80 {
            start = bytes.index(after: start)
        }
        return String(text[start...])
    }

    static func clampedMaxTokens(_ requested: Int) -> Int {
        min(max(requested, 1), maxOutputTokens)
    }

    /// Keeps the text before the first CR or LF, the stop-on-newline behavior.
    static func singleLine(_ text: String) -> String {
        guard let end = text.unicodeScalars.firstIndex(where: { $0 == "\n" || $0 == "\r" }) else {
            return text
        }
        return String(text.unicodeScalars[..<end])
    }
}
