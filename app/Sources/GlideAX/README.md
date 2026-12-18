# GlideAX

Accessibility-backed reader, caret geometry, text inserter, and permission status for Glide.
Depends on `GlideCore`, AppKit, and ApplicationServices. Not unit-tested in CI (see `app/QA.md`).

## Public API

- `FocusedElementReader: FocusedTextReader`
  - `init(isAllowed: @Sendable (String) -> Bool = { _ in false })`. The closure receives the focused app's bundle ID.
    Return true only when Glide is enabled and the app is allowlisted. The default denies everything.
  - `snapshot() -> FieldSnapshot?`. Order: secure input off, focused app is not Glide and is allowed, then
    secure-field check, then `AXValue` read. Secure fields return `isSecure: true`, an empty prefix, and a nil caret rect.
    The value is never read for them. Returns nil when nothing may be read.
  - The prefix is the last <= 256 UTF-8 bytes before the caret, cut on a character boundary.
  - `caretRect` is in AppKit global coordinates (bottom-left origin of the primary display). nil when the app
    reports no bounds or a zero-height rect.
- `AccessibilityTextInserter: TextInserter`
  - `insert(_:replacingLast:)`. `count` is in UTF-16 code units before the caret, which equals characters for ASCII words.
  - `insertReportingPath(_:replacingLast:) -> InsertionPath?` reports `.accessibility` or `.keystrokes`, or nil on failure.
  - Refuses secure fields and secure input. Uses the AX selected-text write first. Falls back to Unicode key events
    (backspaces, then text) only when the AX write returns an error.
- `FocusInspector.inspect() -> FocusInspection?`. Diagnostics for GlideProbe. Ignores the allowlist, so it is for explicit user commands only.
- `AccessibilityPermission.isTrusted` and `.isSecureInputEnabled`. Read-only. Never prompts.

## Known gaps

- The keystroke fallback can race with a focus change. There is no re-check between the secure check and the key posts.
- An app that accepts the AX write but applies it late or not at all is reported as `.accessibility` and is not verified.
- Chromium and Electron expose AX text inconsistently. Per-app results must come from QA, and coverage is not promised.
- The prefix window helper is private to this target. Core may want its own copy for tests, which would duplicate the logic.
- macOS 27.3 splits Accessibility prompts. This target only checks status; the prompt flow belongs to the shell.
