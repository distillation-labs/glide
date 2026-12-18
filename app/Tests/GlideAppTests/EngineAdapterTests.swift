import GlideCore
import XCTest
@testable import GlideApp

/// The adapter with fake platform modules. Covers the gating decisions, accepting only while a suggestion is
/// visible, dropping stale results, and autocorrect (SPEC sections 2, 7, and 8).
@MainActor
final class EngineAdapterTests: XCTestCase {
    private func enabledHarness(
        prefix: String,
        cloud: Bool = false,
        openAI: StubCloud = StubCloud(id: "openai"),
        anthropic: StubCloud = StubCloud(id: "anthropic")
    ) -> EngineHarness {
        let harness = EngineHarness(prefix: prefix, openAI: openAI, anthropic: anthropic)
        harness.adapter.apply(EngineHarness.configuration(cloud: cloud))
        return harness
    }

    // MARK: - Accept

    func testTabAcceptsTheVisibleSuggestionOnce() async {
        let harness = enabledHarness(prefix: "hel")
        await harness.pump()
        XCTAssertEqual(harness.adapter.controller.currentState, .visible("lo"))

        XCTAssertEqual(harness.adapter.router.handle(.tab), .consume)
        await harness.pump()

        XCTAssertEqual(harness.document.insertions.map(\.text), ["lo"])
        XCTAssertEqual(harness.document.insertions.map(\.replacing), [0])
        XCTAssertEqual(harness.document.currentPrefix, "hello")
    }

    func testTabPassesThroughWhenNothingIsVisible() async {
        let harness = enabledHarness(prefix: "zzz")
        await harness.pump()
        XCTAssertEqual(harness.adapter.router.handle(.tab), .passThrough)
        await harness.pump()
        XCTAssertTrue(harness.document.insertions.isEmpty)
    }

    func testTabPassesThroughAfterAnotherKeyDismissedTheSuggestion() async {
        let harness = enabledHarness(prefix: "hel")
        await harness.pump()
        XCTAssertEqual(harness.adapter.router.handle(.other), .passThrough)
        XCTAssertEqual(harness.adapter.router.handle(.tab), .passThrough)
        await harness.pump()
        XCTAssertTrue(harness.document.insertions.isEmpty)
    }

    func testStaleSuggestionIsNotInsertedWhenTheFieldChangedUnderneath() async {
        let harness = enabledHarness(prefix: "hel")
        await harness.pump()
        XCTAssertEqual(harness.adapter.controller.currentState, .visible("lo"))

        harness.document.setPrefix("hello wor")
        _ = harness.adapter.router.handle(.tab)
        await harness.pump()

        XCTAssertTrue(harness.document.insertions.isEmpty)
        XCTAssertEqual(harness.document.currentPrefix, "hello wor")
    }

    // MARK: - Stale cloud results

    func testCloudResultForAnEarlierFieldIsDropped() async {
        let openAI = StubCloud(id: "openai") { prefix in
            if prefix == "hel" {
                try await Task.sleep(nanoseconds: 300_000_000)
                return "STALE"
            }
            return ""
        }
        let harness = enabledHarness(prefix: "hel", cloud: true, openAI: openAI)
        let sent = await harness.waitUntil { openAI.prefixes == ["hel"] }
        XCTAssertTrue(sent)

        harness.document.setPrefix("hello wor")
        _ = harness.adapter.router.handle(.other)
        await harness.pump()
        try? await Task.sleep(nanoseconds: 450_000_000)
        await harness.pump()

        XCTAssertNotEqual(harness.adapter.controller.currentState, .visible("STALE"))
    }

    // MARK: - Cloud gates

    func testCloudIsNotCalledWhileCloudIsOff() async {
        let openAI = StubCloud(id: "openai") { _ in "lo there" }
        let harness = enabledHarness(prefix: "hel", cloud: false, openAI: openAI)
        try? await Task.sleep(nanoseconds: 80_000_000)
        await harness.pump()
        XCTAssertTrue(openAI.prefixes.isEmpty)
    }

    func testCloudIsNotCalledForANonAllowlistedApp() async {
        let openAI = StubCloud(id: "openai") { _ in "lo there" }
        let harness = EngineHarness(prefix: "hel", openAI: openAI)
        harness.frontmost.value = EngineHarness.otherBundleID
        harness.adapter.apply(EngineHarness.configuration(cloud: true))
        try? await Task.sleep(nanoseconds: 80_000_000)
        await harness.pump()
        XCTAssertTrue(openAI.prefixes.isEmpty)
    }

    func testCloudIsNotCalledForASecureField() async {
        let openAI = StubCloud(id: "openai") { _ in "lo there" }
        let harness = EngineHarness(prefix: "hel", openAI: openAI)
        harness.document.setSecure(true)
        harness.adapter.apply(EngineHarness.configuration(cloud: true))
        try? await Task.sleep(nanoseconds: 80_000_000)
        await harness.pump()
        XCTAssertTrue(openAI.prefixes.isEmpty)
        XCTAssertEqual(harness.adapter.controller.currentState, .idle)
    }

