import XCTest
@testable import GlideCore

final class SecurityPolicyTests: XCTestCase {
    private let allowed = "com.example.editor"

    private func enabledPolicy(cloud: Bool = false) -> SecurityPolicy {
        SecurityPolicy(isEnabled: true, allowedBundleIDs: [allowed], cloudEnabled: cloud)
    }

    private func snapshot(bundleID: String? = nil, isSecure: Bool = false) -> FieldSnapshot {
        FieldSnapshot(bundleID: bundleID ?? allowed, prefix: "teh", caretRect: nil, isSecure: isSecure)
    }

    func testDefaultPolicyIsFullyOff() {
        let policy = SecurityPolicy()
        XCTAssertFalse(policy.isEnabled)
        XCTAssertTrue(policy.allowedBundleIDs.isEmpty)
        XCTAssertFalse(policy.cloudEnabled)
        XCTAssertFalse(policy.secureInputActive)
        XCTAssertFalse(policy.mayRead(bundleID: allowed, role: "AXTextField", subrole: nil))
        XCTAssertFalse(policy.allowsSuggestions(for: snapshot()))
    }

    func testSecureFieldDetectionUsesRoleOrSubrole() {
        XCTAssertTrue(SecurityPolicy.isSecureField(role: "AXSecureTextField", subrole: nil))
        XCTAssertTrue(SecurityPolicy.isSecureField(role: "AXTextField", subrole: "AXSecureTextField"))
        XCTAssertFalse(SecurityPolicy.isSecureField(role: "AXTextField", subrole: nil))
        XCTAssertFalse(SecurityPolicy.isSecureField(role: nil, subrole: nil))
    }

    func testReaderGateRequiresEveryCondition() {
        let policy = enabledPolicy()
        XCTAssertTrue(policy.mayRead(bundleID: allowed, role: "AXTextArea", subrole: nil))
        XCTAssertFalse(policy.mayRead(bundleID: "com.example.other", role: "AXTextArea", subrole: nil))
        XCTAssertFalse(policy.mayRead(bundleID: allowed, role: "AXSecureTextField", subrole: nil))
        XCTAssertFalse(policy.mayRead(bundleID: allowed, role: "AXTextField", subrole: "AXSecureTextField"))

        var disabled = policy
        disabled.isEnabled = false
        XCTAssertFalse(disabled.mayRead(bundleID: allowed, role: "AXTextArea", subrole: nil))

        var secureInput = policy
        secureInput.secureInputActive = true
        XCTAssertFalse(secureInput.mayRead(bundleID: allowed, role: "AXTextArea", subrole: nil))
        XCTAssertFalse(secureInput.allowsSuggestions(for: snapshot()))
    }

    func testSecureSnapshotNeverGetsSuggestionsOrCloud() {
        let policy = enabledPolicy(cloud: true)
        XCTAssertTrue(policy.allowsSuggestions(for: snapshot()))
        XCTAssertFalse(policy.allowsSuggestions(for: snapshot(isSecure: true)))
        XCTAssertFalse(policy.allowsCloud(for: snapshot(isSecure: true)))
    }

    func testNonAllowlistedAppGetsNothing() {
        let policy = enabledPolicy(cloud: true)
        XCTAssertFalse(policy.allowsSuggestions(for: snapshot(bundleID: "com.example.other")))
        XCTAssertFalse(policy.allowsCloud(for: snapshot(bundleID: "com.example.other")))
        XCTAssertFalse(policy.allowsAutocorrect(for: snapshot(bundleID: "com.example.other")))
    }

    func testCloudRequiresOptInAndAllowlist() {
        XCTAssertFalse(enabledPolicy(cloud: false).allowsCloud(for: snapshot()))
        XCTAssertTrue(enabledPolicy(cloud: true).allowsCloud(for: snapshot()))
    }

    func testAutocorrectDefaultsOnWithinAllowlistedApps() {
        let policy = enabledPolicy()
        XCTAssertTrue(policy.autocorrectEnabled)
        XCTAssertTrue(policy.allowsAutocorrect(for: snapshot()))

        var off = policy
        off.autocorrectEnabled = false
        XCTAssertFalse(off.allowsAutocorrect(for: snapshot()))
    }

    func testKillSwitchStopsEverything() {
        var policy = enabledPolicy(cloud: true)
        policy.isEnabled = false
        XCTAssertFalse(policy.allowsSuggestions(for: snapshot()))
        XCTAssertFalse(policy.allowsCloud(for: snapshot()))
        XCTAssertFalse(policy.allowsAutocorrect(for: snapshot()))
    }
}

final class KeyClassifierTests: XCTestCase {
    func testPlainTabIsTab() {
        XCTAssertEqual(KeyClassifier.classify(keyCode: 48), .tab)
    }

    func testTabWithModifiersIsOtherSoSystemShortcutsPass() {
        XCTAssertEqual(KeyClassifier.classify(keyCode: 48, modifiers: [.shift]), .other)
        XCTAssertEqual(KeyClassifier.classify(keyCode: 48, modifiers: [.command]), .other)
        XCTAssertEqual(KeyClassifier.classify(keyCode: 48, modifiers: [.control]), .other)
        XCTAssertEqual(KeyClassifier.classify(keyCode: 48, modifiers: [.option]), .other)
    }

    func testOtherKeysAreOther() {
        XCTAssertEqual(KeyClassifier.classify(keyCode: 36), .other)
        XCTAssertEqual(KeyClassifier.classify(keyCode: 0), .other)
        XCTAssertEqual(KeyClassifier.classify(keyCode: 53), .other)
    }
}
