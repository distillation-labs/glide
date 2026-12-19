import Foundation

/// Settings pushed to the completion engine whenever they change.
struct EngineConfiguration: Equatable {
    var enabled: Bool
    var autocorrect: Bool
    var allowedBundleIDs: [String]
    var cloudEnabled: Bool
    var primaryProvider: CloudProviderChoice
}

/// Seam between the app shell and the feature modules. `GlideEngineAdapter` is the implementation.
@MainActor
protocol GlideEngine: AnyObject {
    /// True only when the engine is backed by the real feature modules.
    var isConnected: Bool { get }

    /// Cloud requests in flight. The status item shows this while a request is running.
    var cloudActivity: CloudActivityMonitor { get }

    func apply(_ configuration: EngineConfiguration)
}
