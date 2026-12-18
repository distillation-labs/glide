import Foundation
import GlideCore

/// The text shown before cloud completions are turned on (SPEC section 2, rule 4).
///
/// It states which apps, which text, which provider, and what retention applies. Keep every
/// claim here in step with the cloud module's behavior.
struct CloudDisclosure: Equatable {
    /// Upper bound on the text sent per request. The core bound, so the disclosure and the code cannot drift.
    static let maxContextBytes = ContextBounder.maxPrefixBytes

    let apps: [String]
    let primary: CloudProviderChoice

    var appsSummary: String {
        apps.isEmpty
            ? "No apps are allowed yet, so nothing is sent until you add one."
            : apps.joined(separator: ", ")
    }

    var textSummary: String {
        "Up to \(Self.maxContextBytes) bytes of text immediately before the cursor, only in the apps above. "
            + "Text after the cursor is never sent. Secure fields are never read."
    }

    var providerSummary: String {
        "\(primary.displayName) first. \(primary.fallback.displayName) is used only if \(primary.displayName) "
            + "fails with an authentication or server error."
    }

    var retentionSummary: String {
        "Glide keeps no copy of this text and never writes it to disk or to logs. "
            + "Requests to OpenAI set store to false. Each provider retains API data under its own API data policy."
    }
}
