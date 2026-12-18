//! Process-level Accessibility and secure-input status. Read-only: never prompts.

import ApplicationServices
import Carbon.HIToolbox

public enum AccessibilityPermission {
    /// True when this process is trusted for Accessibility (AXIsProcessTrusted). Does not prompt.
    public static var isTrusted: Bool {
        AXIsProcessTrusted()
    }

    /// True when any process has enabled secure event input (for example, a password prompt).
    /// Glide suspends reading and suggestions while this is true.
    public static var isSecureInputEnabled: Bool {
        IsSecureEventInputEnabled()
    }
}
