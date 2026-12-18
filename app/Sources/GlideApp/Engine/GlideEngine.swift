import Foundation

/// Settings pushed to the completion engine whenever they change.
struct EngineConfiguration: Equatable {
    var enabled: Bool
    var autocorrect: Bool
    var allowedBundleIDs: [String]
    var cloudEnabled: Bool
    var primaryProvider: CloudProviderChoice
}

/// Seam between the app shell and the feature modules.
///
/// The wiring step replaces `UnwiredEngine` with an adapter over `FocusedTextReader`,
/// `SuggestionController`, `KeyTap`, `GhostRenderer`, and `TextInserter`.
@MainActor
protocol GlideEngine: AnyObject {
    /// True only when the engine is backed by the real feature modules.
    var isConnected: Bool { get }

    func apply(_ configuration: EngineConfiguration)
}

/// Placeholder engine used until the feature modules are wired in. It reads nothing and changes nothing.
@MainActor
final class UnwiredEngine: GlideEngine {
    // TODO(wiring): replace with the real engine adapter once core, cloud, and platform have landed.
    var isConnected: Bool { false }

    func apply(_ configuration: EngineConfiguration) {}
}
