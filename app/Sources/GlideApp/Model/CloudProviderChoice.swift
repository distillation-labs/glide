import Foundation

/// The cloud provider the user prefers. The other provider is the fallback (SPEC section 6).
enum CloudProviderChoice: String, CaseIterable, Identifiable {
    case openAI = "openai"
    case anthropic = "anthropic"

    var id: String { rawValue }

    var displayName: String {
        switch self {
        case .openAI: return "OpenAI"
        case .anthropic: return "Anthropic"
        }
    }

    var fallback: CloudProviderChoice {
        switch self {
        case .openAI: return .anthropic
        case .anthropic: return .openAI
        }
    }
}
