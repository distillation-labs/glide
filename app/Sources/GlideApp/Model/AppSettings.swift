import Combine
import Foundation

/// User preferences persisted in UserDefaults.
///
/// Holds switches, provider choice, and bundle identifiers only. It never holds field text, prompts,
/// or API keys (SPEC section 2, rules 6 and 7).
@MainActor
final class AppSettings: ObservableObject {
    private enum Key {
        static let enabled = "glide.enabled"
        static let autocorrect = "glide.autocorrect"
        static let cloudEnabled = "glide.cloud.enabled"
        static let primaryProvider = "glide.cloud.primaryProvider"
        static let allowedApps = "glide.allowedApps"
        static let onboardingCompleted = "glide.onboarding.completed"
    }

    private let defaults: UserDefaults

    /// The kill switch. Off by default; nothing reads fields while it is off (SPEC section 2, rule 1).
    @Published var enabled: Bool {
        didSet { defaults.set(enabled, forKey: Key.enabled) }
    }

    @Published var autocorrect: Bool {
        didSet { defaults.set(autocorrect, forKey: Key.autocorrect) }
    }

    /// Cloud is off by default. Turning it on goes through the disclosure sheet first (rule 4).
    @Published var cloudEnabled: Bool {
        didSet { defaults.set(cloudEnabled, forKey: Key.cloudEnabled) }
    }

    @Published var primaryProvider: CloudProviderChoice {
        didSet { defaults.set(primaryProvider.rawValue, forKey: Key.primaryProvider) }
    }

    /// Per-app allowlist. Empty by default (rule 2).
    @Published private(set) var allowedBundleIDs: [String] {
        didSet { defaults.set(allowedBundleIDs, forKey: Key.allowedApps) }
    }

    @Published var onboardingCompleted: Bool {
        didSet { defaults.set(onboardingCompleted, forKey: Key.onboardingCompleted) }
    }

    init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
        enabled = defaults.bool(forKey: Key.enabled)
        autocorrect = defaults.object(forKey: Key.autocorrect) as? Bool ?? true
        cloudEnabled = defaults.bool(forKey: Key.cloudEnabled)
        primaryProvider = defaults.string(forKey: Key.primaryProvider)
            .flatMap(CloudProviderChoice.init(rawValue:)) ?? .openAI
        allowedBundleIDs = AllowedApps.normalized(defaults.stringArray(forKey: Key.allowedApps) ?? [])
        onboardingCompleted = defaults.bool(forKey: Key.onboardingCompleted)
    }

    /// True only while cloud is actually in use: both the kill switch and cloud must be on.
    var cloudActive: Bool { enabled && cloudEnabled }

    var engineConfiguration: EngineConfiguration {
        EngineConfiguration(
            enabled: enabled,
            autocorrect: autocorrect,
            allowedBundleIDs: allowedBundleIDs,
            cloudEnabled: cloudEnabled,
            primaryProvider: primaryProvider
        )
    }

    func addAllowedApp(_ bundleID: String) {
        allowedBundleIDs = AllowedApps.normalized(allowedBundleIDs + [bundleID])
    }

    func removeAllowedApp(_ bundleID: String) {
        allowedBundleIDs = allowedBundleIDs.filter { $0.caseInsensitiveCompare(bundleID) != .orderedSame }
    }
}
