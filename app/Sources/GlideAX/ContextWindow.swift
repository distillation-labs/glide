//! Bounds the text before the caret to the privacy window before it leaves the reader.

import Foundation

enum ContextWindow {
    static let maxBytes = 256

    /// Returns the last `maxBytes` UTF-8 bytes of `text` before the UTF-16 offset `caretUTF16`,
    /// cut on a character boundary. Only a bounded UTF-16 window is decoded, never the whole field.
    static func prefix(in text: String, caretUTF16: Int) -> String {
        let units = text.utf16
        let end = min(max(caretUTF16, 0), units.count)
        // A UTF-16 unit carries at least one UTF-8 byte, so twice the byte budget always covers it.
        let start = max(0, end - 2 * maxBytes)
        let startIndex = units.index(units.startIndex, offsetBy: start)
        let endIndex = units.index(units.startIndex, offsetBy: end)
        var window = Substring(String(decoding: Array(units[startIndex..<endIndex]), as: UTF16.self))
        while window.utf8.count > maxBytes {
            window = window.dropFirst()
        }
        return String(window)
    }
}
