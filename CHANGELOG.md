# Changelog

All notable changes to Glide are recorded here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

The CLI is versioned by the `version` in `Cargo.toml` and by the `v*` tags that trigger the release workflow. The menu-bar app in `app/` is not released yet and has its own version line (see Unreleased).

## Versioning note

The releases below were tagged before this changelog existed. `v0.1.2` added a feature (Homebrew tap), so under SemVer it should have been `0.2.0`. `v0.1.3` is its fix release and should have been `0.2.1`. Those tags are already published, and the Homebrew formula points at `v0.1.3`, so they are kept as they are. The next CLI release follows SemVer from the published tags: `v0.2.0`.

| Tag | Date | Contents | Version under SemVer |
| --- | --- | --- | --- |
| `v0.1.0` | 2026-12-17 | First tagged release | `0.1.0` (correct) |
| `v0.1.1` | 2026-12-17 | Docs and cleanup only | `0.1.1` (correct) |
| `v0.1.2` | 2026-12-17 | New feature plus a fix | should be `0.2.0` (published as `0.1.2`) |
| `v0.1.3` | 2026-12-17 | Fixes only | should be `0.2.1` (published as `0.1.3`) |

## [Unreleased]

### Added

- CLI: `glide suggest` and `glide complete` commands with ranked completion (`53b4ce5`). This is a feature, so the next CLI release is `v0.2.0`.
- CLI: prediction protocol types and fixtures, with an evaluation script and predictive-typing plans and research notes. These are documentation and test material, not user-visible behavior.
- App: Glide menu-bar app in `app/`, a Swift package for system-wide ghost-text completion and autocorrect in any allowlisted text field:
  - `GlideCore`: suggestion state machine, context bounding, completion clamp, security and key policy, word-boundary classification, and candidate-list correction.
  - `GlideCloud`: OpenAI (`gpt-6-luna`) as the primary provider and Anthropic (`claude-haiku-5-5`) as the fallback, with a Keychain key store. Cloud is off by default.
  - `GlideAX`: focused-field reader and text inserter.
  - `GlideOverlay`: ghost-text renderer at the caret.
  - `GlideTap`: keyboard tap that never consumes word boundaries.
  - `GlideApp`: menu-bar app, settings, onboarding, and the allowed-apps list.
  - `GlideProbe`: diagnostics.
  - Scripts: `build-app.sh`, `notarize.sh` (not run), and `privacy-check.sh`, a grep-based guard against logging, disk writes, and network use outside `GlideCloud`.
  - Note: `app/Resources/Info.plist` has `CFBundleShortVersionString` 0.1.0. That is the app's own line, not the CLI's `v0.1.0`.

### Fixed

- App: focus is read from the frontmost application first. The system-wide query returns `kAXErrorCannotComplete` (-25204) on the tested macOS.
- App: the caret rect comes from the character before the caret, so ghost text appears on the caret's line instead of the top of the field.
- App: Chromium and Electron fields (for example Paradev) return no range bounds, so the caret is read from text-marker bounds instead.
- App: Accessibility writes are verified against the field's text before they are trusted. Paradev accepted the write without applying it, which left the misspelled word selected and let the next key overwrite it.

## [0.1.3] - 2026-12-17

### Fixed

- Live mode handles real-terminal responses and kitty keyboard keys (`82eeb96`).

### Changed

- Homebrew formula points at `v0.1.3` (`13212e0`).

## [0.1.2] - 2026-12-17

### Added

- Homebrew tap served from this repository, with install documentation (`bdd18f4`, `38474fd`).

### Fixed

- Live mode ignores terminal response sequences (`c335869`).

### Changed

- Documentation uses the `distillation-labs` organization and Homebrew names (`9329d40`, `1b18527`).

## [0.1.1] - 2026-12-17

### Changed

- README rewritten in plain language.
- Demo assets removed.
- Copyright holder set.

No CLI behavior changed.

## [0.1.0] - 2026-12-17

First tagged release. It contains the work from the project's start on 2026-03-10.

### Added

- `glide exec`: runs `codex`, `claude`, `gemini`, or any other program in a PTY, with spelling corrections applied at word boundaries.
- `glide check`: line-oriented correction protocol (`MESSAGE`, `APPLY`, `APPLY64`).
- Native macOS spelling backend (`NSSpellChecker`) with bounded candidate lists.
- Exact lookup for common coding-prompt typos, with capitalization preserved.
- Protected technical terms and identifiers that are never corrected.
- zsh integration and protocol tests.
- Release workflow: universal macOS binary, source tarball, and checksums.

### Before the first tag (2026-03-10 to 2026-03-11)

- Initial scaffold ("PromptFix V1"), macOS system spellchecker backend, and an interactive PTY prototype.
- README and demo material.

[Unreleased]: https://github.com/distillation-labs/glide/compare/v0.1.3...HEAD
[0.1.3]: https://github.com/distillation-labs/glide/compare/v0.1.2...v0.1.3
[0.1.2]: https://github.com/distillation-labs/glide/compare/v0.1.1...v0.1.2
[0.1.1]: https://github.com/distillation-labs/glide/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/distillation-labs/glide/tree/v0.1.0
