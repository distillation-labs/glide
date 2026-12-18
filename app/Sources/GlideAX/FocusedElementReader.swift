//! Reads the focused text field's prefix and caret rect through the Accessibility API.

import AppKit
import ApplicationServices
import GlideCore

/// Reads only the bounded text before the caret, and only from apps the caller allows.
///
/// Order of checks, all before any field value is read:
/// secure input off, focused app is not Glide, focused app is allowed, field is not secure.
public final class FocusedElementReader: FocusedTextReader {
    private let isAllowed: @Sendable (String) -> Bool

    /// - Parameter isAllowed: receives the focused app's bundle ID. Return true only when Glide is enabled
    ///   and the app is on the user's allowlist. The default denies everything.
    public init(isAllowed: @escaping @Sendable (String) -> Bool = { _ in false }) {
        self.isAllowed = isAllowed
    }

    /// Returns nil when nothing may be read. For secure fields returns `isSecure: true` with an empty prefix
    /// and no caret rect, and the value is never read.
    public func snapshot() -> FieldSnapshot? {
        guard !AccessibilityPermission.isSecureInputEnabled,
              let element = AccessibilitySupport.focusedElement(),
              let bundleID = Self.allowedBundleID(for: element, isAllowed: isAllowed) else {
            return nil
        }
        if AccessibilitySupport.isSecure(element) {
            return FieldSnapshot(bundleID: bundleID, prefix: "", caretRect: nil, isSecure: true)
        }
        guard let range = AccessibilitySupport.selectedRange(element),
              let value = AccessibilitySupport.string(element, kAXValueAttribute) else {
            return nil
        }
        return FieldSnapshot(
            bundleID: bundleID,
            prefix: ContextWindow.prefix(in: value, caretUTF16: range.location),
            caretRect: AccessibilitySupport.caretRect(element, location: range.location),
            isSecure: false
        )
    }

    private static func allowedBundleID(for element: AXUIElement, isAllowed: @Sendable (String) -> Bool) -> String? {
        var pid: pid_t = 0
        guard AXUIElementGetPid(element, &pid) == .success, pid != getpid() else {
            return nil
        }
        guard let bundleID = NSRunningApplication(processIdentifier: pid)?.bundleIdentifier,
              isAllowed(bundleID) else {
            return nil
        }
        return bundleID
    }
}
