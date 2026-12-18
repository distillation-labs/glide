# Phase 4 independent review — terminal interaction and safety

**Scope:** review of `docs/predictive-typing-implementation-plan.md` against `AGENTS.md`, `share/glide.zsh`, `src/live_mode/`, and the requested integration research notes. This is a read-only review; no product tests were run.

**Disposition:** **No BLOCKER found. Phase 0 can start safely** as the plan defines it: measurements and opt-in/manual host probes, with no product behavior change (§6, lines 202–222). Keep the Claude probe local and opt-in as specified (§2, lines 61–65); this is not clearance to implement ZLE or PTY behavior before its gates pass.

## Findings

### MAJOR — `POSTDISPLAY` equality is not an ownership protocol

**Draft:** §1, line 46; §6 Phase 3, lines 254 and 257–259. The plan treats a local ownership flag plus exact `POSTDISPLAY` suffix equality as sufficient to clear or accept Glide's display, while also promising to yield to other plugins.

**Evidence:** ZLE exposes `POSTDISPLAY` as a shared scalar without an ownership/locking facility (`research_notes/Glide Predictive Typing Implementation Plan/zle-integration.md`, lines 11–12 and 62–64). Exact string equality can detect a different value, but cannot distinguish Glide's value from another writer's identical value after Glide renders. Glide could then clear another plugin's display; a `POSTDISPLAY`-only test cannot establish which plugin owns it.

**Correction/test:** Make the first release explicitly exclusive with respect to `POSTDISPLAY` (document a mutually exclusive configuration or disable Glide preview when a competing provider is active), rather than claiming general coexistence from equality checks. Test both a different-value overwrite and an identical-value overwrite between render and accept/clear. If no arbitration exists, the supported coexistence claim must be limited to tested configurations.

### MAJOR — the saved-widget example does not establish exact widget-call semantics

**Draft:** §1, line 45 calls for invoking the exact saved widget; the illustrative fallback in `research_notes/Glide Predictive Typing Implementation Plan/zle-integration.md`, lines 102–110, invokes the alias without `zle -w`.

**Evidence:** The ZLE reference notes that `zle -w` makes `WIDGET` and related parameters reflect the invoked widget (`zle-integration.md`, line 13). Without addressing that distinction, a delegated completion/plugin widget that branches on widget identity can observe Glide's wrapper context rather than its original invocation context. The planned “exact saved Tab widget” behavior is therefore not fully specified by the example.

**Correction/test:** Specify whether delegation must use `zle -w` for the saved alias and preserve any required widget context; do not call the fallback exact until verified. Add a real ZLE test with a custom saved widget that records `WIDGET`/related state, then assert correct context and exactly one invocation. The planned `zsh/zpty` fallback test (§6 Phase 3, line 259) is the right place; the existing stub test only observes the hard-coded fallback (`tests/zsh_protocol.zsh`, lines 140–171).

### MINOR — stale-result identity omits provider/configuration changes

**Draft:** §1, line 48 and §6 Phase 3, lines 254 and 257 define stale-result checks around generation, buffer/cursor/anchor, and display equality. §3, line 171 separately puts provider-data version and profile generation in the cache key, but does not require the displayed proposal/request snapshot to retain or revalidate those identities.

**Evidence:** A provider, executable, profile, or prediction-mode change can leave the text/cursor snapshot unchanged. Unless that change also advances the generation and clears pending/visible state, the stated predicate still accepts a result from the prior configuration. This matters particularly to the later promise that disabling profile use stops its use (§5, lines 291 and 325).

**Correction/test:** Include a provider/configuration revision (including profile generation and relevant binary identity) in proposal identity, and invalidate pending and visible candidates when it changes. Test changing provider/config/profile state both while a request is pending and after a proposal is displayed; the old result must neither render nor be accepted.

### MINOR — the proposed empty `expected` field has conflicting encodings

**Draft:** §4, lines 179–186: the candidate grammar allows `expected-b64-or-`, while the following rule says every free-text field, including empty expected text, is canonical Base64.

**Evidence:** `-` is not standard Base64, while an empty value has no token in the space-delimited record. The frame can be made strict, but these two instructions currently specify different wire representations for the same field.

**Correction/test:** Choose one unambiguous representation and state its grammar—for example, reserve `-` as a non-Base64 empty-value sentinel, or change the record framing to carry a length/type. Add round-trip and rejection cases for empty and nonempty `expected` values, including rejection of noncanonical encodings.

### NIT — scope “zero lost/duplicated PTY bytes” to pass-through paths

**Draft:** §6, lines 315 and 317, and §7, line 352 use “zero lost/duplicated PTY bytes” / “byte preservation” without distinguishing raw pass-through from intentional existing transformations.

**Evidence:** The repository requires forwarding input once (`AGENTS.md`, lines 27–32), but current PTY behavior intentionally replaces an eligible word plus Space with erase/replacement/Space bytes (`src/live_mode/pty_session.rs`, lines 340–380) and replaces a valid Tab with a completion suffix (`pty_session.rs`, lines 806–834). The plan otherwise correctly says not to add a generic PTY overlay or make prediction completion block input (§8, lines 374–377 and §6 Phase 2, line 242).

**Correction/test:** Define byte-exact preservation for pass-through events and assert the existing correction/completion transforms separately as one expected logical edit, with no duplicate output. This avoids a test interpreting the invariant as forbidding the repository's existing intentional correction/completion paths.
