import GlideCore
import XCTest
@testable import GlideApp

/// The gate decisions behind every read, insert, and cloud call (SPEC section 2). No AppKit is needed.
final class EngineGateTests: XCTestCase {
    private let editor = EngineHarness.editorBundleID
    private let other = EngineHarness.otherBundleID

    private func gate(secure: Bool = false, _ configuration: EngineConfiguration) -> EngineGate {
        let flag = Box(secure)
        let gate = EngineGate(secureInput: { flag.value })
        gate.apply(configuration)
        return gate
    }

    private func field(_ bundleID: String, _ prefix: String = "hel", isSecure: Bool = false) -> FieldSnapshot {
        FieldSnapshot(bundleID: bundleID, prefix: prefix, caretRect: nil, isSecure: isSecure)
    }

    func testDisabledGlideMayNotReadAnything() {
        let gate = gate(EngineHarness.configuration(enabled: false))
        XCTAssertFalse(gate.isActive)
        XCTAssertFalse(gate.mayReadApp(editor))
        XCTAssertFalse(gate.mayRead(bundleID: editor, role: "AXTextField", subrole: nil))
    }

    func testOnlyAllowlistedAppsMayBeRead() {
        let gate = gate(EngineHarness.configuration())
        XCTAssertTrue(gate.mayReadApp(editor))
        XCTAssertFalse(gate.mayReadApp(other))
        XCTAssertTrue(gate.mayRead(bundleID: editor, role: "AXTextField", subrole: nil))
        XCTAssertFalse(gate.mayRead(bundleID: other, role: "AXTextField", subrole: nil))
    }

    func testSecureFieldsAreNeverReadEvenInAllowlistedApps() {
        let gate = gate(EngineHarness.configuration())
        XCTAssertFalse(gate.mayRead(bundleID: editor, role: "AXSecureTextField", subrole: nil))
        XCTAssertFalse(gate.mayRead(bundleID: editor, role: "AXTextField", subrole: "AXSecureTextField"))
    }

    func testSecureInputSuspendsEverything() {
        let gate = gate(secure: true, EngineHarness.configuration())
        XCTAssertFalse(gate.isActive)
        XCTAssertFalse(gate.mayReadApp(editor))
        XCTAssertFalse(gate.mayRead(bundleID: editor, role: "AXTextField", subrole: nil))
        XCTAssertFalse(gate.allowsSuggestions(field(editor)))
    }

    func testSecureInputIsReadLive() {
        let flag = Box(false)
        let gate = EngineGate(secureInput: { flag.value })
        gate.apply(EngineHarness.configuration())
        XCTAssertTrue(gate.isActive)
        flag.value = true
        XCTAssertFalse(gate.isActive)
        flag.value = false
        XCTAssertTrue(gate.isActive)
    }

    func testCloudNeedsCloudOnAllowlistedAndNotSecure() {
        let off = gate(EngineHarness.configuration(cloud: false))
        off.setCurrentField(field(editor))
        XCTAssertFalse(off.mayUseCloud())

        let on = gate(EngineHarness.configuration(cloud: true))
        on.setCurrentField(field(editor))
        XCTAssertTrue(on.mayUseCloud())

        on.setCurrentField(field(other))
        XCTAssertFalse(on.mayUseCloud())

        on.setCurrentField(field(editor, isSecure: true))
        XCTAssertFalse(on.mayUseCloud())

        on.setCurrentField(nil)
        XCTAssertFalse(on.mayUseCloud())
    }

    func testCloudStopsWhileSecureInputIsOn() {
        let flag = Box(false)
        let gate = EngineGate(secureInput: { flag.value })
        gate.apply(EngineHarness.configuration(cloud: true))
        gate.setCurrentField(field(editor))
        XCTAssertTrue(gate.mayUseCloud())
        flag.value = true
        XCTAssertFalse(gate.mayUseCloud())
    }

    func testAutocorrectFollowsItsSetting() {
        XCTAssertTrue(gate(EngineHarness.configuration(autocorrect: true)).allowsAutocorrect(field(editor)))
        XCTAssertFalse(gate(EngineHarness.configuration(autocorrect: false)).allowsAutocorrect(field(editor)))
        XCTAssertFalse(gate(EngineHarness.configuration()).allowsAutocorrect(field(other)))
    }
}

/// The pure rules the adapter applies to accept and autocorrect.
final class EngineRulesTests: XCTestCase {
    func testAcceptRequiresTheSameAppPrefixAndNotSecure() {
        let expected = FieldSnapshot(bundleID: "a.b", prefix: "hel", caretRect: nil, isSecure: false)
        XCTAssertTrue(EngineRules.isSameField(expected, FieldSnapshot(bundleID: "a.b", prefix: "hel", caretRect: nil, isSecure: false)))
        XCTAssertFalse(EngineRules.isSameField(expected, FieldSnapshot(bundleID: "a.b", prefix: "hell", caretRect: nil, isSecure: false)))
        XCTAssertFalse(EngineRules.isSameField(expected, FieldSnapshot(bundleID: "c.d", prefix: "hel", caretRect: nil, isSecure: false)))
        XCTAssertFalse(EngineRules.isSameField(expected, FieldSnapshot(bundleID: "a.b", prefix: "hel", caretRect: nil, isSecure: true)))
    }

    func testTrailingBoundaryReadsOnlyWordBoundaries() {
        XCTAssertEqual(EngineRules.trailingBoundary(in: "hi "), " ")
        XCTAssertEqual(EngineRules.trailingBoundary(in: "hi\n"), "\n")
        XCTAssertEqual(EngineRules.trailingBoundary(in: "hi."), ".")
        XCTAssertNil(EngineRules.trailingBoundary(in: "hi"))
        XCTAssertNil(EngineRules.trailingBoundary(in: "hi'"))
        XCTAssertNil(EngineRules.trailingBoundary(in: "hi_"))
        XCTAssertNil(EngineRules.trailingBoundary(in: ""))
    }

    func testAutocorrectEditKeepsTheBoundaryAndCountsItsUnits() {
        let lower = EngineRules.autocorrectEdit(before: "I think teh", boundary: " ", candidates: { _ in [] })
        XCTAssertEqual(lower?.text, "the ")
        XCTAssertEqual(lower?.replacingLast, 4)

        let title = EngineRules.autocorrectEdit(before: "Teh", boundary: "\n", candidates: { _ in [] })
        XCTAssertEqual(title?.text, "The\n")
        XCTAssertEqual(title?.replacingLast, 4)
    }

    func testAutocorrectEditUsesOnlyValidatedCorrections() {
        XCTAssertNil(EngineRules.autocorrectEdit(before: "xyzzy", boundary: " ", candidates: { _ in [] }))
        XCTAssertNil(EngineRules.autocorrectEdit(before: "helo", boundary: " ", candidates: { _ in ["elephant"] }))
        XCTAssertNil(EngineRules.autocorrectEdit(before: "use react", boundary: " ", candidates: { _ in ["reacts"] }))
        XCTAssertEqual(
            EngineRules.autocorrectEdit(before: "helo", boundary: " ", candidates: { _ in ["elephant", "hello"] })?.text,
            "hello "
        )
    }
}
