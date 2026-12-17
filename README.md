<p align="center">
  <img src="./assets/readme-hero.svg" alt="Glide, spelling corrections for terminal AI prompts on macOS" width="980" />
</p>

<p align="center">
  <a href="#build-and-run"><img alt="Rust" src="https://img.shields.io/badge/built%20with-Rust-111111?style=for-the-badge&logo=rust&logoColor=white"></a>
  <a href="#current-scope"><img alt="Platform" src="https://img.shields.io/badge/platform-macOS-1f6feb?style=for-the-badge&logo=apple&logoColor=white"></a>
  <a href="./LICENSE"><img alt="License" src="https://img.shields.io/badge/license-MIT-0f172a?style=for-the-badge"></a>
</p>

<h1 align="center">Glide</h1>

<p align="center">
  Local spelling corrections for terminal AI prompts on macOS.
</p>

<p align="center">
  <a href="./assets/Demo.mp4"><strong>Watch the demo</strong></a>
</p>

## What Glide Is

Glide is one local macOS command-line application. Its live mode runs a local terminal CLI or coding harness in a pseudo-terminal (PTY) and can replace an eligible word with a native spelling suggestion when you type `Space`. Glide is not a daemon, hosted service, or public Rust library.

## Demo

[![Glide demo preview](./assets/demo-preview.gif)](./assets/Demo.mp4)

[Open the demo video](./assets/Demo.mp4)

## Installation

Glide is macOS only, because its suggestions come from the macOS spell checker.

Install the latest release with Homebrew:

```bash
brew install jassskalkat/glide/glide
```

Then start a tool through Glide, for example `glide exec opencode` or `glide exec copilot`. Update later with `brew upgrade glide`. To build from source instead, follow [Build and Run](#build-and-run) below.

## Live PTY Mode

Build Glide, then launch any terminal CLI or coding harness through it:

```bash
cargo build --release
./target/release/glide exec codex
./target/release/glide exec claude
./target/release/glide exec gemini
./target/release/glide exec opencode
./target/release/glide exec grok
./target/release/glide exec pi
```

The program can be a command on `PATH` or an executable path, followed by any arguments it accepts. Glide forwards input and output through a local PTY. When you type `Space`, it checks the current word being tracked and, if the word passes the candidate filter and macOS provides an acceptable suggestion, replaces it before forwarding the space.

### Correction behavior and limits

- A bounded, exact lookup corrects common coding-prompt typos before native lookup, including fast typo candidates that may be missing from the system dictionary. Other native candidates use the first proposed correction returned by macOS `NSSpellChecker`, rather than requesting a guesses array. Glide accepts a proposal only when its deterministic Damerau–Levenshtein distance is one or two edits and its capitalization style matches; it does not rank alternative proposals or check meaning. The native correction can still be wrong.
- Candidates must be at least three characters and contain only ASCII letters or the ASCII apostrophe (`'`), with at least one ASCII letter. Tokens containing other punctuation or digits are skipped; apostrophes are allowed only as part of this ASCII-word token policy. Exact allowlisted technical vocabulary is protected from native lookup, and unknown mixed-case or all-uppercase identifiers bypass the native backend. Safe unknown lowercase and title-case words retain native fallback; this remains an exact, bounded vocabulary policy rather than fuzzy code detection.
- The PTY wrapper tracks keystrokes, not the child application's internal state. It cannot reliably tell whether the child is in a prompt, editor, code block, or another input mode, and an eligible word in code-like input that is not covered by the protection policy can be changed.
- Glide uses the terminal's configured termios erase byte for backspace tracking. Unknown input, escape sequences, paste, and non-ASCII input invalidate live word tracking until Enter starts a new line; input bytes are still forwarded unchanged.
- Corrections come from macOS `NSSpellChecker`. There is no backend for another operating system.
- When portable-pty reports a numeric child exit code in the range 0–255, Glide propagates it. On Unix, a child terminated by a signal exits with the conventional status 128 plus the signal number. On session errors, Glide performs bounded PTY cleanup and attempts to restore the host terminal; cleanup or restoration failures produce a `glide: ...` diagnostic and exit 1.


## Check Command

`glide check` checks eligible words among the last 16 eligible tokens and prints any suggestions and the corrected text:

```bash
./target/release/glide check --text "Explian how neurel networks works"
```

Example output; the actual suggestions depend on the macOS spelling dictionary:

```text
MESSAGE Explian Explain 0 7
MESSAGE neurel neural 12 18
APPLY Explain how neural networks works
APPLY64 RXhwbGFpbiBob3cgbmV1cmFsIG5ldHdvcmtzIHdvcmtz
```

`MESSAGE` reports each correction as its original word, replacement, and zero-based start and end offsets into the original input's UTF-8 bytes. The start is inclusive and the end is exclusive; these are byte offsets, not character indices. `APPLY` is a human-readable, escaped display form and is not authoritative for reconstructing text. `APPLY64` is the standard Base64 encoding of the exact corrected UTF-8 bytes and is authoritative for shell consumers.

No correction is represented by exactly empty output. Any nonempty output that does not match the complete protocol framing is an error. Shell consumers decode `APPLY64`, validate the result against the `MESSAGE` records and original buffer, and surface command or protocol errors rather than silently ignoring them. Unlike live mode, this command works on complete whitespace-separated tokens. It skips tokens containing punctuation or digits, and skips a first token that exactly matches a known command name. It does not interpret sentence meaning or guarantee that a suggested word is appropriate.

## zsh Shell-Buffer Prototype

The zsh integration is separate from live PTY mode. It checks zsh's editable command buffer before the command runs; it does not wrap or observe an already-running AI CLI. With `glide` available on `PATH`, load it in zsh with:

```zsh
source ./share/glide.zsh
```

Space and Enter show suggestions without applying them. Tab applies the corrected buffer when suggestions are available; otherwise it runs normal completion. The integration validates decoded `APPLY64` against the `MESSAGE` records and original buffer, and surfaces command and protocol errors rather than silently ignoring them.

## Project Structure

- `src/main.rs`, `src/command_line.rs`, and `src/diagnostics.rs` — top-level dispatch, argument parsing, and error reporting
- `src/live_mode.rs` and `src/live_mode/{input_parser,line_state,process_scope,pty_session,termination_signals}.rs` — PTY launch, input parsing, process management, and live word tracking
- `src/spell.rs` and `src/spell/{candidate_filter,correction_policy,native_backend,protocol_report}.rs` — spelling facade, native spelling, candidate filtering, correction policy, and check protocol
- `share/glide.zsh` — zsh shell-buffer prototype
- `assets/` — local demo and README artwork

## Build and Run

Requirements: Rust 1.78 or newer and macOS. From the project root:

```bash
cargo build --release
./target/release/glide --help
```

## Development Checks

Run these checks after implementation changes:

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test --locked
```

## Releasing

1. Bump `version` in `Cargo.toml`, then run `cargo update -w` so `Cargo.lock` matches.
2. Commit the change and push a `vX.Y.Z` tag. The release workflow runs the checks above, builds a universal macOS binary, and publishes a binary tarball, a source tarball without demo assets, and checksums.
3. Update `url` and `sha256` in the Homebrew tap formula (`jassskalkat/homebrew-glide`, `Formula/glide.rb`), then push the tap. Users update with `brew upgrade glide`.

## License

MIT
