import Foundation

/// Bounds model output before it is shown as a suggestion.
///
/// Output is a suffix to insert at the caret: at most 16 tokens and 80 characters, a single
/// line, with any echo of the prefix removed. Empty or whitespace-only output means no suggestion.
public enum CompletionClamp {
    public static let maxTokens = 16
    public static let maxCharacters = 80

    /// Returns the clamped suffix, or nil when nothing usable remains.
    public static func clamp(_ raw: String, prefix: String, maxOutputTokens: Int = maxTokens) -> String? {
        let tokenLimit = min(max(maxOutputTokens, 0), maxTokens)
        guard tokenLimit > 0 else { return nil }

        let firstLine = raw.prefix(while: { !$0.isNewline })
        var cleaned = ""
        for scalar in firstLine.unicodeScalars {
            if scalar == "\t" {
                cleaned.append(" ")
            } else if !CharacterSet.controlCharacters.contains(scalar) {
                cleaned.unicodeScalars.append(scalar)
            }
        }

        guard var output = removeEcho(of: prefix, from: cleaned) else { return nil }
        if let last = prefix.last, last.isWhitespace, let first = output.first, first.isWhitespace {
            output.removeFirst()
        }

        output = truncateTokens(output, limit: tokenLimit)
        if output.count > maxCharacters {
            output = String(output.prefix(maxCharacters))
        }
        output = trimTrailingWhitespace(output)

        guard output.contains(where: { !$0.isWhitespace }) else { return nil }
        return output
    }

    /// Removes an echo of the full prefix so only new text remains. Output that repeats only the partial
    /// trailing word is rejected, since the boundary between echo and completion is ambiguous.
    private static func removeEcho(of prefix: String, from output: String) -> String? {
        if !prefix.isEmpty, output.hasPrefix(prefix) {
            return String(output.dropFirst(prefix.count))
        }
        let partial = WordScanner.trailingWord(in: prefix)
        if !partial.isEmpty, output.prefix(partial.count).lowercased() == partial.lowercased() {
            return nil
        }
        return output
    }

    private static func truncateTokens(_ text: String, limit: Int) -> String {
        var tokens = 0
        var inToken = false
        var cut = text.endIndex
        for index in text.indices {
            if text[index].isWhitespace {
                inToken = false
            } else if !inToken {
                tokens += 1
                inToken = true
                if tokens > limit {
                    cut = index
                    break
                }
            }
        }
        return String(text[..<cut])
    }

    private static func trimTrailingWhitespace(_ text: String) -> String {
        var trimmed = text
        while let last = trimmed.last, last.isWhitespace {
            trimmed.removeLast()
        }
        return trimmed
    }
}
