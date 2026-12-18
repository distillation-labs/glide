# GlideApp (shell workstream)

The menu bar app and the wiring that connects every feature module. It owns the status item, settings window,
onboarding, the engine adapter, and the build, sign, and notarize scripts. Scope comes from SPEC sections 2, 8, and 10.

## Layout

- `Sources/GlideApp/GlideMain.swift`: `@main` entry point. Accessory (menu bar only) activation policy.
- `Sources/GlideApp/AppDelegate.swift`: creates `AppController` with `GlideEngineAdapter` and `KeychainKeyStore`.
- `Sources/GlideApp/AppController.swift`: owns settings, windows, and the engine connection. Pushes
  `EngineConfiguration` on every settings change and on every permission change. Shows onboarding on first run and
  when Enable Glide turns on without permissions.
- `Sources/GlideApp/Engine/`: the wiring.
  - `GlideEngineAdapter.swift`: the main-actor adapter. Connects `FocusedElementReader`, `SuggestionController`,
    `CaretGhostRenderer`, `KeyTap`, `AccessibilityTextInserter`, and the spellchecker. Owns the key tap, the app-switch
    and click observers, and the accept and autocorrect paths.
  - `EngineGate.swift`: thread-safe gate. Answers every "may Glide do this now?" question from the policy and live
    secure input.
  - `EngineKeyRouter.swift`: runs on the tap thread. Decides consume or pass-through and posts work to the main actor
    through `EngineEventSink`.
  - `EngineRules.swift`: pure decisions (same-field check, boundary character, autocorrect edit). No AppKit.
  - `CloudCompletionChain.swift`: the tier-1 provider. OpenAI and Anthropic in the user's order, behind the cloud gate.
    `CloudRequestTracker` and `CloudActivityMonitor` drive the in-flight indicator.
  - `APIKeyStore.swift`: `APIKeyStoring` and `KeychainKeyStore`, which delegates to GlideCloud (service `app.glide.cloud`).
  - `GlideEngine.swift`: the `GlideEngine` seam and `EngineConfiguration`.
- `Sources/GlideApp/MenuBar/`: `StatusItemController`. Menu: Enable Glide, Cloud, Allowed Apps…, Settings…, Quit.
  The icon is `text.cursor` when cloud is off, `sparkles` while cloud is on, and `cloud.fill` while a cloud request is in
  flight. It dims while Glide is off.
- `Sources/GlideApp/Settings/`: SwiftUI settings window (General, Allowed Apps, Cloud), cloud disclosure sheet,
  and API key fields.
- `Sources/GlideApp/Onboarding/`: permission steps for Accessibility and Input Monitoring. Live status, deep links
  to System Settings panes.
- `Sources/GlideApp/Model/`: `AppSettings` (UserDefaults), `AllowedApps` (bundle ID validation and normalization),
  `CloudDisclosure` (disclosure copy, with the byte bound from GlideCore), `CloudProviderChoice`.
- `Sources/GlideApp/Platform/PermissionStatus.swift`: permission checks from GlideAX and GlideTap. Prompts stay here.
- `Resources/Info.plist`: `LSUIElement`, bundle ID `app.glide.Glide`, macOS 13 minimum.
- `Resources/Glide.entitlements`: empty dict. No App Sandbox, and no network entitlement is needed.
- `scripts/build-app.sh`, `scripts/notarize.sh`, `scripts/privacy-check.sh`: see below.

## Engine behavior (SPEC sections 2, 7, 8)

- **Nothing is read** unless Glide is enabled, secure input is off, and the frontmost app is allowlisted. Those checks
  run before any Accessibility call. The reader then asks `SecurityPolicy.mayRead` before it reads a value.
- **Secure fields** return no snapshot, so no value is read and nothing is suggested.
- **Cloud** is used only when cloud is on, the field last read is allowlisted, and the field is not secure. The gate is
  checked by the controller and again when each request is sent.
- **Tab** is consumed only while a suggestion is visible. The accept path re-reads the field and inserts only if its
  text still matches the text the suggestion was made for.
- **Word boundaries** (Space, Return, punctuation) always pass through. Autocorrect runs after the boundary is in the
  field, re-reads the word, validates the correction in GlideCore, and inserts on the main thread.
