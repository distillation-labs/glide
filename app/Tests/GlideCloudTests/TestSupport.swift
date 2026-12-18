import Foundation
import GlideCore
import XCTest
@testable import GlideCloud

/// Serves canned HTTP replies to URLSession so that no test touches the network.
final class MockURLProtocol: URLProtocol {
    enum Reply {
        case respond(status: Int, body: Data)
        case hang
        case fail(Error)
    }

    private static let lock = NSLock()
    private static var handler: ((URLRequest) -> Reply)?
    private static var recordedRequests: [URLRequest] = []

    static var lastRequest: URLRequest? {
        lock.lock()
        defer { lock.unlock() }
        return recordedRequests.last
    }

    static var requestCount: Int {
        lock.lock()
        defer { lock.unlock() }
        return recordedRequests.count
    }

    static func install(_ handler: @escaping (URLRequest) -> Reply) {
        lock.lock()
        defer { lock.unlock() }
        self.handler = handler
        recordedRequests = []
    }

    static func reset() {
        install { _ in .respond(status: 500, body: Data()) }
    }

    override class func canInit(with request: URLRequest) -> Bool {
        true
    }

    override class func canonicalRequest(for request: URLRequest) -> URLRequest {
        request
    }

    override func startLoading() {
        Self.lock.lock()
        Self.recordedRequests.append(Self.capturingBody(request))
        let handler = Self.handler
        Self.lock.unlock()

        let reply = handler?(request) ?? .respond(status: 500, body: Data())
        switch reply {
        case .hang:
            return
        case let .fail(error):
            client?.urlProtocol(self, didFailWithError: error)
        case let .respond(status, body):
            let response = HTTPURLResponse(
                url: request.url!,
                statusCode: status,
                httpVersion: "HTTP/1.1",
                headerFields: ["Content-Type": "application/json"]
            )!
            client?.urlProtocol(self, didReceive: response, cacheStoragePolicy: .notAllowed)
            client?.urlProtocol(self, didLoad: body)
            client?.urlProtocolDidFinishLoading(self)
        }
    }

    override func stopLoading() {}

    /// URLSession delivers request bodies as a stream to URLProtocol, so copy it into `httpBody` for assertions.
    private static func capturingBody(_ request: URLRequest) -> URLRequest {
        var captured = request
        guard captured.httpBody == nil, let stream = request.httpBodyStream else {
            return captured
        }
        stream.open()
        defer { stream.close() }
        var data = Data()
        let bufferSize = 1024
        var buffer = [UInt8](repeating: 0, count: bufferSize)
        while stream.hasBytesAvailable {
            let read = stream.read(&buffer, maxLength: bufferSize)
            if read <= 0 {
                break
            }
            data.append(buffer, count: read)
        }
        captured.httpBody = data
        return captured
    }
}

enum MockSession {
    static func make() -> URLSession {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.protocolClasses = [MockURLProtocol.self]
        return URLSession(configuration: configuration)
    }
}

/// Test double for `CompletionProvider` with a fixed outcome.
final class StubProvider: CompletionProvider, @unchecked Sendable {
    let id: String
    private let outcome: Result<String, Error>
    private(set) var callCount = 0

    init(id: String, outcome: Result<String, Error>) {
        self.id = id
        self.outcome = outcome
    }

    func complete(prefix: String, maxOutputTokens: Int) async throws -> String {
        callCount += 1
        return try outcome.get()
    }
}

/// In-memory `APIKeyStore` so that provider tests never touch the Keychain.
final class MemoryKeyStore: APIKeyStore, @unchecked Sendable {
    private var keys: [CloudKeyAccount: String] = [:]

    func apiKey(for account: CloudKeyAccount) -> String? {
        keys[account]
    }

    func setAPIKey(_ key: String, for account: CloudKeyAccount) throws {
        keys[account] = key.isEmpty ? nil : key
    }

    func removeAPIKey(for account: CloudKeyAccount) throws {
        keys[account] = nil
    }
}

func jsonData(_ object: Any) -> Data {
    try! JSONSerialization.data(withJSONObject: object)
}

func requestBodyJSON(_ request: URLRequest?) -> [String: Any]? {
    guard let body = request?.httpBody else {
        return nil
    }
    return try? JSONSerialization.jsonObject(with: body) as? [String: Any]
}
