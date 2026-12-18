//! Anthropic tier-1 completion provider, backed by the Messages API.

import Foundation
import GlideCore

public enum AnthropicModel {
    /// UNVERIFIED model id from research. Confirm against Anthropic's model list before release.
    public static let `default` = "claude-haiku-5-5"
}

public struct AnthropicProvider: CompletionProvider {
    public let id = "anthropic"

    private static let endpoint = URL(string: "https://api.anthropic.com/v1/messages")!
    private static let apiVersion = "2023-06-01"

    private let model: String
    private let session: URLSession
    private let timeout: TimeInterval
    private let apiKey: @Sendable () -> String?

    /// Reads the key on every call so that Keychain changes apply immediately and no copy is kept in memory.
    public init(
        apiKey: @escaping @Sendable () -> String?,
        model: String = AnthropicModel.default,
        session: URLSession = CloudTransport.makeSession(),
        timeout: TimeInterval = CloudTransport.completionTimeout
    ) {
        self.apiKey = apiKey
        self.model = model
        self.session = session
        self.timeout = timeout
    }

    public init(
        keyStore: any APIKeyStore,
        model: String = AnthropicModel.default,
        session: URLSession = CloudTransport.makeSession(),
        timeout: TimeInterval = CloudTransport.completionTimeout
    ) {
        self.init(
            apiKey: { keyStore.apiKey(for: .anthropic) },
            model: model,
            session: session,
            timeout: timeout
        )
    }

    public func complete(prefix: String, maxOutputTokens: Int) async throws -> String {
        let bounded = CloudPrompt.boundedPrefix(prefix)
        guard !bounded.isEmpty else {
            return ""
        }
        guard let key = apiKey(), !key.isEmpty else {
            throw CloudError(.auth)
        }
        let body = MessagesRequest(
            model: model,
            maxTokens: CloudPrompt.clampedMaxTokens(maxOutputTokens),
            temperature: 0,
            system: CloudPrompt.instructions,
            stopSequences: ["\n"],
            messages: [Message(role: "user", content: bounded)]
        )
        let request = try CloudTransport.jsonRequest(
            url: Self.endpoint,
            headers: [
                "x-api-key": key,
                "anthropic-version": Self.apiVersion,
            ],
            body: body,
            timeout: timeout
        )
        let data = try await CloudTransport.send(request, session: session, timeout: timeout)
        let response = try CloudTransport.decode(MessagesResponse.self, from: data)
        return CloudPrompt.singleLine(response.completionText)
    }
}

private struct MessagesRequest: Encodable {
    let model: String
    let maxTokens: Int
    let temperature: Double
    let system: String
    let stopSequences: [String]
    let messages: [Message]
}

private struct Message: Encodable {
    let role: String
    let content: String
}

private struct MessagesResponse: Decodable {
    let content: [ContentBlock]?

    struct ContentBlock: Decodable {
        let type: String?
        let text: String?
    }

    var completionText: String {
        (content ?? [])
            .filter { $0.type == "text" }
            .compactMap(\.text)
            .joined()
    }
}