- **Key tap** runs only while Glide is enabled and both permissions are granted. It is kept until stop.
- **Kill switch**: Enable Glide off stops the tap, clears the suggestion, and removes the observers.

## Public seams

```swift
@MainActor protocol GlideEngine: AnyObject {
    var isConnected: Bool { get }                       // true for GlideEngineAdapter
    var cloudActivity: CloudActivityMonitor { get }     // in-flight cloud requests, for the status item
    func apply(_ configuration: EngineConfiguration)    // called on every settings or permission change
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

`GlideEngineAdapter` takes its platform seams as parameters (reader factory, inserter, renderer, spellchecker,
permission and focus probes, scheduler, cloud providers). The tests use fakes for all of them.

## Build, sign, notarize

```sh
app/scripts/build-app.sh                  # ad-hoc signed build/Glide.app (local testing only)
GLIDE_SIGN_IDENTITY="Developer ID Application: Name (TEAMID)" app/scripts/build-app.sh
GLIDE_UNIVERSAL=1 app/scripts/build-app.sh    # arm64 + x86_64 (full Xcode)
GLIDE_NOTARY_PROFILE=<profile> app/scripts/notarize.sh   # NOT run in this workstream
app/scripts/privacy-check.sh              # grep-based privacy guard over app/Sources
app/scripts/privacy-check.sh --self-test  # proves the guard catches planted violations
```

- `build-app.sh` builds the `GlideApp` product and copies it to `build/Glide.app/Contents/MacOS/Glide`. It copies the
  SwiftPM resource bundle (`Glide_GlideCore.bundle`, which holds the tier-0 table) into `Contents/Resources`, applies
  `Info.plist`, the hardened runtime, and the entitlements. Ad-hoc builds change code identity on every rebuild, so
  Accessibility and Input Monitoring grants may need to be re-approved.
- `notarize.sh` refuses ad-hoc builds, checks that `notarytool` reports `Accepted`, then staples and verifies.
  It needs a keychain profile created beforehand with `xcrun notarytool store-credentials`. Credentials are never
  read from the repo.
- `privacy-check.sh` enforces SPEC section 2 by pattern. It checks:
  - no logging, including `Swift.print`, and no disk or stream writes in shipping code;
  - network only in `GlideCloud`, and no telemetry SDKs;
  - no API key literals (a key must start a token, so `disk-based` does not match);
  - text-bearing AX attributes (`AXValue` and the selected-text attributes) only in files that also check secure fields;
  - GlideCore free of AppKit;
  - probe output limited to counts.
  It warns, and does not fail, if platform code lacks `IsSecureEventInputEnabled`.

## Tests

`swift test --filter GlideAppTests` covers the gate, the pure rules, and the adapter with fakes: gating decisions,
accepting only while a suggestion is visible, dropping stale field and cloud results, and word-boundary autocorrect.
Platform behavior (real AX, real key tap, real overlay) is not tested in CI. See `app/QA.md`.

## Known gaps

- **Tab can be lost.** If the field changes between the suggestion and Tab, the accept path inserts nothing, but Tab is
  already consumed. A click or app switch clears the suggestion, which narrows the window. It does not close it.
- **Reads per key.** Each key in an allowlisted app triggers a field read after 30 ms. Some apps respond slowly to
  Accessibility calls, and typing may lag there.
- **Keychain reads per cloud request.** GlideCloud reads the key on every call. Ad-hoc or re-signed builds may prompt for
  Keychain access. Not verified on a signed build.
- **Permission changes.** A permission granted while Glide runs starts the tap on the next permission event. Some macOS
  versions may need a relaunch before the tap is created. Not verified.
- **macOS 27.3 Accessibility split.** Onboarding describes System Settings generically. Test the real prompts before release (SPEC section 13).
- **Cloud disclosure retention text** (`CloudDisclosure.retentionSummary`) must be reviewed against each provider's
  current API data policy before release.
- **Provider model IDs and pricing** are unverified (SPEC section 13).
- **Accessibility and Input Monitoring have no Info.plist usage-string keys.** The explanation lives in onboarding.
- **No app icon** is bundled. The menu bar uses SF Symbols.
- **`hasKey` reads the stored key** to answer a yes/no question. The value is discarded at once and never logged.
- **Privacy guard is a heuristic.** The AX rule checks that a file mentions a secure-field identifier, not that the check runs
  before the read. Platform code is also reviewed by hand (see the report).
