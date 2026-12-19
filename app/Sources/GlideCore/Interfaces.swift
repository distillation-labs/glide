import Foundation
import CoreGraphics

/// Text state of the focused field, as read by the platform layer.
///
/// `prefix` is the last 256 UTF-8 bytes before the caret, cut on a character boundary.
/// When `isSecure` is true the reader must not have read the field value, and `prefix` is empty.
public struct FieldSnapshot: Equatable, Sendable {
    public let bundleID: String
    public let prefix: String          // last <=256 UTF-8 bytes before caret, char-boundary safe
    public let caretRect: CGRect?      // screen coords; nil if unknown
    public let isSecure: Bool         // if true, reader must NOT have read the value

    public init(bundleID: String, prefix: String, caretRect: CGRect?, isSecure: Bool) {
        self.bundleID = bundleID
        self.prefix = prefix
        self.caretRect = caretRect
        self.isSecure = isSecure
    }
}

/// Reads the focused text field. Implemented by GlideAX.
public protocol FocusedTextReader: Sendable {
    func snapshot() -> FieldSnapshot?
}

/// Replaces the trailing `count` characters before the caret with `text`. Implemented by GlideAX.
public protocol TextInserter: Sendable {
    @discardableResult func insert(_ text: String, replacingLast count: Int) -> Bool
}

/// Draws the ghost suggestion at the caret. Implemented by GlideOverlay.
/// Calls may arrive on any thread; implementations must marshal to the main thread.
public protocol GhostRenderer: AnyObject {
    func show(_ text: String, at rect: CGRect?)
    func hide()
}

public enum TapDecision: Sendable { case consume, passThrough }

/// Classified key-down. `wordBoundary` is Space, Return, or ASCII punctuation. It is never consumed.
public enum KeyClass: Sendable { case tab, wordBoundary, other }

/// Receives classified key-downs. Called on the event tap thread and must return quickly.
public protocol KeyHandler: AnyObject {
    func handle(_ key: KeyClass) -> TapDecision
}

/// A source of completion suffixes. Implemented by GlideCloud (and tier 0 adapters).
public protocol CompletionProvider: Sendable {
    var id: String { get }
    func complete(prefix: String, maxOutputTokens: Int) async throws -> String   // returns suffix only
}
