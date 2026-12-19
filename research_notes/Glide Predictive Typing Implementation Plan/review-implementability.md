# Phase 4 independent review — implementability and phase sequencing

**Review date:** 2026-12-18

**Scope:** Read the full implementation plan, codebase map, four synthesis notes, repository `AGENTS.md`, and the current CLI, spell/native backend, ZLE, PTY, and test/CI/release surfaces. No source or plan files were changed. This is a structural review of citations; external URLs were not fetched live.

## Prioritized findings

### BLOCKER

#### B1. The Claude Mod has no defined path to the Rust suggestion engine

**Where:** Plan §4, “Separate prediction protocol or transport,” lines 173–188; §6 Phase 2, lines 237–247; Phase 4, lines 263–273. The current binary/library boundary is also described in §3, lines 79–80, and `AGENTS.md` lines 5–10.

**Gap:** Phase 1 puts the engine in crate-private Rust code in a binary with no library target. Phase 4 puts the Claude adapter in a separate Mod, but Phase 2 adds a transport only “if” a process boundary is selected, and Phase 4 repeats that conditional. A Mod cannot call the crate-private Rust engine directly. The example protocol defines a response envelope, while the request is only described as “bounded stdin”; its framing and fields are not specified. Phase 4 also rules out a cold process launch in synchronous hooks without choosing a persistent helper or another bridge. Consequently a fresh implementer cannot tell whether the Mod should spawn Glide, keep a helper alive, or implement prediction separately. This blocks the actual Rust-backed Claude adapter, even if the Phase 0 API probe passes.

**Amendment:** Make the Phase 0/Phase 2 decision explicit: either define and exercise a local Mod-to-Glide boundary (including complete bounded request framing for kind, snapshot, cursor/anchor, request ID/generation; response framing; timeout/error behavior; and helper lifecycle), or state that the Mod uses a separately implemented predictor and how parity is maintained. Since the product plan calls for one Rust core, the first option is the consistent default. Add a synthetic end-to-end Mod→Glide smoke test and measure its latency before Phase 1/4 are treated as ready. If that path is not viable within the host hook constraints, mark Phase 4 blocked rather than leaving the bridge conditional.

### MAJOR

#### M1. Phase 0’s latency commands do not define a reproducible Glide-process benchmark

**Where:** Plan §6 Phase 0, lines 208, 217, and 222; evaluation synthesis lines 28–31.

**Gap:** The phase requires cold/warm CLI and provider measurements, but the listed examples use `cargo run --locked`. Timing that command includes Cargo’s launcher/build checks, not just a direct Glide invocation, and the plan does not state a repetition/sample method, report fields, or how the no-predictor input-forwarding baseline is captured. The Claude Mod→predictor route is not included in the benchmark. These are the measurements that are supposed to choose sync/async and process/helper architecture.

**Amendment:** Build once outside the timed interval, then invoke the built `glide` binary directly for repeated cold/warm `complete` and `suggest` samples. Record a matched no-predictor input baseline and the actual local Mod call path, with p50/p95/p99, cache state, sample count, target hardware/OS, and end-to-end trigger-to-visible timing. Keep compile time separate. Add a small checked-in measurement script or exact runbook and define which result selects one-shot versus helper; do not make a transport decision from `cargo run` timing.

#### M2. Phase 0 has no required evidence artifact or complete Mod smoke-test procedure

**Where:** Plan §6 Phase 0, lines 202–222; Phase 4 commands, lines 267–273.

**Gap:** The pass/fail criteria are detailed, but the deliverables are not: no result-file path/template captures the tested Zsh/Claude/terminal tuple, observations, measurements, failures, and gate outcomes. The Mod task says to load a local fixture through the installed CLI’s documented workflow, but gives no fixture location/manifest shape, exact invocation, cleanup step, or explicit handling for `claude` not being installed. “Record a decision owner” does not say which unresolved outcomes require stopping and asking the product owner.

