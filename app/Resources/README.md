# GlideApp (shell workstream)

The menu bar app: status item, settings window, onboarding, and build, sign, and notarize scripts.
Scope and ownership come from SPEC sections 8 and 10.

## Layout

- `Sources/GlideApp/GlideMain.swift`: `@main` entry point. Accessory (menu bar only) activation policy.
- `Sources/GlideApp/AppDelegate.swift`: creates `AppController` with the current seams.
- `Sources/GlideApp/AppController.swift`: owns settings, windows, and the engine connection. Pushes
  `EngineConfiguration` on every settings change. Shows onboarding on first run and when Enable Glide turns on
  without permissions.
- `Sources/GlideApp/MenuBar/`: `StatusItemController`. Menu: Enable Glide, Cloud, Allowed Apps…, Settings…, Quit.
  The icon uses `sparkles` while cloud is active and `text.cursor` otherwise, and dims while Glide is off.
- `Sources/GlideApp/Settings/`: SwiftUI settings window (General, Allowed Apps, Cloud), cloud disclosure sheet,
  and API key fields.
- `Sources/GlideApp/Onboarding/`: permission steps for Accessibility and Input Monitoring. Live status, deep links
  to System Settings panes.
- `Sources/GlideApp/Model/`: `AppSettings` (UserDefaults), `AllowedApps` (bundle ID validation and normalization),
  `CloudDisclosure` (disclosure copy), `CloudProviderChoice`.
- `Sources/GlideApp/Engine/`: the seams to the feature modules. `GlideEngine` / `EngineConfiguration` and
  `APIKeyStoring`, each with an unwired placeholder.
- `Sources/GlideApp/Platform/PermissionStatus.swift`: AX and Input Monitoring trust checks and prompts.
- `Resources/Info.plist`: `LSUIElement`, bundle ID `app.glide.Glide`, macOS 13 minimum.
- `Resources/Glide.entitlements`: empty dict. No App Sandbox, and no network entitlement is needed.
- `scripts/build-app.sh`, `scripts/notarize.sh`, `scripts/privacy-check.sh`: see below.

## Public seams (for the wiring step)

```swift
@MainActor protocol GlideEngine: AnyObject {
    var isConnected: Bool { get }                       // false until backed by the feature modules
    func apply(_ configuration: EngineConfiguration)    // called on every settings change
}
struct EngineConfiguration: Equatable {
    var enabled: Bool; var autocorrect: Bool; var allowedBundleIDs: [String]
    var cloudEnabled: Bool; var primaryProvider: CloudProviderChoice
}
@MainActor protocol APIKeyStoring: AnyObject {
    var isAvailable: Bool { get }
    func hasKey(for: CloudProviderChoice) -> Bool
    func saveKey(_ key: String, for: CloudProviderChoice) throws
    func deleteKey(for: CloudProviderChoice) throws
}
```

`AppDelegate` currently passes `UnwiredEngine()` and `UnwiredKeyStore()`. The wiring step replaces only those two
arguments and adds the feature-module dependencies to the `GlideApp` target.

## Wiring TODO (do not start until core, cloud, and platform land)

1. Engine adapter: `FocusedTextReader` → `SuggestionController` (core), `KeyTap` (platform) → `KeyHandler`,
   `GhostRenderer` and `TextInserter` (platform). Gate every read on `EngineConfiguration.enabled`, the allowlist
   for the frontmost bundle ID, and the secure-field and secure-input checks. Set `isConnected` to true.
2. Cloud: build the `CompletionProvider` chain from `primaryProvider` (cloud module). Turn cloud off by
   `cloudEnabled` with no in-flight requests left behind.
3. Cloud activity indicator (SPEC 2, rule 9): the icon currently changes when cloud is enabled. Add an
   in-flight signal from the engine so the icon also reflects active requests.
4. API keys: back `APIKeyStoring` with the cloud module's Keychain store (service `app.glide.cloud`).
5. Replace `CloudDisclosure.maxContextBytes` (256) with the core constant so the disclosure and the code cannot drift.
6. Autocorrect: wire `EngineConfiguration.autocorrect` to `CorrectionPolicy`.
7. Permissions: if the platform module exposes a probe, use it in `PermissionStatus` instead of direct calls.

## Build, sign, notarize

```sh
app/scripts/build-app.sh                  # ad-hoc signed build/Glide.app (local testing only)
GLIDE_SIGN_IDENTITY="Developer ID Application: Name (TEAMID)" app/scripts/build-app.sh
GLIDE_UNIVERSAL=1 app/scripts/build-app.sh    # arm64 + x86_64 (full Xcode)
GLIDE_NOTARY_PROFILE=<profile> app/scripts/notarize.sh   # NOT run in this workstream
app/scripts/privacy-check.sh              # grep-based privacy guard over app/Sources
app/scripts/privacy-check.sh --self-test  # proves the guard catches planted violations
```

- `build-app.sh` builds the `GlideApp` product (it must be declared in `app/Package.swift` with that name) and
  copies it to `build/Glide.app/Contents/MacOS/Glide`. It applies `Info.plist`, the hardened runtime, and the
  entitlements. Ad-hoc builds change code identity on every rebuild, so Accessibility and Input Monitoring grants
  may need to be re-approved.
- `notarize.sh` refuses ad-hoc builds, checks that `notarytool` reports `Accepted`, then staples and verifies.
  It needs a keychain profile created beforehand with `xcrun notarytool store-credentials`. Credentials are never
  read from the repo.
- `privacy-check.sh` enforces SPEC section 2 by pattern: no logging or disk writes, network only in `GlideCloud`,
  no telemetry SDKs, no API key literals, AX value reads only with a secure-field check, GlideCore free of AppKit,
  and probe output limited to counts. It warns (does not fail) if platform code lacks `IsSecureEventInputEnabled`.

## Known gaps

- Nothing reads fields or suggests anything yet. The engine and key store are placeholders.
- No `GlideApp` test target. The shell logic (`AllowedApps`, `AppSettings`, `CloudDisclosure`) was checked with a
  throwaway harness during development. A test target needs a Package.swift entry (see the shell report).
- Accessibility and Input Monitoring have no Info.plist usage-string keys. The explanation lives in onboarding.
- Onboarding copy is generic about System Settings. macOS 27.3 splits Accessibility into separate switches
  (SPEC section 13). Test the real prompts before release.
- The cloud disclosure retention text (`CloudDisclosure.retentionSummary`) must be reviewed against each
  provider's current API data policy before release.
- Provider model IDs and pricing are not the shell's concern; see SPEC section 13.
- No app icon is bundled. The menu bar uses SF Symbols.
