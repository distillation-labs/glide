//! API key storage. Keys live only in the Keychain: never in files, environment variables, logs, or source.

import Foundation
import Security

public enum CloudKeyAccount: String, Sendable, CaseIterable {
    case openAI = "openai"
    case anthropic = "anthropic"
}

public protocol APIKeyStore: Sendable {
    func apiKey(for account: CloudKeyAccount) -> String?
    /// An empty key removes the stored key.
    func setAPIKey(_ key: String, for account: CloudKeyAccount) throws
    func removeAPIKey(for account: CloudKeyAccount) throws
}

/// Carries only the Security framework status code, never key material.
public struct KeychainError: Error, Equatable, Sendable {
    public let status: OSStatus
}

public struct KeychainAPIKeyStore: APIKeyStore {
    public static let defaultService = "app.glide.cloud"

    private let service: String

    public init(service: String = KeychainAPIKeyStore.defaultService) {
        self.service = service
    }

    public func apiKey(for account: CloudKeyAccount) -> String? {
        var query = baseQuery(for: account)
        query[kSecReturnData as String] = true
        query[kSecMatchLimit as String] = kSecMatchLimitOne
        var result: CFTypeRef?
        guard SecItemCopyMatching(query as CFDictionary, &result) == errSecSuccess,
              let data = result as? Data,
              let key = String(data: data, encoding: .utf8),
              !key.isEmpty
        else {
            return nil
        }
        return key
    }

    public func setAPIKey(_ key: String, for account: CloudKeyAccount) throws {
        try removeAPIKey(for: account)
        guard !key.isEmpty else {
            return
        }
        var item = baseQuery(for: account)
        item[kSecValueData as String] = Data(key.utf8)
        item[kSecAttrAccessible as String] = kSecAttrAccessibleWhenUnlockedThisDeviceOnly
        let status = SecItemAdd(item as CFDictionary, nil)
        guard status == errSecSuccess else {
            throw KeychainError(status: status)
        }
    }

    public func removeAPIKey(for account: CloudKeyAccount) throws {
        let status = SecItemDelete(baseQuery(for: account) as CFDictionary)
        guard status == errSecSuccess || status == errSecItemNotFound else {
            throw KeychainError(status: status)
        }
    }

    private func baseQuery(for account: CloudKeyAccount) -> [String: Any] {
        [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account.rawValue,
        ]
    }
}
