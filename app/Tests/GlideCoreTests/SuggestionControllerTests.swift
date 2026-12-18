import CoreGraphics
import Foundation
import XCTest
@testable import GlideCore

final class RecordingRenderer: GhostRenderer, @unchecked Sendable {
    enum Event: Equatable {
        case show(String, CGRect?)
        case hide
    }

    private let lock = NSLock()
    private var recorded: [Event] = []

    var events: [Event] {
        lock.lock()
        defer { lock.unlock() }
        return recorded
    }

    /// The text currently shown according to the last recorded event.
    var visibleText: String? {
        guard case .show(let text, _)? = events.last else { return nil }
        return text
    }

    func show(_ text: String, at rect: CGRect?) {
        lock.lock()
        recorded.append(.show(text, rect))
        lock.unlock()
    }

    func hide() {
        lock.lock()
        recorded.append(.hide)
        lock.unlock()
    }
}

final class StubProvider: CompletionProvider, @unchecked Sendable {
    let id = "stub"
    private let handler: @Sendable (String) async throws -> String
    private let lock = NSLock()
    private var receivedPrefixes: [String] = []

    init(handler: @escaping @Sendable (String) async throws -> String) {
        self.handler = handler
    }

    var prefixes: [String] {
        lock.lock()
        defer { lock.unlock() }
        return receivedPrefixes
    }

    func complete(prefix: String, maxOutputTokens: Int) async throws -> String {
        record(prefix)
        return try await handler(prefix)
    }

    private func record(_ prefix: String) {
        lock.lock()
        receivedPrefixes.append(prefix)
        lock.unlock()
    }
}

final class SuggestionControllerTests: XCTestCase {
    private let bundleID = "com.example.editor"
    private let presentationQueue = DispatchQueue(label: "test.presentation")
    private let table = Tier0Table(
        version: 1,
        source: "test",
        minCount: 5,
        unigrams: ["hello": 10, "help": 8, "world": 9],
        bigrams: ["hello": ["world": 12]]
    )

    private var allowedPolicy: SecurityPolicy {
        SecurityPolicy(isEnabled: true, allowedBundleIDs: [bundleID], cloudEnabled: false)
    }

    private func cloudPolicy() -> SecurityPolicy {
        SecurityPolicy(isEnabled: true, allowedBundleIDs: [bundleID], cloudEnabled: true)
    }

    private func snapshot(_ prefix: String, bundleID: String? = nil, isSecure: Bool = false, rect: CGRect? = nil) -> FieldSnapshot {
        FieldSnapshot(bundleID: bundleID ?? self.bundleID, prefix: prefix, caretRect: rect, isSecure: isSecure)
    }

    private func makeController(
        policy: SecurityPolicy? = nil,
        cloud: CompletionProvider? = nil,
        renderer: RecordingRenderer? = nil,
        debounce: TimeInterval = 0,
        accepted: AcceptedRecorder? = nil
    ) -> SuggestionController {
        SuggestionController(
            tier0: Tier0Predictor(table: table),
            cloud: cloud,
            policy: policy ?? allowedPolicy,
            renderer: renderer,
            debounce: debounce,
            presentationQueue: presentationQueue,
            onAccept: { accepted?.record($0) }
        )
    }

    private func flush() {
        presentationQueue.sync {}
    }

    private func waitUntil(timeout: TimeInterval = 2, _ condition: () -> Bool) async -> Bool {
        let deadline = Date().addingTimeInterval(timeout)
        while !condition() && Date() < deadline {
            try? await Task.sleep(nanoseconds: 5_000_000)
        }
        return condition()
    }

    func testDisabledByDefaultReadsAndShowsNothing() {
        let renderer = RecordingRenderer()
        let controller = makeController(policy: SecurityPolicy(), renderer: renderer)
        controller.onFieldChanged(snapshot("hel"))
        flush()
        XCTAssertEqual(controller.currentState, .idle)
        XCTAssertTrue(renderer.events.isEmpty)
    }

    func testNonAllowlistedAppShowsNothing() {
        let renderer = RecordingRenderer()
        let controller = makeController(renderer: renderer)
        controller.onFieldChanged(snapshot("hel", bundleID: "com.example.other"))
        XCTAssertEqual(controller.currentState, .idle)
        flush()
        XCTAssertTrue(renderer.events.isEmpty)
    }

    func testSecureFieldIsNeverSuggestedOrSentToCloud() async {
        let provider = StubProvider { _ in "lo there" }
        let renderer = RecordingRenderer()
        let controller = makeController(policy: cloudPolicy(), cloud: provider, renderer: renderer)
        controller.onFieldChanged(snapshot("hel", isSecure: true))
        try? await Task.sleep(nanoseconds: 50_000_000)
        flush()
        XCTAssertEqual(controller.currentState, .idle)
        XCTAssertTrue(provider.prefixes.isEmpty)
        XCTAssertTrue(renderer.events.isEmpty)
    }

    func testSecureInputSuspendsEverything() {
        var policy = allowedPolicy
        policy.secureInputActive = true
        let controller = makeController(policy: policy)
        controller.onFieldChanged(snapshot("hel"))
        XCTAssertEqual(controller.currentState, .idle)
    }

