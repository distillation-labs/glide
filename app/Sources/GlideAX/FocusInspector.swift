//! Diagnostic view of the focused element for GlideProbe. Not used by the app's suggestion path.

import AppKit
import ApplicationServices

/// Snapshot of the focused element with role metadata. `prefix` is nil for secure fields and unreadable values.
public struct FocusInspection: Sendable {
    public let bundleID: String?
    public let role: String?
    public let subrole: String?
    public let isSecure: Bool
    public let caretRect: CGRect?
    public let prefix: String?
}

public enum FocusInspector {
    /// Returns nil when there is no focused element or Accessibility is unavailable.
    /// Unlike `FocusedElementReader`, this ignores the allowlist, so it must only run as an explicit user command.
    public static func inspect() -> FocusInspection? {
        guard let element = AccessibilitySupport.focusedElement() else {
            return nil
        }
        var pid: pid_t = 0
        let bundleID = AXUIElementGetPid(element, &pid) == .success
            ? NSRunningApplication(processIdentifier: pid)?.bundleIdentifier
            : nil
        let role = AccessibilitySupport.string(element, kAXRoleAttribute)
        let subrole = AccessibilitySupport.string(element, kAXSubroleAttribute)
        if AccessibilitySupport.isSecure(element) {
            return FocusInspection(bundleID: bundleID, role: role, subrole: subrole, isSecure: true, caretRect: nil, prefix: nil)
        }
        let range = AccessibilitySupport.selectedRange(element)
        let value = AccessibilitySupport.string(element, kAXValueAttribute)
        var prefix: String?
        if let range, let value {
            prefix = ContextWindow.prefix(in: value, caretUTF16: range.location)
        }
        return FocusInspection(
            bundleID: bundleID,
            role: role,
            subrole: subrole,
            isSecure: false,
            caretRect: range.flatMap { AccessibilitySupport.caretRect(element, location: $0.location) },
            prefix: prefix
        )
    }
}
