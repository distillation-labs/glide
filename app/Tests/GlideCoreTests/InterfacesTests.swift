import CoreGraphics
import XCTest
@testable import GlideCore

final class InterfacesTests: XCTestCase {
    func testFieldSnapshotEquality() {
        let rect = CGRect(x: 1, y: 2, width: 3, height: 4)
        let a = FieldSnapshot(bundleID: "com.apple.TextEdit", prefix: "teh", caretRect: rect, isSecure: false)
        let b = FieldSnapshot(bundleID: "com.apple.TextEdit", prefix: "teh", caretRect: rect, isSecure: false)
        XCTAssertEqual(a, b)
        XCTAssertNotEqual(a, FieldSnapshot(bundleID: "com.apple.TextEdit", prefix: "teh", caretRect: nil, isSecure: false))
    }
}
