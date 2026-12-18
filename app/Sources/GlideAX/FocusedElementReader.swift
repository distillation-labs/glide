//! Reads the focused text field's prefix and caret rect through the Accessibility API.

import AppKit
import ApplicationServices
import GlideCore

/// Reads only the bounded text before the caret, and only where the caller's gate allows.
///
/// Order of checks: secure input off, focused element and its app found, then the gate is asked with the app's
/// bundle ID and the element's role and subrole. Only when the gate allows is `AXValue` read. Nothing is read from
/// a field the gate refuses, including secure fields when the gate follows `SecurityPolicy.mayRead`.
public final class FocusedElementReader: FocusedTextReader {
    /// Receives the bundle ID, role, and subrole of the focused element. Returns true only when the value may be read.
    public typealias ReadGate = @Sendable (_ bundleID: String, _ role: String?, _ subrole: String?) -> Bool

    private let mayRead: ReadGate

    /// - Parameter mayRead: the caller's gate, typically `SecurityPolicy.mayRead` with the current policy.
    public init(mayRead: @escaping ReadGate) {
        self.mayRead = mayRead
    }

    /// Allowlist-only gate. Secure fields are still refused. The default denies everything.
    public convenience init(isAllowed: @escaping @Sendable (String) -> Bool = { _ in false }) {
        self.init(mayRead: { bundleID, role, subrole in
            isAllowed(bundleID) && !SecurityPolicy.isSecureField(role: role, subrole: subrole)
        })
    }

    /// Returns nil when nothing may be read, including every secure field. A secure field yields no snapshot,
    /// so the caller treats it as "no suggestions" without ever seeing its value.
    public func snapshot() -> FieldSnapshot? {
        guard !AccessibilityPermission.isSecureInputEnabled,
              let element = AccessibilitySupport.focusedElement(),
              let bundleID = Self.bundleID(for: element) else {
            return nil
        }
        let role = AccessibilitySupport.string(element, kAXRoleAttribute)
        let subrole = AccessibilitySupport.string(element, kAXSubroleAttribute)
        guard mayRead(bundleID, role, subrole) else {
            return nil
        }
        guard let range = AccessibilitySupport.selectedRange(element),
              range.length == 0,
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

    /// The owning app's bundle ID, or nil for Glide itself and for apps that cannot be identified.
    private static func bundleID(for element: AXUIElement) -> String? {
        var pid: pid_t = 0
        guard AXUIElementGetPid(element, &pid) == .success, pid != getpid() else {
            return nil
        }
        return NSRunningApplication(processIdentifier: pid)?.bundleIdentifier
    }
}
