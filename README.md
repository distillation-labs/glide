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

Glide is one local macOS command-line application. Its live mode runs a supported AI CLI in a pseudo-terminal (PTY) and can replace an eligible word with a native spelling suggestion when you type `Space`. Glide is not a daemon, hosted service, or public Rust library.

## Demo

[![Glide demo preview](./assets/demo-preview.gif)](./assets/Demo.mp4)

[Open the demo video](./assets/Demo.mp4)

## Live PTY Mode

Build Glide, then launch a supported CLI through it:

```bash
cargo build --release
./target/release/glide exec codex
./target/release/glide exec claude
./target/release/glide exec gemini
```

Glide forwards input and output through a local PTY. When you type `Space`, it checks the current word being tracked and, if the word passes the candidate filter and macOS provides an acceptable suggestion, replaces it before forwarding the space. The default allowlist is `codex`, `claude`, and `gemini`.

### Correction behavior and limits

- Glide considers only the first suggestion returned by macOS `NSSpellChecker`. It accepts that suggestion only when its deterministic Damerau–Levenshtein distance is one or two edits and its capitalization style matches; it does not rank later suggestions or check meaning. The first suggestion can still be wrong.
- Candidates must be at least three characters and contain only ASCII letters or apostrophes. This filter reduces some risky edits; it is not a guarantee that all code-like text is skipped.
- The PTY wrapper tracks keystrokes, not the child application's internal state. It cannot reliably tell whether the child is in a prompt, editor, code block, or another input mode, and an eligible word in code-like input can be changed.
- Unknown input, escape sequences, paste, and non-ASCII input invalidate live word tracking until Enter starts a new line. Those bytes are still forwarded unchanged.
- Suggestions come from macOS `NSSpellChecker`. There is no backend for another operating system.
- A normal child exit code is propagated when representable (0–255). A signal exit preserves portable-pty's fallback code; cleanup or terminal-restoration failures instead produce one `glide: ...` diagnostic and exit 1.

For local experiments, set `GLIDE_ALLOW_ANY` to exactly `1` to bypass the executable allowlist:

```bash
GLIDE_ALLOW_ANY=1 ./target/release/glide exec cat
```

If the variable is set to any other value, Glide rejects it. Use the override only when intentionally launching a non-allowlisted program.

## Check Command

`glide check` checks eligible words among the last four eligible tokens and prints any suggestions and the corrected text:

```bash
./target/release/glide check --text "Explian how neurel networks works"
```

Example output; the actual suggestions depend on the macOS spelling dictionary:

```text
MESSAGE neurel neural 12 18
APPLY Explian how neural networks works
APPLY64 RXhwbGlhbiBob3cgbmV1cmFsIG5ldHdvcmtzIHdvcmtz
```

`MESSAGE` reports each correction; `APPLY` is a one-line escaped display form, and `APPLY64` carries the exact corrected UTF-8 text for shell integrations. No correction produces no output. Unlike live mode, this command works on complete whitespace-separated tokens. It skips tokens containing punctuation or digits, and skips a first token that exactly matches a known command name. It does not interpret sentence meaning or guarantee that a suggested word is appropriate.

## zsh Shell-Buffer Prototype

The zsh integration is separate from live PTY mode. It checks zsh's editable command buffer before the command runs; it does not wrap or observe an already-running AI CLI. With `glide` available on `PATH`, load it in zsh with:

```zsh
source ./share/glide.zsh
```

Space and Enter show suggestions without applying them. Tab applies the corrected buffer when suggestions are available; otherwise it runs normal completion. Errors from `glide check` are surfaced rather than silently ignored.

## Project Structure

- `src/main.rs`, `src/cli.rs`, and `src/error.rs` — command dispatch, argument parsing, and error reporting
- `src/interactive.rs` and `src/interactive/{input,line_tracker,session,target}.rs` — PTY launch, input parsing, target validation, and live word tracking
- `src/spell/{backend,filters,policy,report}.rs` — native spelling, candidate filtering, correction policy, and check protocol
- `share/glide.zsh` — zsh shell-buffer prototype
- `assets/` — local demo and README artwork

## Build and Run

Requirements: Rust and macOS. From the project root:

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

## License

MIT