    func testTier0ShowsSuffixAndTabAcceptsIt() {
        let renderer = RecordingRenderer()
        let accepted = AcceptedRecorder()
        let controller = makeController(renderer: renderer, accepted: accepted)

        controller.onFieldChanged(snapshot("hel", rect: CGRect(x: 10, y: 20, width: 1, height: 15)))
        XCTAssertEqual(controller.currentState, .visible("lo"))
        flush()
        XCTAssertEqual(renderer.events, [.show("lo", CGRect(x: 10, y: 20, width: 1, height: 15))])

        XCTAssertEqual(controller.handle(.tab), .consume)
        XCTAssertEqual(accepted.values, ["lo"])
        XCTAssertEqual(controller.currentState, .idle)
        flush()
        XCTAssertEqual(renderer.events.last, .hide)
    }

    func testTabPassesThroughWhenNothingIsVisible() {
        let accepted = AcceptedRecorder()
        let controller = makeController(accepted: accepted)
        XCTAssertEqual(controller.handle(.tab), .passThrough)
        controller.onFieldChanged(snapshot("zzz"))
        XCTAssertEqual(controller.handle(.tab), .passThrough)
        XCTAssertTrue(accepted.values.isEmpty)
    }

    func testWordBoundaryDismissesVisibleSuggestionAndIsNeverConsumed() {
        let renderer = RecordingRenderer()
        let accepted = AcceptedRecorder()
        let controller = makeController(renderer: renderer, accepted: accepted)
        controller.onFieldChanged(snapshot("hel"))
        XCTAssertEqual(controller.currentState, .visible("lo"))
        XCTAssertEqual(controller.handle(.wordBoundary), .passThrough)
        XCTAssertEqual(controller.currentState, .idle)
        XCTAssertEqual(controller.handle(.tab), .passThrough)
        XCTAssertTrue(accepted.values.isEmpty)
        flush()
        XCTAssertEqual(renderer.events.last, .hide)
    }

    func testOtherKeyDismissesAndPassesThrough() {
        let renderer = RecordingRenderer()
        let accepted = AcceptedRecorder()
        let controller = makeController(renderer: renderer, accepted: accepted)
        controller.onFieldChanged(snapshot("hel"))
        XCTAssertEqual(controller.handle(.other), .passThrough)
        XCTAssertEqual(controller.currentState, .idle)
        XCTAssertEqual(controller.handle(.tab), .passThrough)
        XCTAssertTrue(accepted.values.isEmpty)
        flush()
        XCTAssertEqual(renderer.events.last, .hide)
    }

    func testKillSwitchHidesAndForgetsTheField() {
        let renderer = RecordingRenderer()
        let controller = makeController(renderer: renderer)
        controller.onFieldChanged(snapshot("hel"))
        var disabled = allowedPolicy
        disabled.isEnabled = false
        controller.updatePolicy(disabled)
        XCTAssertEqual(controller.currentState, .idle)
        flush()
        XCTAssertEqual(renderer.events.last, .hide)
    }

    func testCancelClearsVisibleSuggestion() {
        let controller = makeController()
        controller.onFieldChanged(snapshot("hel"))
        controller.cancel()
        XCTAssertEqual(controller.currentState, .idle)
    }

    func testIdenticalSnapshotDoesNotRecomputeVisibleSuggestion() {
        let renderer = RecordingRenderer()
        let controller = makeController(renderer: renderer)
        controller.onFieldChanged(snapshot("hel"))
        controller.onFieldChanged(snapshot("hel"))
        flush()
        XCTAssertEqual(renderer.events, [.show("lo", nil)])
    }

    func testPendingWithoutTier0ResultStaysHidden() {
        let renderer = RecordingRenderer()
        let controller = makeController(renderer: renderer)
        controller.onFieldChanged(snapshot("zzz"))
        XCTAssertEqual(controller.currentState, .pending)
        XCTAssertEqual(controller.handle(.tab), .passThrough)
        flush()
        XCTAssertTrue(renderer.events.allSatisfy { $0 == .hide })
    }

    func testCloudSuggestionReplacesTier0WhenContextUnchanged() async {
        let provider = StubProvider { _ in "lo there" }
        let renderer = RecordingRenderer()
        let controller = makeController(policy: cloudPolicy(), cloud: provider, renderer: renderer)
        controller.onFieldChanged(snapshot("hel"))
        let replaced = await waitUntil { controller.currentState == .visible("lo there") }
        XCTAssertTrue(replaced)
        XCTAssertEqual(provider.prefixes, ["hel"])
        XCTAssertEqual(controller.handle(.tab), .consume)
    }

    func testCloudSuggestionFillsPendingState() async {
        let provider = StubProvider { _ in " quickly" }
        let controller = makeController(policy: cloudPolicy(), cloud: provider)
        controller.onFieldChanged(snapshot("zzz"))
        XCTAssertEqual(controller.currentState, .pending)
        let shown = await waitUntil { controller.currentState == .visible(" quickly") }
        XCTAssertTrue(shown)
    }

