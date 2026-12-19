# GlideOverlay

Ghost-text renderer for Glide.
Depends on `GlideCore` and AppKit. Not unit-tested in CI (see `app/QA.md`).

## Public API

- `CaretGhostRenderer: GhostRenderer`
  - `init()`.
  - `show(_:at:)`. Draws muted text just right of `rect.maxX`, vertically centered on the caret. The font size is
    derived from the caret height. A nil rect or empty text hides the panel; the position is never guessed.
  - `hide()`.
  - Any thread may call these. Work runs on the main queue in call order.
  - The panel is a borderless, non-activating `NSPanel` at `.floating` level. It ignores mouse events, cannot become key or main,
    and does not change focus.

## Known gaps

- The font is the system font sized from the caret height. It does not match the field's real font.
- Position is `caretRect` from `FocusedElementReader`, in AppKit global coordinates. The caller must pass rects in that space.
- Multi-display and fullscreen placement are untested.
