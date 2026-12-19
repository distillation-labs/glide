# GlideAX

Accessibility-backed reader, caret geometry, text inserter, spellchecker candidates, and permission status for Glide.
Depends on `GlideCore`, AppKit, and ApplicationServices. Not unit-tested in CI (see `app/QA.md`).

## Public API

- `FocusedElementReader: FocusedTextReader`
  - `init(mayRead:)`. The gate receives `(bundleID, role, subrole)` and returns true only when the value may be read.
    The engine passes `SecurityPolicy.mayRead` under the current settings. The gate runs after the element's role
    and subrole are read, and before `AXValue`, `AXSelectedTextRange`, or any bounds query.
  - `init(isAllowed:)`. Convenience for allowlist-only callers. It adds the secure-field check to the allowlist.
    The default denies everything.
  - `snapshot() -> FieldSnapshot?`. Order: secure input off, focused element and its app found (Glide itself is
    excluded), gate, then the selection and value read. Returns nil when nothing may be read. That includes every
    secure field, so a secure field never produces a snapshot and its value is never read.
  - Returns nil when there is a selection (non-zero length). Suggesting or inserting over a selection would replace it.
  - The prefix is the last <= 256 UTF-8 bytes before the caret, cut on a character boundary.
  - `caretRect` is in AppKit global coordinates (bottom-left origin of the primary display). nil when the app
    reports no bounds or a zero-height rect.
- `AccessibilityTextInserter: TextInserter`
  - `insert(_:replacingLast:)`. `count` is in UTF-16 code units before the caret, which equals characters for ASCII words.
  - `insertReportingPath(_:replacingLast:) -> InsertionPath?` reports `.accessibility` or `.keystrokes`, or nil on failure.
  - Refuses secure fields and secure input. Uses the AX selected-text write first. Falls back to Unicode key events
    (backspaces, then text) only when the AX write returns an error.
- `SpellingSuggestionSource` (`NSSpellChecker`). `candidates(for:) -> [String]`.
  - Returns nothing unless the spellchecker reports the whole word as misspelled, so a correct word is never proposed.
  - Returns at most `CorrectionPolicy.maximumCandidates` (16) ASCII guesses, in the spellchecker's order.
  - Validation is in GlideCore (`CorrectionPolicy.plan(prefix:candidates:)`). Main thread only.
- `FocusInspector.inspect() -> FocusInspection?`. Diagnostics for GlideProbe. Ignores the allowlist, so it is for explicit user commands only.
- `AccessibilityPermission.isTrusted` and `.isSecureInputEnabled`. Read-only. Never prompts.

## Known gaps

- The keystroke fallback can race with a focus change. There is no re-check between the secure check and the key posts.
- An app that accepts the AX write but applies it late or not at all is reported as `.accessibility` and is not verified.
- Chromium and Electron expose AX text inconsistently. Per-app results must come from QA, and coverage is not promised.
- The prefix window helper is private to this target. Core may want its own copy for tests, which would duplicate the logic.
- macOS 27.3 splits Accessibility prompts. This target only checks status; the prompt flow belongs to the shell.
- Reads happen on every key in an allowlisted app and on each focus change, so an app with slow AX responses may lag.
