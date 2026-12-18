import Foundation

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
    case unavailable

    var errorDescription: String? {
        switch self {
        case .unavailable: return "Key storage is not connected in this build."
        }
    }
}

/// Placeholder store used until the cloud module is wired in. It holds nothing.
@MainActor
final class UnwiredKeyStore: APIKeyStoring {
    // TODO(wiring): replace with the cloud module's Keychain-backed store.
    var isAvailable: Bool { false }

    func hasKey(for provider: CloudProviderChoice) -> Bool { false }

    func saveKey(_ key: String, for provider: CloudProviderChoice) throws {
        throw APIKeyStoreError.unavailable
    }

    func deleteKey(for provider: CloudProviderChoice) throws {
        throw APIKeyStoreError.unavailable
    }
}
