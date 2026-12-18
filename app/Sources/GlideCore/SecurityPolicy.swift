import Foundation

/// Gates every read, suggestion, and cloud call (spec section 2).
///
/// The default policy is fully off: nothing is read until `isEnabled` is set, and no app is
/// allowed until it is added to `allowedBundleIDs`. The platform reader must call `mayRead`
/// before touching `AXValue`.
public struct SecurityPolicy: Equatable, Sendable {
    /// AX roles that identify secure text entry. Checked before any value is read.
    public static let secureRoles: Set<String> = ["AXSecureTextField"]
    /// AX subrole that identifies secure text entry.
    public static let secureSubrole = "AXSecureTextField"

    /// Kill switch. When false, nothing is read, suggested, or sent.
    public var isEnabled: Bool
    /// Apps Glide may read and suggest in. Exact bundle identifier match.
    public var allowedBundleIDs: Set<String>
    /// Cloud tier opt-in. Also requires the app to be allowlisted.
    public var cloudEnabled: Bool
    /// Autocorrect opt-in. Also requires the app to be allowlisted.
    public var autocorrectEnabled: Bool
    /// True while `IsSecureEventInputEnabled()` reports secure keyboard entry system-wide.
    public var secureInputActive: Bool

    public init(
        isEnabled: Bool = false,
        allowedBundleIDs: Set<String> = [],
        cloudEnabled: Bool = false,
        autocorrectEnabled: Bool = true,
        secureInputActive: Bool = false
    ) {
        self.isEnabled = isEnabled
        self.allowedBundleIDs = allowedBundleIDs
        self.cloudEnabled = cloudEnabled
        self.autocorrectEnabled = autocorrectEnabled
        self.secureInputActive = secureInputActive
    }

    /// True when the AX role or subrole marks a secure text field.
    public static func isSecureField(role: String?, subrole: String?) -> Bool {
        if subrole == secureSubrole { return true }
        guard let role else { return false }
        return secureRoles.contains(role)
    }

    /// Reader gate: call before reading `AXValue`. False means the value must not be read.
    public func mayRead(bundleID: String, role: String?, subrole: String?) -> Bool {
        isEnabled
            && !secureInputActive
            && allowedBundleIDs.contains(bundleID)
            && !Self.isSecureField(role: role, subrole: subrole)
    }

    /// Suggestion gate for a snapshot. Secure snapshots never produce suggestions.
    public func allowsSuggestions(for snapshot: FieldSnapshot) -> Bool {
        isEnabled
            && !secureInputActive
            && !snapshot.isSecure
            && allowedBundleIDs.contains(snapshot.bundleID)
    }

    /// Cloud gate for a snapshot. Only then may the bounded prefix leave the device.
    public func allowsCloud(for snapshot: FieldSnapshot) -> Bool {
        cloudEnabled && allowsSuggestions(for: snapshot)
    }

    /// Autocorrect gate for a snapshot.
    public func allowsAutocorrect(for snapshot: FieldSnapshot) -> Bool {
        autocorrectEnabled && allowsSuggestions(for: snapshot)
    }
}
