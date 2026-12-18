import XCTest
@testable import GlideCloud

final class CloudErrorTests: XCTestCase {
    func testStatusClassification() {
        XCTAssertEqual(CloudError.classify(httpStatus: 401), CloudError(.auth, httpStatus: 401))
        XCTAssertEqual(CloudError.classify(httpStatus: 403), CloudError(.auth, httpStatus: 403))
        XCTAssertEqual(CloudError.classify(httpStatus: 429), CloudError(.rateLimit, httpStatus: 429))
        XCTAssertEqual(CloudError.classify(httpStatus: 400), CloudError(.other, httpStatus: 400))
        XCTAssertEqual(CloudError.classify(httpStatus: 503), CloudError(.other, httpStatus: 503))
    }

    func testFallbackOnlyForAuthAndServerErrors() {
        XCTAssertTrue(CloudError(.auth).permitsFallback)
        XCTAssertTrue(CloudError(.auth, httpStatus: 401).permitsFallback)
        XCTAssertTrue(CloudError(.other, httpStatus: 500).permitsFallback)
        XCTAssertTrue(CloudError(.other, httpStatus: 599).permitsFallback)

        XCTAssertFalse(CloudError(.other, httpStatus: 400).permitsFallback)
        XCTAssertFalse(CloudError(.other, httpStatus: 404).permitsFallback)
        XCTAssertFalse(CloudError(.rateLimit, httpStatus: 429).permitsFallback)
        XCTAssertFalse(CloudError(.network).permitsFallback)
        XCTAssertFalse(CloudError(.other).permitsFallback)
    }

    func testDescriptionCarriesClassAndStatusOnly() {
        XCTAssertEqual(CloudError(.network).description, "CloudError(network)")
        XCTAssertEqual(CloudError(.other, httpStatus: 500).description, "CloudError(other, status: 500)")
    }
}

final class CloudPromptTests: XCTestCase {
    func testShortPrefixIsUnchanged() {
        XCTAssertEqual(CloudPrompt.boundedPrefix("hello wor"), "hello wor")
        XCTAssertEqual(CloudPrompt.boundedPrefix(""), "")
    }

    func testAsciiPrefixKeepsLast256Bytes() {
        let text = String(repeating: "a", count: 1000) + "xyz"
        let bounded = CloudPrompt.boundedPrefix(text)
        XCTAssertEqual(bounded.utf8.count, 256)
        XCTAssertTrue(bounded.hasSuffix("xyz"))
        XCTAssertEqual(bounded, String(text.suffix(256)))
    }

    func testExactlyLimitIsUnchanged() {
        let text = String(repeating: "b", count: 256)
        XCTAssertEqual(CloudPrompt.boundedPrefix(text), text)
    }

    func testCutInsideMultibyteScalarMovesForwardToBoundary() {
        // 70 four-byte emoji (280 bytes) plus "é" (2 bytes) is 282 bytes.
        // The 256-byte cut at offset 26 lands inside an emoji, so it moves to offset 28.
        let text = String(repeating: "😀", count: 70) + "é"
        XCTAssertEqual(text.utf8.count, 282)
        let bounded = CloudPrompt.boundedPrefix(text)
        XCTAssertEqual(bounded, String(repeating: "😀", count: 63) + "é")
        XCTAssertEqual(bounded.utf8.count, 254)
        XCTAssertTrue(bounded.utf8.count <= CloudPrompt.maxPrefixBytes)
    }

    func testTwoByteCharacterAtCutStaysWhole() {
        let text = "a" + String(repeating: "é", count: 200)
        let bounded = CloudPrompt.boundedPrefix(text)
        XCTAssertLessThanOrEqual(bounded.utf8.count, 256)
        XCTAssertEqual(bounded, String(repeating: "é", count: 128))
    }

    func testClampedMaxTokens() {
        XCTAssertEqual(CloudPrompt.clampedMaxTokens(0), 1)
        XCTAssertEqual(CloudPrompt.clampedMaxTokens(8), 8)
        XCTAssertEqual(CloudPrompt.clampedMaxTokens(64), 16)
    }

    func testSingleLineStopsAtNewline() {
        XCTAssertEqual(CloudPrompt.singleLine("ing the\nnext"), "ing the")
        XCTAssertEqual(CloudPrompt.singleLine("ing\rnext"), "ing")
        XCTAssertEqual(CloudPrompt.singleLine("\nstart"), "")
        XCTAssertEqual(CloudPrompt.singleLine(" the world"), " the world")
    }
}
