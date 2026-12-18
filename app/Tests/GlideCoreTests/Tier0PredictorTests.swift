import XCTest
@testable import GlideCore

final class Tier0PredictorTests: XCTestCase {
    private let table = Tier0Table(
        version: 1,
        source: "test",
        minCount: 5,
        unigrams: ["hello": 10, "help": 8, "world": 9, "the": 50, "then": 3, "want": 5],
        bigrams: [
            "hello": ["world": 12, "there": 2],
            "i": ["want": 9],
            "want": ["to": 30],
        ]
    )

    private var predictor: Tier0Predictor {
        Tier0Predictor(table: table)
    }

    func testBigramContinuesPartialWordFromPreviousWord() {
        XCTAssertEqual(predictor.suffix(for: "hello wor"), "ld")
    }

    func testUnigramPrefixCompletionPicksMostFrequentWord() {
        XCTAssertEqual(predictor.suffix(for: "hel"), "lo")
        XCTAssertEqual(predictor.suffix(for: "th"), "e")
    }

    func testNextWordAfterWhitespaceUsesMostLikelyFollower() {
        XCTAssertEqual(predictor.suffix(for: "hello "), "world")
        XCTAssertEqual(predictor.suffix(for: "I "), "want")
    }

    func testCompleteWordWithFollowersSuggestsSpaceAndNextWord() {
        XCTAssertEqual(predictor.suffix(for: "I want"), " to")
    }

    func testNoPredictionWithoutContextOrMatch() {
        XCTAssertNil(predictor.suffix(for: ""))
        XCTAssertNil(predictor.suffix(for: "zzz"))
        XCTAssertNil(predictor.suffix(for: "hello,"))
        XCTAssertNil(predictor.suffix(for: "xyz "))
    }

    func testAllCapsPartialWordIsNotCompleted() {
        XCTAssertNil(predictor.suffix(for: "HEL"))
    }

    func testEmptyTableNeverPredicts() {
        let empty = Tier0Predictor(table: .empty)
        XCTAssertTrue(empty.isEmpty)
        XCTAssertNil(empty.suffix(for: "hel"))
    }

    func testBundledTableLoadsAndPredicts() {
        let bundled = Tier0Predictor.bundled
        XCTAssertFalse(bundled.isEmpty)
        let suffix = bundled.suffix(for: "hel")
        XCTAssertNotNil(suffix)
        XCTAssertFalse(suffix?.isEmpty ?? true)
        XCTAssertFalse(suffix?.contains(where: { $0.isWhitespace && $0 != " " }) ?? true)
        XCTAssertEqual(bundled.suffix(for: "thank "), "you")
        XCTAssertEqual(bundled.suffix(for: "I "), "am")
    }

    func testBundledTableMeetsSizeAndCountRules() throws {
        let url = try XCTUnwrap(Bundle.module.url(forResource: "tier0", withExtension: "json"))
        let data = try Data(contentsOf: url)
        XCTAssertLessThan(data.count, 5 * 1024 * 1024)
        let decoded = try JSONDecoder().decode(Tier0Table.self, from: data)
        XCTAssertEqual(decoded.minCount, 5)
        XCTAssertTrue(decoded.unigrams.values.allSatisfy { $0 >= 5 })
        XCTAssertTrue(decoded.bigrams.values.flatMap { $0.values }.allSatisfy { $0 >= 5 })
        XCTAssertTrue(decoded.unigrams.keys.allSatisfy { key in
            key.allSatisfy { $0 == "'" || ($0.isASCII && $0.isLetter) }
        })
    }
}
