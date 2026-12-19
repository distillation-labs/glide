import Foundation

/// What the user currently sees for the focused field.
public enum SuggestionState: Equatable, Sendable {
    case idle
    case pending
    case visible(String)
}

/// Owns the suggestion state machine: `idle -> pending -> visible -> idle`.
///
/// Tier 0 answers synchronously on every field change. Tier 1 (cloud) runs after `debounce`
/// and may replace a visible tier-0 suggestion while the field context is unchanged.
/// Results carry the generation they were requested in, and stale results are dropped.
///
/// Thread safety: `handle(_:)` runs on the event tap thread, and `onFieldChanged` may run on any
/// thread. All state is guarded by one lock. `onAccept` and renderer calls happen outside that
/// lock, and renderer calls are dispatched to `presentationQueue`.
public final class SuggestionController: KeyHandler, @unchecked Sendable {
    public static let defaultDebounce: TimeInterval = 0.15

    private let lock = NSLock()
    private let tier0: Tier0Predictor
    private let cloud: CompletionProvider?
    private let renderer: GhostRenderer?
    private let debounce: TimeInterval
    private let presentationQueue: DispatchQueue
    private let onAccept: @Sendable (String) -> Void

    private var policy: SecurityPolicy
    private var snapshot: FieldSnapshot?
    private var generation: UInt64 = 0
    private var state: SuggestionState = .idle
    private var cloudTask: Task<Void, Never>?

    /// - Parameters:
    ///   - tier0: Local predictor. Always consulted when the field is allowed.
    ///   - cloud: Tier-1 provider. Used only when `policy.allowsCloud(for:)` holds.
    ///   - policy: Initial gates. Update later with `updatePolicy(_:)`.
    ///   - renderer: Receives show and hide calls, dispatched to `presentationQueue`.
    ///   - debounce: Delay before a tier-1 request is sent.
    ///   - presentationQueue: Queue on which renderer calls run. Defaults to the main queue.
    ///   - onAccept: Receives the suffix to insert when Tab is consumed. Called on the tap thread.
    public init(
        tier0: Tier0Predictor = .bundled,
        cloud: CompletionProvider? = nil,
        policy: SecurityPolicy = SecurityPolicy(),
        renderer: GhostRenderer? = nil,
        debounce: TimeInterval = SuggestionController.defaultDebounce,
        presentationQueue: DispatchQueue = .main,
        onAccept: @escaping @Sendable (String) -> Void = { _ in }
    ) {
        self.tier0 = tier0
        self.cloud = cloud
        self.policy = policy
        self.renderer = renderer
        self.debounce = debounce
        self.presentationQueue = presentationQueue
        self.onAccept = onAccept
    }

    /// The current state. Intended for the shell and tests.
    public var currentState: SuggestionState {
        locked { state }
    }

    /// Replaces the gates. Recomputes the suggestion for the last field snapshot.
    public func updatePolicy(_ newPolicy: SecurityPolicy) {
        locked {
            policy = newPolicy
            refresh()
        }
    }

    /// Reports the focused field after a change. Pass nil when no text field is focused.
    /// An identical snapshot is ignored while a suggestion is pending or visible.
    public func onFieldChanged(_ newSnapshot: FieldSnapshot?) {
        locked {
            if let newSnapshot, newSnapshot == snapshot, state != .idle {
                return
            }
            snapshot = newSnapshot
            refresh()
        }
    }

    /// Clears the suggestion and forgets the field. Used by the kill switch and on app switch.
    public func cancel() {
        locked {
            snapshot = nil
            refresh()
        }
    }

    /// Tab consumes and accepts only while a suggestion is visible. Any other key dismisses it.
    public func handle(_ key: KeyClass) -> TapDecision {
        switch key {
        case .tab:
            let accepted: String? = locked {
                guard case .visible(let suffix) = state else { return nil }
                invalidate()
                setState(.idle)
                return suffix
            }
            guard let accepted else { return .passThrough }
            onAccept(accepted)
            return .consume
        case .other, .wordBoundary:
            locked {
                guard state != .idle else { return }
                invalidate()
                setState(.idle)
            }
            return .passThrough
        }
    }

    private func locked<T>(_ body: () -> T) -> T {
        lock.lock()
        defer { lock.unlock() }
        return body()
    }

    /// Recomputes the state for the current snapshot and policy. Caller holds the lock.
    private func refresh() {
        invalidate()
        guard let snapshot, policy.allowsSuggestions(for: snapshot) else {
            setState(.idle)
            return
        }

        let prefix = ContextBounder.boundedPrefix(snapshot.prefix)
        if let suffix = tier0Suffix(for: prefix) {
            setState(.visible(suffix))
        } else {
            setState(.pending)
        }

        if policy.allowsCloud(for: snapshot), let cloud {
            let requestGeneration = generation
            cloudTask = scheduleCloud(cloud, prefix: prefix, generation: requestGeneration)
        }
    }

    /// Invalidates in-flight tier-1 work by advancing the generation. Caller holds the lock.
    private func invalidate() {
        generation &+= 1
        cloudTask?.cancel()
        cloudTask = nil
    }

    /// Sets the state and presents it. Caller holds the lock.
    private func setState(_ newState: SuggestionState) {
        let previous = state
        state = newState
        switch newState {
        case .visible(let text):
            let rect = snapshot?.caretRect
            present { $0?.show(text, at: rect) }
        case .idle, .pending:
            if previous != newState {
                present { $0?.hide() }
            }
        }
    }

    private func present(_ action: @escaping (GhostRenderer?) -> Void) {
        guard let renderer else { return }
        presentationQueue.async {
            action(renderer)
        }
    }

    private func tier0Suffix(for prefix: String) -> String? {
        guard let suffix = tier0.suffix(for: prefix) else { return nil }
        return CompletionClamp.clamp(suffix, prefix: prefix)
    }

    private func scheduleCloud(_ provider: CompletionProvider, prefix: String, generation: UInt64) -> Task<Void, Never> {
        let delay = debounce
        return Task { [weak self] in
            if delay > 0 {
                try? await Task.sleep(nanoseconds: UInt64(delay * 1_000_000_000))
            }
            guard !Task.isCancelled else { return }
            guard let raw = try? await provider.complete(prefix: prefix, maxOutputTokens: CompletionClamp.maxTokens),
                  !Task.isCancelled else {
                return
            }
            self?.deliverCloud(raw, prefix: prefix, generation: generation)
        }
    }

    private func deliverCloud(_ raw: String, prefix: String, generation requestGeneration: UInt64) {
        locked {
            guard requestGeneration == generation,
                  let snapshot,
                  policy.allowsCloud(for: snapshot),
                  let suffix = CompletionClamp.clamp(raw, prefix: prefix) else {
                return
            }
            setState(.visible(suffix))
        }
    }
}
