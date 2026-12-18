import GlideCore
import XCTest
@testable import GlideCloud

final class FallbackCompletionProviderTests: XCTestCase {
    override func setUp() {
        super.setUp()
        MockURLProtocol.reset()
    }

    private func chain(_ primary: Result<String, Error>, _ secondary: Result<String, Error>) -> (FallbackCompletionProvider, StubProvider, StubProvider) {
        let first = StubProvider(id: "first", outcome: primary)
        let second = StubProvider(id: "second", outcome: secondary)
        let provider = FallbackCompletionProvider(providers: [first, second])!
        return (provider, first, second)
    }

    func testEmptyChainIsRejected() {
        XCTAssertNil(FallbackCompletionProvider(providers: []))
    }

    func testIdJoinsProviderOrder() {
        let (provider, _, _) = chain(.success(""), .success(""))
        XCTAssertEqual(provider.id, "first>second")
    }

    func testPrimarySuccessSkipsSecondary() async throws {
        let (provider, first, second) = chain(.success(" world"), .success(" other"))
        let completion = try await provider.complete(prefix: "hello", maxOutputTokens: 16)
        XCTAssertEqual(completion, " world")
        XCTAssertEqual(first.callCount, 1)
        XCTAssertEqual(second.callCount, 0)
    }

    func testEmptyPrimarySuccessDoesNotFallBack() async throws {
        let (provider, _, second) = chain(.success(""), .success(" other"))
        let completion = try await provider.complete(prefix: "hello", maxOutputTokens: 16)
        XCTAssertEqual(completion, "")
        XCTAssertEqual(second.callCount, 0)
    }

    func testAuthFailureFallsBack() async throws {
        let (provider, _, second) = chain(.failure(CloudError(.auth, httpStatus: 401)), .success(" fallback"))
        let completion = try await provider.complete(prefix: "hello", maxOutputTokens: 16)
        XCTAssertEqual(completion, " fallback")
        XCTAssertEqual(second.callCount, 1)
    }

    func testServerErrorFallsBack() async throws {
        let (provider, _, second) = chain(.failure(CloudError(.other, httpStatus: 502)), .success(" fallback"))
        let completion = try await provider.complete(prefix: "hello", maxOutputTokens: 16)
        XCTAssertEqual(completion, " fallback")
        XCTAssertEqual(second.callCount, 1)
    }

    func testContentErrorDoesNotFallBack() async {
        let (provider, _, second) = chain(.failure(CloudError(.other, httpStatus: 400)), .success(" fallback"))
        await assertThrowsCloudError(CloudError(.other, httpStatus: 400)) {
            _ = try await provider.complete(prefix: "hello", maxOutputTokens: 16)
        }
        XCTAssertEqual(second.callCount, 0)
    }

    func testRateLimitDoesNotFallBack() async {
        let (provider, _, second) = chain(.failure(CloudError(.rateLimit, httpStatus: 429)), .success(" fallback"))
        await assertThrowsCloudError(CloudError(.rateLimit, httpStatus: 429)) {
            _ = try await provider.complete(prefix: "hello", maxOutputTokens: 16)
        }
        XCTAssertEqual(second.callCount, 0)
    }

    func testNetworkFailureDoesNotFallBack() async {
        let (provider, _, second) = chain(.failure(CloudError(.network)), .success(" fallback"))
        await assertThrowsCloudError(CloudError(.network)) {
            _ = try await provider.complete(prefix: "hello", maxOutputTokens: 16)
        }
        XCTAssertEqual(second.callCount, 0)
    }

    func testCancellationDoesNotFallBack() async {
        let (provider, _, second) = chain(.failure(CancellationError()), .success(" fallback"))
        do {
            _ = try await provider.complete(prefix: "hello", maxOutputTokens: 16)
            XCTFail("expected cancellation")
        } catch {
            XCTAssertTrue(error is CancellationError)
        }
        XCTAssertEqual(second.callCount, 0)
    }

    func testSecondaryFailureIsSurfaced() async {
        let (provider, _, _) = chain(.failure(CloudError(.auth, httpStatus: 401)), .failure(CloudError(.rateLimit, httpStatus: 429)))
        await assertThrowsCloudError(CloudError(.rateLimit, httpStatus: 429)) {
            _ = try await provider.complete(prefix: "hello", maxOutputTokens: 16)
        }
    }

    func testOpenAIAuthFailureFallsBackToAnthropicOverTheWire() async throws {
        MockURLProtocol.install { request in
            if request.url?.host == "api.openai.com" {
                return .respond(status: 401, body: Data())
            }
            return .respond(status: 200, body: jsonData(["content": [["type": "text", "text": " from anthropic"]]]))
        }
        let keys = MemoryKeyStore()
        try keys.setAPIKey("sk-openai", for: .openAI)
        try keys.setAPIKey("sk-ant", for: .anthropic)
        let session = MockSession.make()
        let provider = try XCTUnwrap(FallbackCompletionProvider(providers: [
            OpenAIProvider(keyStore: keys, session: session, timeout: 2),
            AnthropicProvider(keyStore: keys, session: session, timeout: 2),
        ]))

        let completion = try await provider.complete(prefix: "hello wor", maxOutputTokens: 16)
        XCTAssertEqual(completion, " from anthropic")
        XCTAssertEqual(MockURLProtocol.requestCount, 2)
    }

    func testOpenAIContentErrorDoesNotFallBackOverTheWire() async throws {
        MockURLProtocol.install { request in
            if request.url?.host == "api.openai.com" {
                return .respond(status: 400, body: Data())
            }
            return .respond(status: 200, body: jsonData(["content": [["type": "text", "text": " unused"]]]))
        }
        let keys = MemoryKeyStore()
        try keys.setAPIKey("sk-openai", for: .openAI)
        try keys.setAPIKey("sk-ant", for: .anthropic)
        let session = MockSession.make()
        let provider = try XCTUnwrap(FallbackCompletionProvider(providers: [
            OpenAIProvider(keyStore: keys, session: session, timeout: 2),
            AnthropicProvider(keyStore: keys, session: session, timeout: 2),
        ]))

        await assertThrowsCloudError(CloudError(.other, httpStatus: 400)) {
            _ = try await provider.complete(prefix: "hello wor", maxOutputTokens: 16)
        }
        XCTAssertEqual(MockURLProtocol.requestCount, 1)
    }
}
