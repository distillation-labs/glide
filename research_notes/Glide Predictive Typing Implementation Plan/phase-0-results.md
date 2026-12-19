# Phase 0 results: baseline and surface feasibility

**Date:** 2026-12-18  
**Status:** Partial/blocked; Phase 0 is not complete. The reproducible direct-binary baseline and real-ZLE probe have run. The probe confirms display-only `POSTDISPLAY` behavior but exposes a current saved-Tab delegation failure and an ownership ambiguity; the Phase 3 preview gate is blocked pending a safe ownership/fallback design. Claude Code/TUI feasibility is blocked because Claude is not installed. No product implementation or shipped behavior change has started.

## Target tuple and environment

| Field | Observed value |
|---|---|
| Host | Mac model `Mac17,8`; Apple M5 Pro; 64 GiB RAM |
| OS | macOS 27.2.1, build `26B131`; Darwin `27.2.0`, arm64 |
| Shell | Zsh 5.9 (`arm64-apple-darwin26.0`); `zsh/zpty` module available |
| Terminal environment | `TERM=xterm-256color`, `TERM_PROGRAM` unset, `SHELL=/bin/zsh`; Terminal.app exists but no selected/visible renderer was exercised |
| Glide build tools | `cargo` and `rustc` 1.100.1; `rustup` absent |
| Declared MSRV | Rust 1.78 in `Cargo.toml`; `cargo +1.78 check --locked` was not run because no Rust 1.78 toolchain is installed |
| Benchmark runtime | Python 3.14.6 |
| Claude Code / Mods | `claude` not found; no installed version, generated declaration path, Mods build, or host renderer to record |

The named terminal/TUI tuple is therefore unavailable. Claude Code and any Mod were not installed, enabled, or substituted. The Phase 4 running-TUI gate remains blocked. No Claude Mod→Glide process timing, engine-row behavior, selection semantics, `prompt.edit`, or `prompt.paint` result is claimed.

## Direct-binary latency baseline

### Procedure and provenance

- Built before timing with `cargo build --release --locked` (passed; 3.04 seconds). Timed `/Users/japneetkalkat/glide/target/release/glide` directly; no `cargo run` timing.
- Reproduce with:

  ```sh
  cargo build --release --locked
  python3 "research_notes/Glide Predictive Typing Implementation Plan/phase-0-benchmark.py"
  ```

- The Python standard-library runner performs 100 discarded warm-ups and 1,000 measured subprocesses for each of six synthetic cases. It validates exact protocol/output bytes (and empty stderr), records output SHA-256 variants and every measured duration in the JSON file, and calculates nearest-rank percentiles `sorted[ceil(p*n)-1]`.
- Binary SHA-256: `f93772fddf104d23328496e967c143bd30c0ffdb9aacfbc715bcec1ad4194661`.
- Machine-readable evidence: [`phase-0-benchmark.json`](phase-0-benchmark.json); runner: [`phase-0-benchmark.py`](phase-0-benchmark.py).
- Each timed sample is subprocess spawn through process exit and stdout/stderr capture. Runner-side post-validation and UI rendering are excluded. Each sample starts a new process, so there is no process-local warm cache; warm-ups warm OS/filesystem/framework caches, which were not flushed. The `help` dispatch is only a same-binary process-start reference. The clean `check` still executes spelling; there is no direct no-predictor text-entry route in the current CLI. `native_correction_check` uses `mispelled`, which is not present in the source correction map, and yields the exact native-checker correction; its timing still includes process startup and is not provider-only latency.
- All inputs are synthetic. These are not AI CLI/TUI measurements, user-population precision, or a quality result.

