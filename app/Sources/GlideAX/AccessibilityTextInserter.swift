//! Replaces text before the caret in the focused field: Accessibility first, Unicode keystrokes as fallback.

import AppKit
import ApplicationServices
import GlideCore

/// The mechanism that actually changed the field.
public enum InsertionPath: Sendable, Equatable {
    case accessibility
    case keystrokes
}

/// Inserts into the focused field. Refuses secure fields and secure input.
///
/// `count` is the number of UTF-16 code units before the caret to replace. For ASCII words, which is all
/// autocorrect produces, this equals the character count. Pass 0 to insert at the caret.
public final class AccessibilityTextInserter: TextInserter {
    private static let keystrokeChunkUnits = 16

    public init() {}

    @discardableResult
    public func insert(_ text: String, replacingLast count: Int) -> Bool {
        insertReportingPath(text, replacingLast: count) != nil
    }

    /// Same as `insert`, but reports which path changed the field, or nil when nothing was changed.
    ///
    /// The keystroke fallback runs only when the Accessibility write fails, or reports success without leaving the
    /// expected text in the field. A verified write is never repeated, so text is not doubled.
    public func insertReportingPath(_ text: String, replacingLast count: Int) -> InsertionPath? {
        guard count >= 0, !(text.isEmpty && count == 0), !AccessibilityPermission.isSecureInputEnabled,
              let element = AccessibilitySupport.focusedElement(),
              !AccessibilitySupport.isSecure(element),
              let range = AccessibilitySupport.selectedRange(element),
              range.location >= count else {
            return nil
        }
        if replaceViaAccessibility(element, text: text, count: count, original: range) {
            return .accessibility
        }
        if replaceViaKeystrokes(text: text, count: count) {
            return .keystrokes
        }
        return nil
    }

    private func replaceViaAccessibility(_ element: AXUIElement, text: String, count: Int, original: CFRange) -> Bool {
        let before = AccessibilitySupport.string(element, kAXValueAttribute)
        if count > 0 {
            let target = CFRange(location: original.location - count, length: count)
            guard AccessibilitySupport.setSelectedRange(element, target) else {
                return false
            }
        }
        if AXUIElementSetAttributeValue(element, kAXSelectedTextAttribute as CFString, text as CFString) == .success,
           Self.appliedWrite(before: before, after: AccessibilitySupport.string(element, kAXValueAttribute), original: original, count: count, text: text) {
            return true
        }
        // Some apps (Chromium and Electron fields) accept the write but leave the text unchanged. The selection
        // then still covers the old word, and the next key would replace it. Restore the caret and fall back.
        AccessibilitySupport.setSelectedRange(element, original)
        return false
    }

    /// The write counts as applied only when the field now holds the expected text: the value before the caret
    /// with the replacement, then the value after the caret. Unknown values keep the write as applied, so apps
    /// without a readable value are not retried.
    private static func appliedWrite(before: String?, after: String?, original: CFRange, count: Int, text: String) -> Bool {
        guard let before, let after else {
            return true
        }
        let units = Array(before.utf16)
        let start = original.location - count
        guard start >= 0, original.location <= units.count else {
            return true
        }
        let expected = Array(units[0..<start]) + Array(text.utf16) + Array(units[original.location...])
        return after.utf16.elementsEqual(expected)
    }



    private func replaceViaKeystrokes(text: String, count: Int) -> Bool {
        guard let source = CGEventSource(stateID: .combinedSessionState) else {
            return false
        }
        for _ in 0..<count {
            guard postKey(virtualKey: 51, source: source) else {
                return false
            }
        }
        return postUnicode(text, source: source)
    }

    private func postKey(virtualKey: CGKeyCode, source: CGEventSource) -> Bool {
        guard let down = CGEvent(keyboardEventSource: source, virtualKey: virtualKey, keyDown: true),
              let up = CGEvent(keyboardEventSource: source, virtualKey: virtualKey, keyDown: false) else {
            return false
        }
        down.post(tap: .cghidEventTap)
        up.post(tap: .cghidEventTap)
        return true
    }

    /// Posts Unicode key events in chunks of whole scalars, so surrogate pairs are never split.
    private func postUnicode(_ text: String, source: CGEventSource) -> Bool {
        var chunk: [UInt16] = []
        for scalar in text.unicodeScalars {
            let units = Array(String(scalar).utf16)
            if chunk.count + units.count > Self.keystrokeChunkUnits {
                guard postUnicodeChunk(chunk, source: source) else {
                    return false
                }
                chunk = []
            }
            chunk += units
        }
        return chunk.isEmpty || postUnicodeChunk(chunk, source: source)
    }

    private func postUnicodeChunk(_ units: [UInt16], source: CGEventSource) -> Bool {
        guard let down = CGEvent(keyboardEventSource: source, virtualKey: 0, keyDown: true),
              let up = CGEvent(keyboardEventSource: source, virtualKey: 0, keyDown: false) else {
            return false
        }
        units.withUnsafeBufferPointer { buffer in
            down.keyboardSetUnicodeString(stringLength: buffer.count, unicodeString: buffer.baseAddress)
            up.keyboardSetUnicodeString(stringLength: buffer.count, unicodeString: buffer.baseAddress)
        }
        down.post(tap: .cghidEventTap)
        up.post(tap: .cghidEventTap)
        return true
    }
}
