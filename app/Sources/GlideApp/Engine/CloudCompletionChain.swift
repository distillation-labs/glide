//! Tier-1 completion chain for the engine: OpenAI and Anthropic in the user's order, behind the cloud gate.

import Combine
import Foundation
import GlideCloud
import GlideCore

/// Whether any cloud request is in flight. Written only on the main queue. The status item observes it.
final class CloudActivityMonitor: ObservableObject {
    @Published private(set) var isInFlight = false

    func setInFlight(_ value: Bool) {
        if isInFlight != value {
            isInFlight = value
        }
    }
}

/// Counts in-flight cloud requests from any thread and publishes the result to the monitor on the main queue.
///
/// The change is enqueued while the lock is held, so the main queue sees changes in the order they happened.
final class CloudRequestTracker: @unchecked Sendable {
    private let lock = NSLock()
    private var count = 0
    private let monitor: CloudActivityMonitor

    init(monitor: CloudActivityMonitor) {
        self.monitor = monitor
    }

    func begin() {
        update { count += 1 }
    }

    func end() {
        update { count = max(0, count - 1) }
    }

    private func update(_ change: () -> Void) {
        lock.lock()
        defer { lock.unlock() }
        change()
        let active = count > 0
        let monitor = monitor
        DispatchQueue.main.async {
            monitor.setInFlight(active)
        }
    }
}

/// The cloud providers the engine can use. Tests inject stubs; the app uses the Keychain-backed defaults.
struct CloudProviders {
    let openAI: CompletionProvider
    let anthropic: CompletionProvider

    static func keychain() -> CloudProviders {
        CloudProviders(
            openAI: OpenAIProvider(keyStore: KeychainAPIKeyStore()),
            anthropic: AnthropicProvider(keyStore: KeychainAPIKeyStore())
        )
    }
}

/// The engine's tier-1 provider. Every call is checked against the gate at send time: cloud on, the current field
/// allowlisted, and the field not secure. A call that fails the gate returns empty and sends nothing.
final class CloudCompletionChain: CompletionProvider, @unchecked Sendable {
    let id = "glide.cloud"

    private let lock = NSLock()
    private var primary: CloudProviderChoice = .openAI
    private let providers: CloudProviders
    private let gate: EngineGate
    private let tracker: CloudRequestTracker

    init(providers: CloudProviders, gate: EngineGate, tracker: CloudRequestTracker) {
        self.providers = providers
        self.gate = gate
        self.tracker = tracker
    }

    func setPrimary(_ choice: CloudProviderChoice) {
        lock.lock()
        primary = choice
        lock.unlock()
    }

    func complete(prefix: String, maxOutputTokens: Int) async throws -> String {
        guard gate.mayUseCloud() else {
            return ""
        }
        let order: [any CompletionProvider]
        switch currentPrimary() {
        case .openAI: order = [providers.openAI, providers.anthropic]
        case .anthropic: order = [providers.anthropic, providers.openAI]
        }
        guard let chain = FallbackCompletionProvider(providers: order) else {
            return ""
        }
        tracker.begin()
        defer { tracker.end() }
        return try await chain.complete(prefix: prefix, maxOutputTokens: maxOutputTokens)
    }

    private func currentPrimary() -> CloudProviderChoice {
        lock.lock()
        defer { lock.unlock() }
        return primary
    }
}
