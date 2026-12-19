//! OpenAI tier-1 completion provider, backed by the Responses API.

import Foundation
import GlideCore

public enum OpenAIModel {
    /// UNVERIFIED model id from research. Confirm against OpenAI's model list before release.
    public static let `default` = "gpt-6-luna"
}

public struct OpenAIProvider: CompletionProvider {
    public let id = "openai"

    private static let endpoint = URL(string: "https://api.openai.com/v1/responses")!

    private let model: String
    private let session: URLSession
    private let timeout: TimeInterval
    private let apiKey: @Sendable () -> String?

    /// Reads the key on every call so that Keychain changes apply immediately and no copy is kept in memory.
    public init(
        apiKey: @escaping @Sendable () -> String?,
        model: String = OpenAIModel.default,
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
        model: String = OpenAIModel.default,
        session: URLSession = CloudTransport.makeSession(),
        timeout: TimeInterval = CloudTransport.completionTimeout
    ) {
        self.init(
            apiKey: { keyStore.apiKey(for: .openAI) },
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
        let body = ResponsesRequest(
            model: model,
            input: bounded,
            instructions: CloudPrompt.instructions,
            store: false,
            temperature: 0,
            maxOutputTokens: CloudPrompt.clampedMaxTokens(maxOutputTokens)
        )
        let request = try CloudTransport.jsonRequest(
            url: Self.endpoint,
            headers: ["Authorization": "Bearer \(key)"],
            body: body,
            timeout: timeout
        )
        let data = try await CloudTransport.send(request, session: session, timeout: timeout)
        let response = try CloudTransport.decode(ResponsesResponse.self, from: data)
        return CloudPrompt.singleLine(response.completionText)
    }
}

private struct ResponsesRequest: Encodable {
    let model: String
    let input: String
    let instructions: String
    let store: Bool
    let temperature: Double
    let maxOutputTokens: Int
}

private struct ResponsesResponse: Decodable {
    let outputText: String?
    let output: [OutputItem]?

    struct OutputItem: Decodable {
        let content: [ContentPart]?
    }

    struct ContentPart: Decodable {
        let type: String?
        let text: String?
    }

    var completionText: String {
        if let outputText {
            return outputText
        }
        return (output ?? [])
            .flatMap { $0.content ?? [] }
            .filter { $0.type == "output_text" }
            .compactMap(\.text)
            .joined()
    }
}
