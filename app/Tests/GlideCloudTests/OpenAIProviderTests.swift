import GlideCore
import XCTest
@testable import GlideCloud

final class OpenAIProviderTests: XCTestCase {
    override func setUp() {
        super.setUp()
        MockURLProtocol.reset()
    }

    private func makeProvider(key: String? = "sk-test", timeout: TimeInterval = 2) -> OpenAIProvider {
        OpenAIProvider(apiKey: { key }, session: MockSession.make(), timeout: timeout)
    }

    func testIdentityAndDefaultModel() {
        XCTAssertEqual(makeProvider().id, "openai")
        XCTAssertEqual(OpenAIModel.default, "gpt-6-luna")
    }

    func testRequestShape() async throws {
        MockURLProtocol.install { _ in
            .respond(status: 200, body: jsonData(["output": [["type": "message", "content": [["type": "output_text", "text": "ing"]]]]]))
        }
        _ = try await makeProvider().complete(prefix: "hello wor", maxOutputTokens: 8)

        let request = try XCTUnwrap(MockURLProtocol.lastRequest)
        XCTAssertEqual(request.httpMethod, "POST")
        XCTAssertEqual(request.url?.absoluteString, "https://api.openai.com/v1/responses")
        XCTAssertEqual(request.value(forHTTPHeaderField: "Authorization"), "Bearer sk-test")
        XCTAssertEqual(request.value(forHTTPHeaderField: "Content-Type"), "application/json")

        let body = try XCTUnwrap(requestBodyJSON(request))
        XCTAssertEqual(body["model"] as? String, "gpt-6-luna")
        XCTAssertEqual(body["input"] as? String, "hello wor")
        XCTAssertEqual(body["store"] as? Bool, false)
        XCTAssertEqual(body["temperature"] as? Double, 0)
        XCTAssertEqual(body["max_output_tokens"] as? Int, 8)
        XCTAssertNotNil(body["instructions"] as? String)
    }

    func testOnlyBounded256BytePrefixIsSent() async throws {
        MockURLProtocol.install { _ in .respond(status: 200, body: jsonData(["output_text": " ok"])) }
        let longPrefix = String(repeating: "secretword ", count: 100) + "tail"
        _ = try await makeProvider().complete(prefix: longPrefix, maxOutputTokens: 16)

        let body = try XCTUnwrap(requestBodyJSON(MockURLProtocol.lastRequest))
        let input = try XCTUnwrap(body["input"] as? String)
        XCTAssertLessThanOrEqual(input.utf8.count, 256)
        XCTAssertTrue(input.hasSuffix("tail"))
        XCTAssertEqual(input, CloudPrompt.boundedPrefix(longPrefix))
    }

    func testParsesOutputMessageAndSkipsReasoningItems() async throws {
        MockURLProtocol.install { _ in
            .respond(status: 200, body: jsonData([
                "id": "resp_1",
                "output": [
                    ["type": "reasoning", "summary": []],
                    ["type": "message", "content": [["type": "output_text", "text": " the world"]]],
                ],
            ]))
        }
        let completion = try await makeProvider().complete(prefix: "hello", maxOutputTokens: 16)
        XCTAssertEqual(completion, " the world")
    }

    func testParsesConvenienceOutputText() async throws {
        MockURLProtocol.install { _ in .respond(status: 200, body: jsonData(["output_text": "ing"])) }
        let completion = try await makeProvider().complete(prefix: "hello wor", maxOutputTokens: 16)
        XCTAssertEqual(completion, "ing")
    }

    func testOutputIsCutAtNewline() async throws {
        MockURLProtocol.install { _ in .respond(status: 200, body: jsonData(["output_text": "ing\nsecond line"])) }
        let completion = try await makeProvider().complete(prefix: "hello wor", maxOutputTokens: 16)
        XCTAssertEqual(completion, "ing")
    }

    func testEmptyOutputIsEmptyString() async throws {
        MockURLProtocol.install { _ in .respond(status: 200, body: jsonData(["output": []])) }
        let completion = try await makeProvider().complete(prefix: "hello", maxOutputTokens: 16)
        XCTAssertEqual(completion, "")
    }

    func testEmptyPrefixSkipsNetwork() async throws {
        let completion = try await makeProvider().complete(prefix: "", maxOutputTokens: 16)
        XCTAssertEqual(completion, "")
        XCTAssertEqual(MockURLProtocol.requestCount, 0)
    }

    func testMissingKeyIsAuthErrorWithoutNetwork() async {
        await assertThrowsCloudError(CloudError(.auth)) {
            _ = try await self.makeProvider(key: nil).complete(prefix: "hello", maxOutputTokens: 16)
        }
        await assertThrowsCloudError(CloudError(.auth)) {
            _ = try await self.makeProvider(key: "").complete(prefix: "hello", maxOutputTokens: 16)
        }
        XCTAssertEqual(MockURLProtocol.requestCount, 0)
    }

