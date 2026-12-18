import GlideCore
import XCTest
@testable import GlideCloud

final class AnthropicProviderTests: XCTestCase {
    override func setUp() {
        super.setUp()
        MockURLProtocol.reset()
    }

    private func makeProvider(key: String? = "sk-ant-test", timeout: TimeInterval = 2) -> AnthropicProvider {
        AnthropicProvider(apiKey: { key }, session: MockSession.make(), timeout: timeout)
    }

    func testIdentityAndDefaultModel() {
        XCTAssertEqual(makeProvider().id, "anthropic")
        XCTAssertEqual(AnthropicModel.default, "claude-haiku-5-5")
    }

    func testRequestShape() async throws {
        MockURLProtocol.install { _ in
            .respond(status: 200, body: jsonData(["content": [["type": "text", "text": " world"]]]))
        }
        _ = try await makeProvider().complete(prefix: "hello", maxOutputTokens: 8)

        let request = try XCTUnwrap(MockURLProtocol.lastRequest)
        XCTAssertEqual(request.httpMethod, "POST")
        XCTAssertEqual(request.url?.absoluteString, "https://api.anthropic.com/v1/messages")
        XCTAssertEqual(request.value(forHTTPHeaderField: "x-api-key"), "sk-ant-test")
        XCTAssertEqual(request.value(forHTTPHeaderField: "anthropic-version"), "2023-06-01")
        XCTAssertNil(request.value(forHTTPHeaderField: "Authorization"))

        let body = try XCTUnwrap(requestBodyJSON(request))
        XCTAssertEqual(body["model"] as? String, "claude-haiku-5-5")
        XCTAssertEqual(body["max_tokens"] as? Int, 8)
        XCTAssertEqual(body["temperature"] as? Double, 0)
        XCTAssertEqual(body["stop_sequences"] as? [String], ["\n"])
        XCTAssertNotNil(body["system"] as? String)

        let messages = try XCTUnwrap(body["messages"] as? [[String: Any]])
        XCTAssertEqual(messages.count, 1)
        XCTAssertEqual(messages.first?["role"] as? String, "user")
        XCTAssertEqual(messages.first?["content"] as? String, "hello")
    }

    func testOnlyBounded256BytePrefixIsSent() async throws {
        MockURLProtocol.install { _ in .respond(status: 200, body: jsonData(["content": [["type": "text", "text": "ok"]]])) }
        let longPrefix = String(repeating: "x", count: 900) + "the end"
        _ = try await makeProvider().complete(prefix: longPrefix, maxOutputTokens: 16)

        let body = try XCTUnwrap(requestBodyJSON(MockURLProtocol.lastRequest))
        let messages = try XCTUnwrap(body["messages"] as? [[String: Any]])
        let content = try XCTUnwrap(messages.first?["content"] as? String)
        XCTAssertLessThanOrEqual(content.utf8.count, 256)
        XCTAssertEqual(content, CloudPrompt.boundedPrefix(longPrefix))
    }

    func testJoinsTextBlocksAndSkipsOthers() async throws {
        MockURLProtocol.install { _ in
            .respond(status: 200, body: jsonData([
                "content": [
                    ["type": "thinking", "thinking": "hidden"],
                    ["type": "text", "text": " the"],
                    ["type": "text", "text": " future"],
                ],
                "stop_reason": "end_turn",
            ]))
        }
        let completion = try await makeProvider().complete(prefix: "hello", maxOutputTokens: 16)
        XCTAssertEqual(completion, " the future")
    }

    func testOutputIsCutAtNewline() async throws {
        MockURLProtocol.install { _ in .respond(status: 200, body: jsonData(["content": [["type": "text", "text": " ahead\nmore"]]])) }
        let completion = try await makeProvider().complete(prefix: "hello", maxOutputTokens: 16)
        XCTAssertEqual(completion, " ahead")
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
        XCTAssertEqual(MockURLProtocol.requestCount, 0)
    }

    func testForbiddenIsAuthError() async {
        MockURLProtocol.install { _ in .respond(status: 403, body: Data()) }
        await assertThrowsCloudError(CloudError(.auth, httpStatus: 403)) {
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
        MockURLProtocol.install { _ in .respond(status: 500, body: Data()) }
        await assertThrowsCloudError(CloudError(.other, httpStatus: 500)) {
            _ = try await self.makeProvider().complete(prefix: "hello", maxOutputTokens: 16)
        }
    }

    func testContentErrorIsOtherWithStatus() async {
        MockURLProtocol.install { _ in .respond(status: 400, body: Data()) }
        await assertThrowsCloudError(CloudError(.other, httpStatus: 400)) {
            _ = try await self.makeProvider().complete(prefix: "hello", maxOutputTokens: 16)
        }
    }

    func testTransportFailureIsNetworkError() async {
        MockURLProtocol.install { _ in .fail(URLError(.timedOut)) }
        await assertThrowsCloudError(CloudError(.network)) {
            _ = try await self.makeProvider().complete(prefix: "hello", maxOutputTokens: 16)
        }
    }

    func testDeadlineExpiryIsNetworkError() async {
        MockURLProtocol.install { _ in .hang }
        await assertThrowsCloudError(CloudError(.network)) {
            _ = try await self.makeProvider(timeout: 0.2).complete(prefix: "hello", maxOutputTokens: 16)
        }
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
        MockURLProtocol.install { _ in .respond(status: 500, body: Data("echoed user text secret-value".utf8)) }
        do {
            _ = try await makeProvider().complete(prefix: "private prompt words", maxOutputTokens: 16)
            XCTFail("expected error")
        } catch let error as CloudError {
            let rendered = "\(error) \(error.description)"
            XCTAssertFalse(rendered.contains("echoed"))
            XCTAssertFalse(rendered.contains("secret-value"))
            XCTAssertFalse(rendered.contains("private prompt"))
            XCTAssertFalse(rendered.contains("sk-ant-test"))
        } catch {
            XCTFail("unexpected error type \(error)")
        }
    }
}