**Amendment:** Specify a Phase 0 results artifact (for example, `research_notes/Glide Predictive Typing Implementation Plan/phase-0-results.md`) with required fields for each gate and links to the inert fixture. Give the fixture/manifest location, the version-pinned load/run/unload procedure, and the exact commands used to inspect generated types. Add explicit stop/ask rules: do not install Claude or another host without authorization; if Claude is absent or its Mods cannot be loaded, ask whether to install/use another target; if the hook fails, ask whether leaving the TUI for editor-mode composition is acceptable before selecting that fallback. Keep the existing “otherwise block the target” behavior when the answer is no.

#### M3. Phase 1 promises four candidate kinds without a selectable source or operational quality gate

**Where:** Plan §6 Phase 1, lines 224–235; §5, lines 190–196; Phase 6 evaluation, lines 299–323.

**Gap:** Phase 1’s goal is bounded output for correction, prefix, next-word, and phrase, but the candidate source is only “synthetic/curated, provenance-recorded vocabulary.” The plan does not identify a starter vocabulary/index artifact or its provenance, nor a frozen fixture set and metric that make “quality is indistinguishable from no-op” testable. The detailed evaluation suite is deferred to Phase 6, after the engine and adapters. The synthesis notes confirm that the current ranker reranks supplied completions but does not enumerate next words or phrases.

**Amendment:** Before implementing each prediction kind, either name and license its initial data/source and define a small frozen, reviewed fixture set plus a deterministic quality/abstention metric, or explicitly narrow Phase 1 to typed validation/provider seams and keep unsupported kinds abstaining until that evidence exists. Replace “indistinguishable from no-op” with an observable criterion. Do not require a fake next-word/phrase provider merely to satisfy the four-kind API shape.

#### M4. Phase 4 can pass without satisfying the stated running-AI-TUI product goal

**Where:** Plan §1, lines 25–39; §6 Phase 4, lines 263–273; Phase 6, lines 299–327.

**Gap:** The product goal names correction, prefix completion, next-word, and phrase prediction. Phase 4 starts with prefix completion and says to add next-word/phrase only after boundary tests; correction and paint are separate experiments. Its pass criteria test safety, latency, and native Tab ownership but do not say which suggestion kinds must work before the running-TUI target can be called delivered. As written, a prefix-only Claude Mod could pass Phase 4 while the stated final AI-TUI scope remains unmet. The ZLE-vs-running-TUI boundary itself is clear and well stated; this gap is about feature completeness within the TUI track.

**Amendment:** Define separate statuses, such as **Claude prefix-completion pilot** and **running-TUI product requirement met**. For the latter, list the required kind-by-kind behavior and acceptance tests. If the installed Mods API cannot safely support next-word/phrase after a token boundary or correction, leave that kind unsupported and require an explicit product decision to accept the narrower TUI scope; do not count a prefix-only gate as completion of the full requirement.

#### M5. Claude Mod validation, distribution, and documentation ownership are not assigned

**Where:** Plan §6 Phase 4, lines 267–273; Phase 6 rollout, lines 325–327; §8 item 8, line 378. Current Rust CI/release behavior is summarized in `codebase-map.md` lines 46 and `AGENTS.md` lines 49–70.

**Gap:** The proposed integration directory mentions a manifest, adapter, support notes, and tests, but the phase has no concrete test command or automated test target, and no owner for Mod build/type-checking against the installed declarations, local install/uninstall instructions, packaging/distribution, support-version updates, or release gating. The current GitHub release workflow tests and packages the Rust universal binary; it does not package or validate a separate Mod. The generic README instruction is useful but does not allocate the work to the phase that introduces the user-facing integration. Likewise, the existing CI uses stable Rust only, despite Rust 1.78 being the declared floor.