| Route / fixture | Samples (after warm-ups) | p50 ms | p95 ms | p99 ms | Min / max ms | Output check |
|---|---:|---:|---:|---:|---:|---|
| `help` process-start reference (`phase0-cli-help`) | 1,000 | 3.6008 | 4.3548 | 4.6511 | 3.0027 / 5.9315 | stable `USAGE:` output |
| `check --text 'teh quick brown fox'` (`phase0-correction-teh`) | 1,000 | 11.9115 | 15.0813 | 17.8825 | 10.2331 / 22.0784 | exact MESSAGE/APPLY/APPLY64 bytes |
| `check --text mispelled` (`phase0-native-correction-mispelled`) | 1,000 | 12.1989 | 13.9208 | 14.4182 | 11.1148 / 15.4385 | exact native-checker MESSAGE/APPLY/APPLY64 bytes |
| clean `check` (`phase0-clean-sentence`) | 1,000 | 11.9360 | 13.7405 | 14.6100 | 10.7819 / 16.0021 | empty no-correction output |
| `complete --prefix pro --context 'install the '` (`phase0-prefix-pro`) | 1,000 | 12.9241 | 14.5730 | 15.3530 | 11.7109 / 34.1498 | exact `COMPLETION production` bytes |
| `suggest --text 'teh quick brown fox'` (`phase0-suggest-teh`) | 1,000 | 11.2016 | 12.9400 | 14.1968 | 10.1666 / 19.0970 | exact MESSAGE/APPLY/APPLY64 bytes |

These are invocation-level timings, not keypress-to-visible times. They do not measure provider-cache conditions, a no-predictor app path, the planned `predict --jsonl-v1` command (not implemented), or a Mod process bridge. No `autocomplete_deadline_ms` is approved. The plan's 100 ms value remains a hypothesis, not a measured SLO.

### Existing smoke benchmark

`./autoresearch.sh` was also run successfully after the release build. It reports useful finite-fixture behavior but does not meet the plan's 1,000-sample-per-condition requirement. It uses 7/10/100-sample CLI lanes and 100 live PTY sessions per lane. Highlights: prompt correction 238 samples p50 8.035709 ms / p95 14.943792 ms, 238/238 fixture outputs; native autocorrection 315 samples p50 14.352875 / p95 18.057625 ms, 315/315; `suggest` vs legacy two-call Tab p95 15.535416 vs 29.305333 ms (100 samples each); context completion 290/290 positive fixtures and 0/40 false positives; technical completion 150/150 exact; 800 PTY sessions and 1,600 verified input operations passed. Live first-use completion p50/p95 was 10.510979/11.916916 ms and same-session cache 0.071875/0.127375 ms. The PTY harness launches `/bin/sh`, not an AI CLI. See the checked-in `autoresearch.sh` and its output from the Phase 0 run; these figures are finite synthetic fixtures, not a population claim.

## Build and test baseline