    func testStaleCloudResultIsDropped() async {
        let provider = StubProvider { prefix in
            if prefix == "hel" {
                try await Task.sleep(nanoseconds: 300_000_000)
                return "XYZ"
            }
            return "ld"
        }
        let controller = makeController(policy: cloudPolicy(), cloud: provider)
        controller.onFieldChanged(snapshot("hel"))
        controller.onFieldChanged(snapshot("hello wor"))
        XCTAssertEqual(controller.currentState, .visible("ld"))
        try? await Task.sleep(nanoseconds: 450_000_000)
        XCTAssertEqual(controller.currentState, .visible("ld"))
    }

    func testCloudResultAfterDismissalIsDropped() async {
        let provider = StubProvider { _ in
            try await Task.sleep(nanoseconds: 150_000_000)
            return "lo there"
        }
        let controller = makeController(policy: cloudPolicy(), cloud: provider)
        controller.onFieldChanged(snapshot("zzz"))
        XCTAssertEqual(controller.handle(.other), .passThrough)
        try? await Task.sleep(nanoseconds: 300_000_000)
        XCTAssertEqual(controller.currentState, .idle)
    }

    func testCloudNotCalledWhenCloudOff() async {
        let provider = StubProvider { _ in "lo there" }
        let controller = makeController(policy: allowedPolicy, cloud: provider)
        controller.onFieldChanged(snapshot("hel"))
        try? await Task.sleep(nanoseconds: 50_000_000)
        XCTAssertTrue(provider.prefixes.isEmpty)
    }

    func testCloudNotCalledForNonAllowlistedApp() async {
        let provider = StubProvider { _ in "lo there" }
        let controller = makeController(policy: cloudPolicy(), cloud: provider)
        controller.onFieldChanged(snapshot("hel", bundleID: "com.example.other"))
        try? await Task.sleep(nanoseconds: 50_000_000)
        XCTAssertTrue(provider.prefixes.isEmpty)
    }

    func testCloudReceivesOnlyBoundedPrefix() async {
        let provider = StubProvider { _ in "" }
        let controller = makeController(policy: cloudPolicy(), cloud: provider)
        let longPrefix = String(repeating: "é", count: 300) + "wor"
        controller.onFieldChanged(snapshot(longPrefix))
        let sent = await waitUntil { !provider.prefixes.isEmpty }
        XCTAssertTrue(sent)
        XCTAssertLessThanOrEqual(provider.prefixes[0].utf8.count, ContextBounder.maxPrefixBytes)
        XCTAssertTrue(provider.prefixes[0].hasSuffix("wor"))
    }

    func testDebounceDelaysAndCoalescesCloudRequests() async {
        let provider = StubProvider { _ in "" }
        let controller = makeController(policy: cloudPolicy(), cloud: provider, debounce: 0.2)
        controller.onFieldChanged(snapshot("first"))
        controller.onFieldChanged(snapshot("second"))
        controller.onFieldChanged(snapshot("third"))
        XCTAssertTrue(provider.prefixes.isEmpty)
        let sent = await waitUntil { !provider.prefixes.isEmpty }
        XCTAssertTrue(sent)
        try? await Task.sleep(nanoseconds: 100_000_000)
        XCTAssertEqual(provider.prefixes, ["third"])
    }

    func testEmptyCloudOutputKeepsTier0Suggestion() async {
        let provider = StubProvider { _ in "   " }
        let controller = makeController(policy: cloudPolicy(), cloud: provider)
        controller.onFieldChanged(snapshot("hel"))
        try? await Task.sleep(nanoseconds: 80_000_000)
        XCTAssertEqual(controller.currentState, .visible("lo"))
    }

    func testCloudFailureKeepsTier0Suggestion() async {
        struct Failure: Error {}
        let provider = StubProvider { _ in throw Failure() }
        let controller = makeController(policy: cloudPolicy(), cloud: provider)
        controller.onFieldChanged(snapshot("hel"))
        try? await Task.sleep(nanoseconds: 80_000_000)
        XCTAssertEqual(controller.currentState, .visible("lo"))
    }

    func testPolicyChangeDisablingCloudDropsCloudResult() async {
        let provider = StubProvider { _ in
            try await Task.sleep(nanoseconds: 150_000_000)
            return "lo there"
        }
        let controller = makeController(policy: cloudPolicy(), cloud: provider)
        controller.onFieldChanged(snapshot("hel"))
        controller.updatePolicy(allowedPolicy)
        XCTAssertEqual(controller.currentState, .visible("lo"))
        try? await Task.sleep(nanoseconds: 300_000_000)
        XCTAssertEqual(controller.currentState, .visible("lo"))
    }
}

/// Collects accepted suffixes from the tap-thread callback.
final class AcceptedRecorder: @unchecked Sendable {
    private let lock = NSLock()
    private var recorded: [String] = []

    var values: [String] {
        lock.lock()
        defer { lock.unlock() }
        return recorded
    }

    func record(_ value: String) {
        lock.lock()
        recorded.append(value)
        lock.unlock()
    }
}