**Amendment:** Decide whether Phase 4 is a non-shipping feasibility prototype or a distributable adapter. For a prototype, name its isolated fixture/test command and explicitly forbid a support claim. For a shippable Mod, assign manifest/type-check/integration tests, install/uninstall and privacy instructions, version support notes, README updates, and a release/rollback path. Add a Rust 1.78 compatibility check when adding dependencies or otherwise claim the declared MSRV is verified; stable-only CI does not prove it.

### MINOR

#### m1. The phase list does not distinguish ordering dependencies from parallel work

**Where:** Plan §6 introduction, line 200; Phase 0 tasks, lines 206–211; Phase 3 and Phase 4 dependencies, lines 249–273.

**Gap:** The dependencies show that Phase 3 and Phase 4 are separate and neither depends on the other, while the numbered roadmap and conclusion read as though Claude work follows ZLE. Phase 0’s ZLE and Claude probes are also independent, but no DAG or ownership boundary says so. This is manageable for one agent, but it can create unnecessary serialization or overlapping edits if work is split later.

**Amendment:** Add a compact dependency graph: run Phase 0 ZLE and Claude probes independently; complete shared core/transport decisions first; then Phase 3 and Phase 4 may proceed in parallel only if each owns its adapter files and the bridge contract is frozen. Keep Phase 5 behind a verified, attributable acceptance surface and Phase 6 behind host-specific support gates. State where shared protocol changes must be coordinated.

#### m2. The declared Rust 1.78 floor is a constraint but not a verification gate

**Where:** Plan §5, lines 193–196; §8 item 2, line 372; repository CI summarized at `codebase-map.md` line 46.

**Gap:** The plan correctly rejects incompatible dependencies and warns against silently raising MSRV, but gives no command or CI step to prove a selected dependency/core change still builds at Rust 1.78. Existing CI uses `stable`.

**Amendment:** Add an explicit `cargo +1.78 check --locked` (and the narrow tests supported by that toolchain) or a documented reason for a different MSRV verification method to the dependency-selection/release gate.

## Structural source check

All relative file targets in the draft, codebase map, and four synthesis notes resolved in the checkout. The referenced `#L…` line ranges were within their target files. Rolling upstream docs/branches are identified as rolling or version-sensitive and the plan directs implementers to pin the installed Claude declarations. External URL availability and current page contents were not independently fetched during this review.

## Readiness verdict and decisions

**Verdict: Phase 0 is conditionally startable, but this is not yet a complete coding-agent handoff for the end-to-end feature.** The defaults and boundaries are strong: ZLE is explicitly a shell-prompt MVP, not running-TUI support; Claude Mods is the separate first TUI feasibility spike; PTY overlays are rejected; native fallback ownership is clear; and the broad stop/fail criteria are unusually thorough. A fresh agent can begin version discovery and manual probes. Before treating Phase 0 as complete, add the reproducible measurement method, the evidence artifact, and a runnable inert Mod fixture procedure. Phase 4 must remain blocked until the Mod↔Rust contract and release/test ownership are decided.

**User decisions:**

- **Before Phase 0:** no new product choice is required if the stated defaults are accepted (installed Claude Code, Terminal.app if no terminal is named, and a separate ZLE probe). If Claude is unavailable, the agent should stop and ask before installing it or substituting another CLI.
- **At the Phase 0 exit gate:** if the Claude hook fails, decide whether editor-mode composition that leaves the TUI is acceptable. If not, the correct outcome is “running-TUI target blocked,” not ZLE-only completion.
- **Before Phase 1:** choose the initial data/provenance and quality gate for next-word/phrase candidates, or approve deferring those kinds as abstentions.
- **Before claiming the TUI product goal is met:** decide whether a prefix-only Claude pilot is an acceptable partial release or whether all stated suggestion kinds remain required.
- **Before Phase 6 rollout:** approve the clean-text false-change budget, risk/sample method, target Mac/resource limits, per-host latency goals, and minimum user-benefit evidence already identified in the plan.
