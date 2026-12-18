import Foundation
import GlideCloud

/// Seam for Keychain-backed API keys.
///
/// The cloud module owns the Keychain item (service `app.glide.cloud`). The shell keeps no copy of a key:
/// a draft lives only in its secure field until it is saved, and errors never include the key.
@MainActor
protocol APIKeyStoring: AnyObject {
    var isAvailable: Bool { get }

    func hasKey(for provider: CloudProviderChoice) -> Bool
    func saveKey(_ key: String, for provider: CloudProviderChoice) throws
    func deleteKey(for provider: CloudProviderChoice) throws
}

enum APIKeyStoreError: Error, LocalizedError {
    case keychain(OSStatus)

    var errorDescription: String? {
        switch self {
        case .keychain(let status): return "Keychain error \(status)."
        }
    }
}

extension CloudProviderChoice {
    var keyAccount: CloudKeyAccount {
        switch self {
        case .openAI: return .openAI
        case .anthropic: return .anthropic
        }
    }
}

/// Settings-window view of the Keychain-backed keys. Delegates to GlideCloud's store (service `app.glide.cloud`).
/// Keys are never copied into shell state, and errors carry only the Security status code.
@MainActor
final class KeychainKeyStore: APIKeyStoring {
    private let store: KeychainAPIKeyStore

    init(store: KeychainAPIKeyStore = KeychainAPIKeyStore()) {
        self.store = store
    }

    var isAvailable: Bool { true }

    func hasKey(for provider: CloudProviderChoice) -> Bool {
        store.apiKey(for: provider.keyAccount) != nil
    }

    func saveKey(_ key: String, for provider: CloudProviderChoice) throws {
        do {
            try store.setAPIKey(key, for: provider.keyAccount)
        } catch let error as KeychainError {
            throw APIKeyStoreError.keychain(error.status)
        }
    }

    func deleteKey(for provider: CloudProviderChoice) throws {
        do {
            try store.removeAPIKey(for: provider.keyAccount)
        } catch let error as KeychainError {
            throw APIKeyStoreError.keychain(error.status)
        }
    }
}
