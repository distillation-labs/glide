# GlideTap

Session-wide keyDown tap that consumes only the keys its handler asks for.
Depends on `GlideCore` and CoreGraphics. Not unit-tested in CI (see `app/QA.md`).

## Public API

- `KeyTap(handler: KeyHandler)`
  - `start() throws`. Installs a `.cgSessionEventTap` with `.headInsertEventTap` and `.defaultTap`, for keyDown only,
    on a dedicated run-loop thread. Throws `KeyTapError.creationFailed` when Input Monitoring or Accessibility is missing,
    and `.alreadyRunning` on a second start.
  - `stop()`. Disables the tap and ends the thread. Call it to release the thread's reference to the tap.
  - Re-enables the tap after `tapDisabledByTimeout`.
  - Consumes a key (returns nil) only when the handler returns `.consume` for a `.tab` or `.other` key. A
    `.wordBoundary` key is always returned unchanged, even if the handler asks to consume it.
  - Every other event is returned unchanged.
- `KeyTap.classify(_:)` maps the event through `KeyClassifier` (GlideCore): keycode and modifiers, and for punctuation
  the text the key produces under the active layout.
- `InputMonitoringPermission.isGranted`. Read-only. Never prompts.

## Decisions

- Shift-Tab, Option-Tab, Command-Tab, and Control-Tab are classified `.other`, not `.tab`. Only plain Tab can accept a
  suggestion. The spec says "keycode 48 maps to `.tab`" with no modifier rule. This is a conservative deviation to confirm.
- Space, Return, keypad Enter, and ASCII punctuation are `.wordBoundary`. Punctuation is recognized from the produced
  text, not from the key code, because punctuation key codes change with the keyboard layout.
- The handler runs on the tap thread and must be thread-safe and fast.
- `tapDisabledByUserInput` is not re-enabled automatically. It happens during secure input, and the app suspends then anyway.

## Known gaps

- Inserter keystrokes from GlideAX also pass through this tap as `.other`. That is harmless: they dismiss the suggestion.
- A tap that is disabled by user input stays disabled until restarted.
- Dead-key composition is not checked against a real keyboard. The produced text for a dead key may classify as a boundary.
- The tap sees every key system-wide while it runs. It does not store or log keys. It is installed only while Glide is enabled.