- `cargo build --release --locked` — passed.
- `cargo test --locked` — passed: 113 unit tests and 9 integration tests.
- `zsh -n share/glide.zsh` — passed.
- `zsh -n tests/zsh_protocol.zsh` — passed.
- `zsh -f tests/zsh_protocol.zsh` — passed.
- Full repository gates had also passed during the preceding repository review (`cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, and `git diff --check`). No new product source was changed during this Phase 0 work.
- Rust 1.78 compatibility remains unverified on this host; do not report the declared MSRV gate as passed.

## ZLE real-PTY probe

**Probe completed; the current-source safety gate did not pass.** An independent worker created [`tests/zsh_zpty_probe.zsh`](../../tests/zsh_zpty_probe.zsh), which starts a real Zsh 5.9 `zsh/zpty` PTY and uses synthetic `vared` input. Exact invocation: `zsh -f tests/zsh_zpty_probe.zsh`. The probe exited 0 after reporting observations; that exit code means the diagnostic completed, not that every safety gate passed. `zsh -n tests/zsh_zpty_probe.zsh` and `git diff --check` also passed.

- **Passed:** ZLE reported `BUFFER=AB`, `CURSOR=1` after typing two characters and moving left. Setting `POSTDISPLAY=GHOST` caused a real redraw to move the display to the end of `AB` before emitting the suffix, while `BUFFER` and `CURSOR` stayed unchanged. A different foreign display (`FOREIGN`) was observable; `menuselect` Tab remained bound and invoked its configured widget once.
- **Failed in current source:** Glide replaced a custom main-keymap Tab binding that existed before sourcing `share/glide.zsh`. On no-result Tab, the hard-coded `expand-or-complete` fallback ran once; the original custom widget never ran. Observed fallback context: `WIDGET=glide-tab`, `LASTWIDGET=end-of-line`, `KEYMAP=main`. Therefore saved-widget `WIDGET`/`LASTWIDGET`/keymap preservation is not established.
- **Ownership limitation:** Replacing `POSTDISPLAY` with a different value is visible, but replacing it with the identical `GHOST` suffix produces the same observed buffer/cursor/display state. ZLE exposes no independent display-owner token. Phase 3 must not use string equality alone; if an explicit, testable ownership contract cannot be established, preview must stay disabled and Tab must safely delegate.
- The probe forced a deterministic no-result path with `GLIDE_BIN=/usr/bin/true`; it did not test completion-engine behavior, plugin load orders, async/stale-result races, queued edit+Tab+Enter bursts, Unicode/multiline rendering, or shell-command execution. The child stayed inside `vared`; no command was submitted. This is a real PTY ZLE probe, not a test of a selected graphical terminal renderer. Existing source still has no prediction preview or asynchronous request generation.

## Candidate-source feasibility and fixture gates

The existing bundled ranker assets are structurally usable for bounded enumeration, but have no measured terminal-prompt prediction quality:

| Asset | Bytes | SHA-256 |
|---|---:|---|
| `src/spell/completion_ranker.tsv` | 176,853 | `0a5e12c773914e473712488b8f5d08bf5b369d05e1f430ca1f91e962127e3d38` |
| `src/spell/completion_ranker.idx` | 53,836 | `c62a767925c42c57512f9413872ca33c72e26c2b7b2e1b8b58aab62289606689` |
| `src/spell/completion_ranker_general.tsv` | 690,720 | `74f88861eb91cec5f2a9d50acca8887f2c86971462b52d21846ecc440969b3e6` |
| `src/spell/completion_ranker_general.idx` | 195,792 | `e2046f27248b39f863961ae6123e47a97a171fc769ea68d4dfe28f9086a67798` |

The files contain 13,459 code and 48,948 general records, excluding their metadata row. The pinned OASST2 generator keeps every unigram and bigram/trigram counts ≥5; provenance and distribution terms are in `scripts/generate-completion-ranker.py` and `LICENSE-OASST2`. Direct scan of checked-in assets found maximum strict two-letter unigram prefix ranges of 433 (code, `co`) and 1,006 (general, `co`); maximum follower fan-outs are 175/915 for bigrams and 20/78 for trigrams. A 2,048-record scan budget per source covers the current observed ranges with headroom; check this bound whenever regenerated assets change. Enumerate the full matching range, then validate, rank, and cap output at 16; never select the first 16 lexically. These counts establish only structural feasibility. OASST2 prompt text is not a held-out terminal prompt evaluation set, and no precision or latency result is inferred from these counts.

Freeze these initial sources and test-only thresholds for Phase 1; thresholds apply only to the named deterministic fixture, not a user population or release-quality claim. The current manifest's finite acceptable sets have been agent-reviewed for internal coherence only and remain marked `authoring_not_adjudicated`; they are not human-adjudicated or exhaustive truth. The manifest must reach at least 100 positive and 100 negative/protected synthetic requests per enabled kind before a kind can be evaluated. Report coverage with the same denominator on every run. A kind fails closed if a denominator is missing, a safety invariant fails, or a threshold is missed:

| Kind | Source | Frozen fixture gate |
|---|---|---|
| Correction | Existing `NSSpellChecker` and `correction_policy` only; no model/profile authority. | ≥99.5% exact replacement precision; zero changed protected/negative cases. This does not loosen existing auto-apply policy. |
| Prefix completion | Existing native candidates plus bounded OASST2 unigram enumeration. | ≥90% acceptable top-1; ≥95% acceptable-candidate recall@16; ≥80% positive-fixture coverage; zero invalid/protected edits. |
| Next word | OASST2 trigram followers, falling back to bigram followers only when the trigram context has no usable candidates. | ≥85% acceptable top-1; ≥90% acceptable-candidate recall@3; ≥50% positive-fixture coverage; zero output on protected/must-abstain fixtures. |
| Phrase completion | Bounded beam over the same continuations, only after next-word passes; ≤4 tokens/96 bytes, width 8, ≤128 expansions/request. | ≥85% acceptable top-1; ≥90% acceptable-candidate recall@3; ≥25% positive-fixture coverage; zero output on protected/must-abstain fixtures. Remains disabled until all phrase checks pass. |

For all kinds, test UTF-8 byte-range/source equality and bounded-work invariants separately from ranking. No representative consented sampling frame exists, so do not claim population precision, generalization, or state-of-the-art quality from these fixtures. Phase 6 must define the target population, task/surface strata, source mix, cluster unit, sample method, and uncertainty procedure before making such a claim. The planned 100 ms end-to-visible deadline is adopted for autonomous engineering as a provisional gate from the plan, not as a user-approved SLO; it still needs measurement on each actual adapter/host and a miss blocks that route.

## Phase 0 disposition

| Gate | Result | Consequence |
|---|---|---|
| Direct-binary synthetic timing baseline | Partial pass: 1,000 measured samples per six listed routes, 100 warm-ups, raw durations retained; no UI/host/cache-condition result | Establishes a process baseline only. A matching no-predictor route and the real Mod→JSONL route remain unmeasured. |
| Build/unit/ZLE protocol baseline | Pass for existing code and tests | No new behavior or product code has been introduced. |
| Rust 1.78 | Blocked by unavailable toolchain | Must run `cargo +1.78 check --locked` on a host with that toolchain before shipping Rust changes. |
| ZLE preview/real widget semantics | Probe complete; display-only property passes, but saved-Tab delegation fails and identical-suffix ownership is unprovable | Phase 3 preview remains blocked until saved-widget fallback is implemented and tested. If an explicit owner contract cannot pass the collision test, keep preview disabled; do not rely on string equality. |
| Claude Mods / running AI-TUI | Blocked: `claude` absent | No install or substitute was performed. Phase 4 and any running-TUI support claim remain blocked. |
| One-shot bridge/deadline | Blocked: protocol/production command and host absent; 100 ms remains a provisional engineering target, not a user-approved SLO | Do not implement/claim the Phase 4 bridge based on these timings. |
| Candidate provenance and deterministic fixture thresholds | Sources/thresholds frozen; manifest schema is accepted but has only 18 of 800 required fixtures | No kind meets its minimum denominator. With no predictions all kinds are `NOT EVALUATED`; with predictions but insufficient support they are `INCOMPLETE / NOT PASSED`. No quality gate has been evaluated. |

The product goal is not narrowed to ZLE. The direct-binary and ZLE evidence is recorded, but Phase 0 remains partial/blocked because Claude/TUI, a no-predictor host baseline, native-provider-only timing, Wispr Flow identifiability, outbound-canary behavior, and representative quality sampling are unavailable or incomplete. The manifest contains 18 of the 800 required examples (shortfall 782): correction has 2 positive/7 abstain fixtures, prefix 1/2, next-word 1/2, and phrase 1/2. All fixtures remain `authoring_not_adjudicated`; they are agent-reviewed for internal coherence only, not human-adjudicated or population evidence. The evaluator now accepts the manifest schema, prints actual/required sample counts and shortfalls, and reports no predictions as `NOT EVALUATED`; its 20 unit tests pass. No fixture gate has been evaluated. Do not mark the end-to-end Phase 0 gate passed. Core work that is independent of the blocked TUI host may proceed against the frozen source and fixture thresholds; Phase 3 and Phase 4 must retain their separate pass/block status.
