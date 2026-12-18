//! The only URLSession user in the app. Sends one request under a hard deadline and classifies failures.

import Foundation

public enum CloudTransport {
    public static let completionTimeout: TimeInterval = 2

    /// Ephemeral session: no disk cache, no persistent cookies.
    public static func makeSession() -> URLSession {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.urlCache = nil
        configuration.httpShouldSetCookies = false
        return URLSession(configuration: configuration)
    }

    static func jsonRequest<Body: Encodable>(
        url: URL,
        headers: [String: String],
        body: Body,
        timeout: TimeInterval
    ) throws -> URLRequest {
        let encoder = JSONEncoder()
        encoder.keyEncodingStrategy = .convertToSnakeCase
        let encoded: Data
        do {
            encoded = try encoder.encode(body)
        } catch {
            throw CloudError(.other)
        }
        var request = URLRequest(url: url, timeoutInterval: timeout)
        request.httpMethod = "POST"
        request.httpBody = encoded
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        request.setValue("application/json", forHTTPHeaderField: "Accept")
        for (name, value) in headers {
            request.setValue(value, forHTTPHeaderField: name)
        }
        return request
    }

    /// Races the request against `timeout`. A timeout is a network error. Caller cancellation propagates as `CancellationError`.
    static func send(_ request: URLRequest, session: URLSession, timeout: TimeInterval) async throws -> Data {
        try await withThrowingTaskGroup(of: Data.self) { group in
            defer { group.cancelAll() }
            group.addTask {
                try await fetch(request, session: session)
            }
            group.addTask {
                try await Task.sleep(nanoseconds: UInt64(timeout * 1_000_000_000))
                throw CloudError(.network)
            }
            guard let data = try await group.next() else {
                throw CloudError(.other)
            }
            return data
        }
    }

    static func decode<Response: Decodable>(_ type: Response.Type, from data: Data) throws -> Response {
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        do {
            return try decoder.decode(type, from: data)
        } catch {
            throw CloudError(.other)
        }
    }

    private static func fetch(_ request: URLRequest, session: URLSession) async throws -> Data {
        let data: Data
        let response: URLResponse
        do {
            (data, response) = try await session.data(for: request)
        } catch {
            if Task.isCancelled || (error as? URLError)?.code == .cancelled {
                throw CancellationError()
            }
            throw CloudError(.network)
        }
        guard let http = response as? HTTPURLResponse else {
            throw CloudError(.other)
        }
        guard (200..<300).contains(http.statusCode) else {
            throw CloudError.classify(httpStatus: http.statusCode)
        }
        return data
    }
}
