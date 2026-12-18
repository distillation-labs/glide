import XCTest
@testable import GlideCore

final class ContextBounderTests: XCTestCase {
    func testShortTextIsUnchanged() {
        XCTAssertEqual(ContextBounder.boundedPrefix("hello"), "hello")
        XCTAssertEqual(ContextBounder.boundedPrefix(""), "")
    }

    func testKeepsLast256BytesOfLongAsciiText() {
        let text = String(repeating: "a", count: 300) + "END"
        let bounded = ContextBounder.boundedPrefix(text)
        XCTAssertEqual(bounded.utf8.count, 256)
        XCTAssertTrue(bounded.hasSuffix("END"))
    }

    func testExactLimitIsNotTrimmed() {
        let text = String(repeating: "x", count: 256)
        XCTAssertEqual(ContextBounder.boundedPrefix(text), text)
    }

    func testMultibyteCutMovesForwardToScalarBoundary() {
        let text = "é" + String(repeating: "é", count: 199) + "a"
        let bounded = ContextBounder.boundedPrefix(text)
        XCTAssertLessThanOrEqual(bounded.utf8.count, 256)
        XCTAssertEqual(bounded, String(repeating: "é", count: 127) + "a")
    }

    func testEmojiNeverSplit() {
        let text = "x" + String(repeating: "😀", count: 80)
        let bounded = ContextBounder.boundedPrefix(text)
        XCTAssertLessThanOrEqual(bounded.utf8.count, 256)
        XCTAssertTrue(bounded.allSatisfy { $0 == "😀" })
    }

    func testZeroLimitReturnsEmpty() {
        XCTAssertEqual(ContextBounder.boundedPrefix("abc", maxBytes: 0), "")
    }
}