    func testUnauthorizedIsAuthError() async {
        MockURLProtocol.install { _ in .respond(status: 401, body: Data()) }
        await assertThrowsCloudError(CloudError(.auth, httpStatus: 401)) {
            _ = try await self.makeProvider().complete(prefix: "hello", maxOutputTokens: 16)
        }
    }

    func testRateLimitIsClassified() async {
        MockURLProtocol.install { _ in .respond(status: 429, body: Data()) }
        await assertThrowsCloudError(CloudError(.rateLimit, httpStatus: 429)) {
            _ = try await self.makeProvider().complete(prefix: "hello", maxOutputTokens: 16)
        }
    }

    func testServerErrorIsOtherWithStatus() async {
        MockURLProtocol.install { _ in .respond(status: 503, body: Data()) }
        await assertThrowsCloudError(CloudError(.other, httpStatus: 503)) {
            _ = try await self.makeProvider().complete(prefix: "hello", maxOutputTokens: 16)
        }
    }

    func testContentErrorIsOtherWithStatus() async {
        MockURLProtocol.install { _ in .respond(status: 400, body: Data()) }
        await assertThrowsCloudError(CloudError(.other, httpStatus: 400)) {
            _ = try await self.makeProvider().complete(prefix: "hello", maxOutputTokens: 16)
        }
    }

    func testMalformedBodyIsOther() async {
        MockURLProtocol.install { _ in .respond(status: 200, body: Data("not json".utf8)) }
        await assertThrowsCloudError(CloudError(.other)) {
            _ = try await self.makeProvider().complete(prefix: "hello", maxOutputTokens: 16)
        }
    }

    func testTransportFailureIsNetworkError() async {
        MockURLProtocol.install { _ in .fail(URLError(.notConnectedToInternet)) }
        await assertThrowsCloudError(CloudError(.network)) {
            _ = try await self.makeProvider().complete(prefix: "hello", maxOutputTokens: 16)
        }
    }

    func testDeadlineExpiryIsNetworkError() async {
        MockURLProtocol.install { _ in .hang }
        let start = Date()
        await assertThrowsCloudError(CloudError(.network)) {
            _ = try await self.makeProvider(timeout: 0.2).complete(prefix: "hello", maxOutputTokens: 16)
        }
        XCTAssertLessThan(Date().timeIntervalSince(start), 2)
    }

    func testCallerCancellationPropagatesAsCancellationError() async throws {
        MockURLProtocol.install { _ in .hang }
        let provider = makeProvider(timeout: 10)
        let task = Task {
            try await provider.complete(prefix: "hello", maxOutputTokens: 16)
        }
        try await Task.sleep(nanoseconds: 50_000_000)
        task.cancel()
        do {
            _ = try await task.value
            XCTFail("expected cancellation")
        } catch {
            XCTAssertTrue(error is CancellationError, "got \(error)")
        }
    }

    func testErrorsNeverContainResponseOrPromptText() async {
        MockURLProtocol.install { _ in .respond(status: 400, body: Data("echoed user text secret-value".utf8)) }
        do {
            _ = try await makeProvider().complete(prefix: "private prompt words", maxOutputTokens: 16)
            XCTFail("expected error")
        } catch let error as CloudError {
            let rendered = "\(error) \(error.description)"
            XCTAssertFalse(rendered.contains("echoed"))
            XCTAssertFalse(rendered.contains("secret-value"))
            XCTAssertFalse(rendered.contains("private prompt"))
            XCTAssertFalse(rendered.contains("sk-test"))
        } catch {
            XCTFail("unexpected error type \(error)")
        }
    }

    func testKeyStoreInitializerReadsStoredKey() async throws {
        let store = MemoryKeyStore()
        try store.setAPIKey("sk-from-store", for: .openAI)
        MockURLProtocol.install { _ in .respond(status: 200, body: jsonData(["output_text": "x"])) }
        let provider = OpenAIProvider(keyStore: store, session: MockSession.make(), timeout: 2)
        _ = try await provider.complete(prefix: "hello", maxOutputTokens: 16)
        XCTAssertEqual(MockURLProtocol.lastRequest?.value(forHTTPHeaderField: "Authorization"), "Bearer sk-from-store")
    }
}

/// Asserts that `operation` throws a `CloudError` equal to `expected`.
func assertThrowsCloudError(
    _ expected: CloudError,
    file: StaticString = #filePath,
    line: UInt = #line,
    _ operation: () async throws -> Void
) async {
    do {
        try await operation()
        XCTFail("expected \(expected)", file: file, line: line)
    } catch let error as CloudError {
        XCTAssertEqual(error, expected, file: file, line: line)
    } catch {
        XCTFail("expected CloudError, got \(error)", file: file, line: line)
    }
}
