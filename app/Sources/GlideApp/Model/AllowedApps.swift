import Foundation

/// Normalization for the per-app allowlist (SPEC section 2, rule 2).
///
/// Entries are bundle identifiers only. They are trimmed, validated, deduplicated case-insensitively,
/// and sorted so the list reads the same on every launch.
enum AllowedApps {
    private static let allowedScalars = Set(
        "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789.-_"
    )

    static func normalized(_ bundleIDs: [String]) -> [String] {
        var seen = Set<String>()
        var result: [String] = []
        for raw in bundleIDs {
            let id = raw.trimmingCharacters(in: .whitespacesAndNewlines)
            guard isValidBundleID(id), seen.insert(id.lowercased()).inserted else { continue }
            result.append(id)
        }
        return result.sorted { $0.lowercased() < $1.lowercased() }
    }

    static func isValidBundleID(_ id: String) -> Bool {
        guard !id.isEmpty, id.count <= 255, id.contains(".") else { return false }
        guard !id.hasPrefix("."), !id.hasSuffix(".") else { return false }
        return id.allSatisfy { allowedScalars.contains($0) }
    }
}
