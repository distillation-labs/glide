# Glide Agent Guide

## Purpose

Glide is a macOS Rust CLI that provides conservative spelling corrections for terminal prompts. It has two surfaces:

- `glide exec <codex|claude|gemini>`: launches a supported CLI through a PTY.
- `glide check --text <text>`: emits the line-oriented `MESSAGE` / `APPLY` / `APPLY64` protocol.

This repository is a binary, not a public Rust library or service.

## Repository Map

- `src/main.rs`: process entry point, subsystem dispatch, diagnostics, and exit-code mapping.
- `src/command_line.rs`: OS-string-safe CLI parsing and usage validation.
- `src/diagnostics.rs`: shared application and source-error chain types.
- `src/live_mode.rs`: public crate-facing live-mode facade.
- `src/live_mode/`: PTY session lifecycle, input parsing, line-state tracking, program policy, descendant tracking, and termination-signal handling.
- `src/spell.rs`: spelling engine facade and orchestration.
- `src/spell/`: native backend, bounded candidate filtering, correction policy, and protocol report serialization.
- `share/glide.zsh`: separate zsh line-editor integration; it validates the protocol before mutating `BUFFER`.
- `tests/cli.rs`: CLI integration behavior.
- `tests/zsh_protocol.zsh`: focused hostile and round-trip protocol tests.

## Critical Contracts

- Keep the host terminal restored on every ordinary error and handled termination path.
- Never perform an unbounded PTY thread join or child wait. Cleanup has explicit deadlines.
- Preserve child exit codes exactly; map Unix signal termination to `128 + signal`.
- Forward terminal input bytes once. Unknown or incomplete input invalidates tracked line state conservatively.
- Track PTY descendants by PID plus process start identity to avoid signaling a reused PID.
- Do not run live mode with redirected stdin; require a terminal.
- Keep spelling candidates and suggestions bounded before edit-distance work or native calls.
- `MESSAGE` offsets are original-input UTF-8 byte offsets with an exclusive end.
- `APPLY64` is authoritative. Never apply decoded bytes unless every `MESSAGE` record and the original buffer validate exactly.
- Empty `glide check` output means no corrections. Nonempty malformed framing is an error.
- Keep Objective-C/AppKit ownership and range validation inside `src/spell/native_backend.rs`.

## Code Style

- Use Rust 2021 and the declared MSRV in `Cargo.toml` as the compatibility floor.
- Give new modules `//!` docs and subsystem-facing items concise `///` docs. Document safety contracts, ownership, offsets, and platform behavior rather than narrating obvious code.
- Prefer one responsibility per module and extract reusable validation instead of duplicating it.
- Preserve `OsString` across CLI-to-process boundaries; convert to UTF-8 only where the command grammar requires it.
- Keep `unsafe` blocks narrow, with `// SAFETY:` explaining descriptor, PID, lifetime, and FFI invariants.
- Do not weaken checks, add broad suppression attributes, or introduce compatibility aliases for renamed modules.
- Shell protocol code must not use `eval`, execute corrected text, or mutate the buffer before validation succeeds.

## Verification

Run the narrowest relevant test first, then the repository gates:

```sh
cargo fmt --check
cargo test --locked
cargo clippy --all-targets -- -D warnings
zsh -n share/glide.zsh
zsh -n tests/zsh_protocol.zsh
zsh -f tests/zsh_protocol.zsh
git diff --check
```

For PTY lifecycle changes, also exercise real PTY exit-code, signal, descendant-cleanup, and terminal-restoration paths.

## Change Boundaries

- Keep CLI parsing in `command_line.rs`; keep human-facing error rendering and exit mapping in `main.rs` / `diagnostics.rs`.
- Keep PTY behavior in `live_mode`; spelling policy must remain independent of terminal state.
- Keep protocol serialization in `protocol_report.rs` and shell protocol validation in `share/glide.zsh` aligned.
- Update `README.md` when user-visible behavior, file layout, requirements, or protocol contracts change.
- Do not create separate build conventions or documentation systems for the same concern.