    func testCloudIsNotCalledWhileSecureInputIsOn() async {
        let openAI = StubCloud(id: "openai") { _ in "lo there" }
        let harness = EngineHarness(prefix: "hel", openAI: openAI)
        harness.secure.value = true
        harness.adapter.apply(EngineHarness.configuration(cloud: true))
        try? await Task.sleep(nanoseconds: 80_000_000)
        await harness.pump()
        XCTAssertTrue(openAI.prefixes.isEmpty)
    }

    func testCloudIsCalledWhenEveryGatePasses() async {
        let openAI = StubCloud(id: "openai") { _ in "lo there" }
        let harness = EngineHarness(prefix: "hel", openAI: openAI)
        harness.adapter.apply(EngineHarness.configuration(cloud: true))
        let sent = await harness.waitUntil { openAI.prefixes == ["hel"] }
        XCTAssertTrue(sent)
        let replaced = await harness.waitUntil { harness.adapter.controller.currentState == .visible("lo there") }
        XCTAssertTrue(replaced)
    }

    // MARK: - Reads and kill switch

    func testNothingIsReadWhileGlideIsDisabled() {
        let harness = EngineHarness(prefix: "hel")
        harness.adapter.apply(EngineHarness.configuration(enabled: false))
        XCTAssertEqual(harness.document.readCount, 0)
        XCTAssertEqual(harness.adapter.controller.currentState, .idle)
    }

    func testNothingIsReadFromANonAllowlistedApp() {
        let harness = EngineHarness(prefix: "hel")
        harness.frontmost.value = EngineHarness.otherBundleID
        harness.adapter.apply(EngineHarness.configuration())
        XCTAssertEqual(harness.document.readCount, 0)
        XCTAssertEqual(harness.adapter.controller.currentState, .idle)
    }

    func testNothingIsReadWhileSecureInputIsOn() {
        let harness = EngineHarness(prefix: "hel")
        harness.secure.value = true
        harness.adapter.apply(EngineHarness.configuration())
        XCTAssertEqual(harness.document.readCount, 0)
        XCTAssertEqual(harness.adapter.router.handle(.tab), .passThrough)
    }

    func testKillSwitchHidesTheSuggestionAndReleasesTab() async {
        let harness = enabledHarness(prefix: "hel")
        await harness.pump()
        XCTAssertEqual(harness.adapter.controller.currentState, .visible("lo"))

        harness.adapter.apply(EngineHarness.configuration(enabled: false))
        XCTAssertEqual(harness.adapter.controller.currentState, .idle)
        XCTAssertEqual(harness.adapter.router.handle(.tab), .passThrough)
        await harness.pump()
        XCTAssertTrue(harness.document.insertions.isEmpty)
    }

    func testKeyTapIsNotStartedWithoutPermissions() {
        let harness = enabledHarness(prefix: "hel")
        XCTAssertNil(harness.adapter.keyTap)
    }

    // MARK: - Word-boundary autocorrect

    func testBoundaryCorrectsTheWordBeforeIt() async {
        let harness = enabledHarness(prefix: "I think teh")
        harness.document.type(" ")
        XCTAssertEqual(harness.adapter.router.handle(.wordBoundary), .passThrough)
        await harness.pump()

        XCTAssertEqual(harness.document.insertions.map(\.text), ["the "])
        XCTAssertEqual(harness.document.insertions.map(\.replacing), [4])
        XCTAssertEqual(harness.document.currentPrefix, "I think the ")
    }

    func testBoundaryUsesTheSpellcheckerForWordsOutsideTheExactTable() async {
        let harness = enabledHarness(prefix: "helo")
        harness.spelling.set("helo", ["elephant", "hello"])
        harness.document.type(" ")
        _ = harness.adapter.router.handle(.wordBoundary)
        await harness.pump()
        XCTAssertEqual(harness.document.insertions.map(\.text), ["hello "])
        XCTAssertEqual(harness.document.insertions.map(\.replacing), [5])
    }

    func testBoundaryNeverCorrectsProtectedTerms() async {
        let harness = enabledHarness(prefix: "use react")
        harness.spelling.set("react", ["reacts"])
        harness.document.type(" ")
        _ = harness.adapter.router.handle(.wordBoundary)
        await harness.pump()
        XCTAssertTrue(harness.document.insertions.isEmpty)
    }

    func testBoundaryWithoutTheBoundaryCharacterInTheFieldDoesNotCorrect() async {
        let harness = enabledHarness(prefix: "teh")
        XCTAssertEqual(harness.adapter.router.handle(.wordBoundary), .passThrough)
        await harness.pump()
        XCTAssertTrue(harness.document.insertions.isEmpty)
    }

    func testAutocorrectRespectsItsSetting() async {
        let harness = EngineHarness(prefix: "teh ")
        harness.adapter.apply(EngineHarness.configuration(autocorrect: false))
        _ = harness.adapter.router.handle(.wordBoundary)
        await harness.pump()
        XCTAssertTrue(harness.document.insertions.isEmpty)
    }

    func testAutocorrectNeverReadsAnotherApp() async {
        let harness = EngineHarness(prefix: "teh ")
        harness.frontmost.value = EngineHarness.otherBundleID
        harness.adapter.apply(EngineHarness.configuration())
        _ = harness.adapter.router.handle(.wordBoundary)
        await harness.pump()
        XCTAssertEqual(harness.document.readCount, 0)
        XCTAssertTrue(harness.document.insertions.isEmpty)
    }
}
