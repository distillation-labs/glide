# Changelog

All notable changes to Glide are recorded here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

Glide has two products with separate version lines:

- **CLI** (`glide`, this repository's Rust binary): versioned by `Cargo.toml` and released with `v*` tags. The release workflow runs on each tag.
- **App** (`app/`, the macOS menu-bar app): not released yet. It will use its own `app-v*` tags.

## Versioning note

The first four releases were tagged before this changelog existed. Under SemVer, two of them were numbered incorrectly:

- `v0.1.2` added a feature (the Homebrew tap), so it should have been `0.2.0`.
- `v0.1.3` is its fix release, so it should have been `0.2.1`.

Those tags are published, and the Homebrew formula points at `v0.1.3`, so they stay as they are. Numbering resumes from the published tags, and the next CLI release is `v0.2.0`.

| Tag | Released | Change type | Version under SemVer |
| --- | --- | --- | --- |
| `v0.1.0` | 2026-12-17 | First tagged release | `0.1.0` (correct) |
| `v0.1.1` | 2026-12-17 | Docs and cleanup | `0.1.1` (correct) |
| `v0.1.2` | 2026-12-17 | Feature and fix | should be `0.2.0` |
| `v0.1.3` | 2026-12-17 | Fixes | should be `0.2.1` |

## [Unreleased]

### Added

- CLI: `glide suggest` and `glide complete` commands with ranked completion, plus expanded benchmarks (PR [#3](https://github.com/distillation-labs/glide/pull/3), commit `53b4ce5`). This is a feature, so the next CLI release is `v0.2.0`.
- CLI: prediction protocol types, fixture manifest, and an evaluation script for predictive typing (`scripts/evaluate-predictive-fixtures.py`, `tests/fixtures/predictive/`).
- CLI: predictive-typing plans and research notes under `docs/`, `reports/`, and `research_notes/`. These are documentation, not user-visible behavior.
- App: the Glide menu-bar app in `app/` (PR [#4](https://github.com/distillation-labs/glide/pull/4)). It provides system-wide ghost-text completion and autocorrect in allowlisted text fields.
  - `GlideCore`: suggestion state machine, context bounding, key policy, word-boundary correction, and candidate-list correction.
  - `GlideCloud`: OpenAI (`gpt-6-luna`) primary and Anthropic (`claude-haiku-5-5`) fallback, with a Keychain key store. Cloud is off by default.
  - `GlideAX`: focused-field reader and text inserter.
  - `GlideOverlay`: ghost-text renderer at the caret.
  - `GlideTap`: keyboard tap that never consumes word boundaries.
  - `GlideApp`: menu-bar app, settings, onboarding, and the allowed-apps list. The default allowlist is TextEdit only.
  - `GlideProbe`: diagnostics.
  - Scripts: `build-app.sh`, `notarize.sh` (not run), and `privacy-check.sh`, a grep-based guard against logging, disk writes, and network calls outside `GlideCloud`.

### Fixed

- App: focus is read from the frontmost application first. The system-wide focused-element query returns `kAXErrorCannotComplete` (-25204) on the tested macOS (PR [#5](https://github.com/distillation-labs/glide/pull/5), commit `543dce5`).
- App: the caret rect comes from the character before the caret, so ghost text appears on the caret's line instead of the top of the field (`aaad0fa`).
- App: Chromium and Electron fields (for example Paradev) return no range bounds, so the caret is read from text-marker bounds (`6df5b2d`).
- App: Accessibility writes are verified against the field's text before they are trusted. Paradev accepted a write without applying it, which left the misspelled word selected so the next key overwrote it (`6547480`).

## [0.1.3] - 2026-12-17

### Fixed

- Live mode handles real-terminal responses and kitty keyboard keys (`82eeb96`).

### Changed

- Homebrew formula updated to point at `v0.1.3` (`13212e0`).

## [0.1.2] - 2026-12-17

### Added

- Homebrew tap served from this repository, so `brew` installs from the Glide repo itself (`bdd18f4`).
- Homebrew install and releasing documentation (`38474fd`).

### Fixed

- Live mode ignores terminal response sequences (`c335869`).

### Changed

- Homebrew documentation uses the `distillation-labs` organization and tap names (`9329d40`, `1b18527`).

## [0.1.1] - 2026-12-17

### Changed

- README rewritten in plain language (`6de0619`).
- Demo assets removed (`2173f59`).
- Copyright holder set (`a087eb8`).

No CLI behavior changed in this release.

## [0.1.0] - 2026-12-17

First tagged release of the CLI. It packages the work from the project's first commit on 2026-03-10 through 2026-12-17.

### Added

- `glide exec`: runs `codex`, `claude`, `gemini`, or any other program in a PTY, with spelling corrections applied at word boundaries (`fd6828a`).
- `glide check`: line-oriented correction protocol (`MESSAGE`, `APPLY`, `APPLY64`).
- Native macOS spelling backend (`NSSpellChecker`), queried one word at a time with bounded candidate lists (`a5ea3da`, `13cddb7`).
- Exact lookup for common coding-prompt typos, with capitalization preserved (`fd6828a`).
- Protected technical terms and identifiers that are never corrected (`cec0fbc`).
- zsh integration and protocol tests.
- Release workflow: universal macOS binary, source tarball, and SHA-256 checksums (`bce3280`).
- Homebrew install instructions (`7c14d22`).
- Autoresearch harness for spelling benchmarks, merged as PR [#2](https://github.com/distillation-labs/glide/pull/2).

### Before the first tag (2026-03-10 to 2026-03-11)

- Initial scaffold ("PromptFix V1"), the macOS system spellchecker backend, and an interactive AI CLI PTY prototype (`497204d`, `d5d3b0b`, `adb76d7`).
- README, hero image, and demo video (`34d71f4` through `513b947`).

[Unreleased]: https://github.com/distillation-labs/glide/compare/v0.1.3...HEAD
[0.1.3]: https://github.com/distillation-labs/glide/compare/v0.1.2...v0.1.3
[0.1.2]: https://github.com/distillation-labs/glide/compare/v0.1.1...v0.1.2
[0.1.1]: https://github.com/distillation-labs/glide/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/distillation-labs/glide/tree/v0.1.0
