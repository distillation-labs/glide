# Phase 2 results: private JSONL prediction path

## Status

The private `glide predict --jsonl-v1` command is wired through a strict JSONL
request/response protocol. It validates one bounded request, returns one
bounded response line, and uses fixed diagnostics that do not echo prompt
contents. The CLI end-to-end tests cover a valid request, malformed JSON, an
oversized frame, and a second line.

All four new prediction kinds remain disabled in production with
`feature_not_enabled`. The fixture manifest has only 18 of 800 required
synthetic entries, and all kinds remain `NOT EVALUATED`; this benchmark
therefore measures only process startup, protocol handling, and the disabled
feature gate. It is not a candidate-generation, prediction-quality, UI, or
Claude/Mods performance result.

## Benchmark

Reproduction command:

```sh
python3 "research_notes/Glide Predictive Typing Implementation Plan/phase-0-benchmark.py" \
  --case predict_jsonl \
  --warmups 100 \
  --samples 1000 \
  --output "research_notes/Glide Predictive Typing Implementation Plan/phase-2-predict-benchmark.json"
```

The run used `target/release/glide` with SHA-256
`3052b996aab6b95ed6f357db49ca7cd722fec06693ed7702550bc1fb2a04ce33`, on
macOS 27.2.1 arm64, Python 3.14.6. Each sample starts a fresh process and
measures process spawn through exit and stdout/stderr capture. The request and
response are synthetic. The response was validated as one JSONL line with no
candidates and the expected `feature_not_enabled` abstention.

| Metric | Milliseconds |
| --- | ---: |
| Minimum | 3.2358 |
| p50 | 3.7305 |
| p95 | 4.1464 |
| p99 | 4.5535 |
| Maximum | 5.9776 |
| Mean | 3.7517 |

The output hash was stable across the 1,000 measured samples:
`518a48146647b439ceebbb4196191f48b2395266ac3c18dfbea2f4a394b0eb99`.
The synthetic input SHA-256 was
`59d6c27209508b645211bb6f19c7b8b5aa605aecf6a0e86db9c6e1b564e69e26`.
Raw timings and full run metadata are in
[`phase-2-predict-benchmark.json`](phase-2-predict-benchmark.json).

This process-level measurement does not flush OS/AppKit caches and does not
measure active candidate generation, the Claude Mods bridge, UI rendering,
Wispr Flow behavior, or prediction quality. No Claude host was installed or
tested.

## Verification

- `cargo build --release --locked` passed.
- `cargo test --locked`: 165 unit tests and 13 integration tests passed.
- `cargo clippy --all-targets -- -D warnings` passed.
- `cargo fmt --check` passed.
- Fixture evaluator unittest suite: 20 tests passed. No fixture quality gate
  passed; counts and deficits are recorded in
  [`phase-0-results.md`](phase-0-results.md).
- Zsh syntax/protocol checks and `git diff --check` passed.
- Rust 1.78/MSRV verification remains unavailable on this machine; the
  installed compiler is Rust 1.100.1 and `rustup` is absent.

## Remaining work

- Keep prediction kinds gated until the per-kind fixture and quality gates
  pass; do not make a population-quality claim from the current synthetic
  manifest.
- The emacs/main-keymap and `viins` no-result Tab fallback, unload/restore,
  foreign-binding preservation, `menuselect`/macro behavior, and original
  widget context pass real `zsh/zpty` tests. Ghost preview and `POSTDISPLAY`
  writes remain disabled because ZLE does not expose writer identity and
  identical suffix ownership cannot be proven; this is not full Phase 3.
  Plugin load order, async/stale results, rendered preview, and a graphical
  terminal host remain untested.
- Claude Mods/TUI integration remains blocked because Claude is not installed;
  do not install it or claim running-TUI support.
