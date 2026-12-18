//! Ordered provider chain. Falls back only on auth failures and 5xx errors, never on other failures.

import GlideCore

public struct FallbackCompletionProvider: CompletionProvider {
    public let providers: [any CompletionProvider]

    /// Returns nil when `providers` is empty.
    public init?(providers: [any CompletionProvider]) {
        guard !providers.isEmpty else {
            return nil
        }
        self.providers = providers
    }

    public var id: String {
        providers.map(\.id).joined(separator: ">")
    }

    public func complete(prefix: String, maxOutputTokens: Int) async throws -> String {
        for provider in providers.dropLast() {
            do {
                return try await provider.complete(prefix: prefix, maxOutputTokens: maxOutputTokens)
            } catch let error as CloudError where error.permitsFallback {
                continue
            }
        }
        guard let last = providers.last else {
            return ""
        }
        return try await last.complete(prefix: prefix, maxOutputTokens: maxOutputTokens)
    }
}
