//! Tap-thread side of the engine. Turns classified keys into decisions and posts follow-up work to the main actor.

import Foundation
import GlideCore

/// Work the tap thread hands to the main actor.
enum EngineEvent: Sendable {
    /// A key was passed through, so the focused field may have changed.
    case keyPassed
    /// Space, Return, or punctuation was passed through. Autocorrect may apply to the word before it.
    case wordBoundary
    /// Tab was consumed for a visible suggestion. Insert this suffix at the caret.
    case accept(String)
}

/// Delivers events from any thread to the main actor. The handler is installed once, on the main actor.
final class EngineEventSink: @unchecked Sendable {
    private var handler: (@MainActor (EngineEvent) -> Void)?

    @MainActor
    func install(_ handler: @escaping @MainActor (EngineEvent) -> Void) {
        self.handler = handler
    }

    func post(_ event: EngineEvent) {
        Task { @MainActor in
            self.handler?(event)
        }
    }
}

/// Receives classified keys on the event tap thread.
///
/// Tab is consumed only when the controller accepts a visible suggestion. A word boundary is always passed through.
/// Every other key is passed through and dismisses the suggestion. Nothing here reads the field: field reads happen
/// on the main actor, after the key has gone through.
final class EngineKeyRouter: KeyHandler, @unchecked Sendable {
    private let controller: SuggestionController
    private let gate: EngineGate
    private let events: EngineEventSink

    init(controller: SuggestionController, gate: EngineGate, events: EngineEventSink) {
        self.controller = controller
        self.gate = gate
        self.events = events
    }

    func handle(_ key: KeyClass) -> TapDecision {
        guard gate.isActive else {
            _ = controller.handle(.other)
            return .passThrough
        }
        switch key {
        case .tab:
            let decision = controller.handle(.tab)
            if decision == .passThrough {
                events.post(.keyPassed)
            }
            return decision
        case .wordBoundary:
            _ = controller.handle(.wordBoundary)
            events.post(.wordBoundary)
            return .passThrough
        case .other:
            _ = controller.handle(.other)
            events.post(.keyPassed)
            return .passThrough
        }
    }
}
