import XCTest
@testable import GlideCore

final class CompletionClampTests: XCTestCase {
    func testPlainSuffixIsKept() {
        XCTAssertEqual(CompletionClamp.clamp("lo there", prefix: "hel"), "lo there")
    }

    func testEchoedFullPrefixIsRemoved() {
        XCTAssertEqual(CompletionClamp.clamp("I want to go", prefix: "I want to"), " go")
        XCTAssertEqual(CompletionClamp.clamp("hello there", prefix: "hel"), "lo there")
    }

    func testEchoedPartialWordOnlyIsRejected() {
        XCTAssertNil(CompletionClamp.clamp("want to", prefix: "I want"))
    }

    func testDuplicateLeadingSpaceIsDropped() {
        XCTAssertEqual(CompletionClamp.clamp(" to go", prefix: "I want "), "to go")
    }

    func testOnlyFirstLineIsUsed() {
        XCTAssertEqual(CompletionClamp.clamp("line one\nline two", prefix: "x"), "line one")
        XCTAssertEqual(CompletionClamp.clamp("line one\r\nline two", prefix: "x"), "line one")
    }

    func testTabsBecomeSpacesAndControlCharactersAreDropped() {
        XCTAssertEqual(CompletionClamp.clamp("a\tb", prefix: "x"), "a b")
        XCTAssertEqual(CompletionClamp.clamp("a\u{7}b", prefix: "x"), "ab")
    }

    func testTokenCapIsSixteen() {
        let words = (1...20).map { "w\($0)" }.joined(separator: " ")
        let expected = (1...16).map { "w\($0)" }.joined(separator: " ")
        XCTAssertEqual(CompletionClamp.clamp(words, prefix: "x"), expected)
    }

    func testRequestedTokenLimitCanBeLower() {
        XCTAssertEqual(CompletionClamp.clamp("a b c d", prefix: "x", maxOutputTokens: 2), "a b")
        XCTAssertNil(CompletionClamp.clamp("a b", prefix: "x", maxOutputTokens: 0))
    }

    func testCharacterCapIsEighty() {
        let long = String(repeating: "abcdefgh ", count: 30)
        let clamped = CompletionClamp.clamp(long, prefix: "x", maxOutputTokens: 1000)
        XCTAssertNotNil(clamped)
        XCTAssertLessThanOrEqual(clamped?.count ?? .max, 80)
    }

    func testEmptyAndWhitespaceOutputMeansNoSuggestion() {
        XCTAssertNil(CompletionClamp.clamp("", prefix: "x"))
        XCTAssertNil(CompletionClamp.clamp("   ", prefix: "x"))
        XCTAssertNil(CompletionClamp.clamp("\n", prefix: "x"))
        XCTAssertNil(CompletionClamp.clamp("hello", prefix: "hello"))
    }

    func testTrailingWhitespaceIsTrimmed() {
        XCTAssertEqual(CompletionClamp.clamp("word   ", prefix: "x"), "word")
    }
}
