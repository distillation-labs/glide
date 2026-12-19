//! Thread-safe gate for the engine. It is read on the tap thread, on the main thread, and from cloud tasks.

import Foundation
import GlideCore

/// Holds the settings-derived policy and answers every "may Glide do this now?" question (SPEC section 2).
///
/// Secure input is read live on each check, so a password prompt suspends Glide without waiting for a refresh.
final class EngineGate: @unchecked Sendable {
    private let lock = NSLock()
    private let secureInput: @Sendable () -> Bool
    private var base = SecurityPolicy()
    private var currentField: FieldSnapshot?

    init(secureInput: @escaping @Sendable () -> Bool) {
        self.secureInput = secureInput
    }

    /// Copies the settings the policy needs. Secure input is not stored: it is read on every check.
    func apply(_ configuration: EngineConfiguration) {
        let policy = SecurityPolicy(
            isEnabled: configuration.enabled,
            allowedBundleIDs: Set(configuration.allowedBundleIDs),
            cloudEnabled: configuration.cloudEnabled,
            autocorrectEnabled: configuration.autocorrect
        )
        lock.lock()
        base = policy
        lock.unlock()
    }

    /// The full policy, with secure input read now.
    func policy() -> SecurityPolicy {
        var policy = locked { base }
        policy.secureInputActive = secureInput()
        return policy
    }

    /// True when Glide may act at all: the kill switch is on and secure input is off.
    var isActive: Bool {
        let policy = policy()
        return policy.isEnabled && !policy.secureInputActive
    }

    /// True when the frontmost app may be read: active, and on the allowlist. Checked before any AX call.
    func mayReadApp(_ bundleID: String) -> Bool {
        let policy = policy()
        return policy.isEnabled && !policy.secureInputActive && policy.allowedBundleIDs.contains(bundleID)
    }

    /// The reader's gate: `SecurityPolicy.mayRead` under the current settings and secure input.
    func mayRead(bundleID: String, role: String?, subrole: String?) -> Bool {
        policy().mayRead(bundleID: bundleID, role: role, subrole: subrole)
    }

    func allowsSuggestions(_ snapshot: FieldSnapshot) -> Bool {
        policy().allowsSuggestions(for: snapshot)
    }

    func allowsAutocorrect(_ snapshot: FieldSnapshot) -> Bool {
        policy().allowsAutocorrect(for: snapshot)
    }

    /// Records the field the engine last read. Cloud requests are checked against it at send time.
    func setCurrentField(_ snapshot: FieldSnapshot?) {
        locked { currentField = snapshot }
    }

    /// Cloud gate, checked at request time: cloud is on, the current field is allowlisted, and it is not secure.
    /// Without a current field there is nothing to send, so the answer is no.
    func mayUseCloud() -> Bool {
        let field = locked { currentField }
        guard let field else {
            return false
        }
        return policy().allowsCloud(for: field)
    }

    private func locked<T>(_ body: () -> T) -> T {
        lock.lock()
        defer { lock.unlock() }
        return body()
    }
}
