# Glide Predictive Typing Strategy — repository architecture

## 1. Verified baseline and architectural constraints

### Takeaway

Glide already has conservative, local typo correction, a single-candidate word completion path, a bounded line tracker, and a separate zsh widget integration. It does not yet have live-as-you-type prediction, phrase generation, a selectable suggestion list, or persistent personalization; the generic PTY wrapper also has no safe generic surface for drawing an inline preview over an arbitrary child TUI.

### Cited Findings

- The documented product is a macOS terminal wrapper: `glide exec` starts a child in a private PTY, and eligible misspellings are corrected when Space is pressed. The README says the app runs locally and uses macOS spelling services. — `README.md:3-9`, `README.md:13-14`, `README.md:48-62`
- `glide exec` acquires raw terminal mode, creates a PTY, spawns the child, then runs one input event loop and a separate output-copy thread. — `src/live_mode/pty_session.rs:27-40`, `src/live_mode/pty_session.rs:54-80`, `src/live_mode/pty_session.rs:137-148`, `src/live_mode/pty_session.rs:194-254`
- Host input arrives as byte batches (up to 256 bytes) and is parsed into semantic actions while retaining the original bytes. Printable ASCII, Tab, Space, Enter, Backspace, Left, Right, Delete, Home, and End are recognized; unrecognized input conservatively becomes `Unknown`. Up/Down are not currently recognized as navigation actions. — `src/live_mode/input_parser.rs:18-43`, `src/live_mode/input_parser.rs:45-71`, `src/live_mode/input_parser.rs:142-157`, `src/live_mode/input_parser.rs:307-322`, `src/live_mode/input_parser.rs:397-453`
- The parser forwards incomplete/unknown input rather than interpreting it as text. Bracketed paste is consumed as an `Unknown` event, and non-ASCII UTF-8 bytes also fail the printable-ASCII case. These paths make the tracked line untrusted. — `src/live_mode/input_parser.rs:220-239`, `src/live_mode/input_parser.rs:307-322`, `src/live_mode/pty_session.rs:401-414`
- `LineTracker` models a character vector and cursor only while input remains trusted. Its prediction-facing accessors expose an ASCII trailing token only at end-of-line, and a bounded preceding context of 256 bytes. Non-ASCII insertion, unknown input, or invalid ranges disable tracking until reset. — `src/live_mode/line_state.rs:1-19`, `src/live_mode/line_state.rs:21-29`, `src/live_mode/line_state.rs:85-141`
- The live Space handler asks the spell engine about the trailing word, erases it with the PTY erase byte if a correction is accepted, writes the replacement plus Space, and updates the tracker. If there is no correction, it forwards the original Space. This lookup runs synchronously in the input event loop. — `src/live_mode/pty_session.rs:319-380`
- Live Tab already tries a context-aware completion for a trusted trailing word and writes only the missing suffix. If no completion exists, it forwards the original Tab bytes and invalidates tracking. — `src/live_mode/pty_session.rs:319-339`, `src/live_mode/pty_session.rs:806-834`
- The generic PTY output thread writes child bytes directly to host stdout and flushes them; Glide does not parse the child screen or coordinate an overlay renderer with child redraws. — `src/live_mode/pty_session.rs:850-897`
- The spell facade exposes accepted single-word correction and single-word completion. Completion candidates are capped at 16 in the native backend; bounded prefixes and candidates are ASCII words of at most 64 bytes. — `src/spell.rs:85-105`, `src/spell.rs:133-160`, `src/spell.rs:289-331`, `src/spell/completion_policy.rs:3-6`, `src/spell/completion_policy.rs:71-87`, `src/spell/native_backend.rs:218-270`
- Autocorrection is deliberately stricter than prediction: words are bounded, technical terms and unsafe capitalization are protected, and accepted native suggestions must be ASCII and one or two Damerau-Levenshtein edits away. The exact-correction map is a fixed list. — `src/spell/correction_policy.rs:5-7`, `src/spell/correction_policy.rs:91-163`, `src/spell/correction_policy.rs:175-203`
- Existing contextual ranking is a local, fixed-data n-gram reranker. It only reorders supplied completion candidates in sufficiently long, explicitly coding-related contexts, scoring a candidate from the last one or two context words. It does not enumerate next words or emit multiword phrases. — `README.md:70-77`, `src/spell/completion_ranker.rs:12-23`, `src/spell/completion_ranker.rs:58-92`, `src/spell/completion_ranker.rs:94-99`, `src/spell/completion_ranker.rs:130-218`
- The n-gram table and ranker are bundled and the README says runtime makes no network requests. There is no profile or learning module among the crate's declared modules. — `README.md:70-74`, `src/main.rs:3-6`, `src/spell.rs:6-11`, `src/live_mode.rs:3-7`
- `share/glide.zsh` is a distinct line-editor integration. It can show a ZLE message, validate corrections before editing `BUFFER`, apply a completion on Tab, and fall back to normal shell completion. The live PTY mode does not use this zsh widget surface. — `README.md:150-163`, `share/glide.zsh:188-287`, `share/glide.zsh:391-395`, `share/glide.zsh:571-615`
- The zsh helper invokes the external `glide` binary for checks/suggestions/completions and caches results by exact buffer or prefix/context. A new buffer/prefix misses that cache. The existing interaction is therefore boundary-triggered, not a persistent per-keystroke prediction service. — `share/glide.zsh:342-388`, `share/glide.zsh:405-483`, `share/glide.zsh:519-569`
- Existing tests cover parser byte preservation, line tracking, completion fallback, Space autocorrection, PTY Tab behavior, strict zsh protocol validation, and child input capture. The PTY integration tests are gated to macOS. — `src/live_mode/input_parser.rs:464-599`, `src/live_mode/line_state.rs:144-259`, `src/live_mode/pty_session.rs:1160-1225`, `tests/cli.rs:194-228`, `tests/zsh_protocol.zsh:173-294`
- The package is a Rust binary (not a public library); current runtime dependencies are `base64`, `crossterm`, `libc`, `portable-pty`, and macOS Objective-C/AppKit bindings. — `Cargo.toml:1-23`

### Inferences

- **A generic PTY ghost-text overlay is not safe with the current architecture.** Glide's child owns the terminal display, and an independent output thread forwards its control sequences directly. Writing preview text or cursor movements from the input loop could interleave with child redraws. A generic overlay needs an app/editor-owned surface or a deliberately built terminal compositor; the current line tracker is not a screen model.
- **The tracked line is an input-derived hypothesis, not authoritative child-editor state.** The child can change its input buffer through its own completion/history behavior, while Glide cannot observe that semantic edit from output bytes. Suggestions must be hidden whenever Glide loses trust, and accepted edits must be tightly anchored to the tracker revision/cursor.
- **Per-keystroke prediction changes the latency architecture.** Current native spell/completion lookups are synchronous on Space/Tab. Doing them on each character would delay input forwarding. `SpellEngine` also owns `RefCell` caches and a native backend (`src/spell.rs:12-15`, `src/spell.rs:85-105`, `src/spell/native_backend.rs:114-152`), so it cannot simply be shared across threads; a separate worker/backend and AppKit threading constraints need an explicit macOS spike.
- **Wispr Flow source identity is not represented in Glide's input events.** Glide observes terminal bytes and recognized escape sequences, not whether a byte came from a physical keyboard or dictation software. If Flow inserts ordinary keystrokes, Glide cannot distinguish those from typing. If it uses bracketed paste, the current parser marks the line unknown and suspends tracking. Do not infer input source from burst timing or silently change correction behavior.
- **The current autocorrection policy should remain separate from prediction ranking.** Personal preferences can rerank explicit suggestions and a personal vocabulary can protect known terms, but a learned preference should not weaken the existing correction distance/capitalization checks or silently broaden automatic edits.

### Gaps

- Repository inspection cannot establish exactly how the installed Wispr Flow version targets terminal input (ordinary keystrokes, paste, accessibility insertion, or another path). Validate this with independent product research and a real macOS test before promising automatic mode switching.
- The source does not establish whether `NSSpellChecker` completion APIs are safe and responsive on a background thread. Confirm Objective-C ownership/thread requirements before selecting the worker design.
- The repo has no product dataset or measured latency/acceptance baseline for predictive suggestions. Thresholds below are proposed launch gates, not existing Glide performance claims.

## 2. Concrete product and architecture plan

### Takeaway

Keep the current typo-correction path intact, add a separate candidate/personalization layer, and render predictions only through a surface that owns the input buffer. For the generic `glide exec` path, do not draw an inline overlay until a supported child-app adapter exists; keep the first predictive UI in the existing ZLE integration or in a specifically supported editor surface.

### Cited Findings

- Glide already has a stable separation between line state, PTY lifecycle, native spelling, correction policy, completion policy/ranking, and protocol output. — `src/live_mode.rs:3-7`, `src/spell.rs:6-11`, `README.md:186-187`
- The zsh integration owns `BUFFER`/`CURSOR`, can redisplay after edits, uses `zle -M` for visible hints, and preserves ordinary completion on no-result paths. — `share/glide.zsh:391-395`, `share/glide.zsh:473-483`, `share/glide.zsh:485-517`, `share/glide.zsh:571-602`
- The PTY handler currently treats Tab as an interception point, while Right is recognized and otherwise forwarded as a normal cursor action. — `src/live_mode/pty_session.rs:319-339`, `src/live_mode/pty_session.rs:386-414`, `src/live_mode/input_parser.rs:142-157`
- The shell correction protocol is intentionally strict: the zsh consumer checks framing, base64, offsets, originals, and reconstructed output before applying changes. — `share/glide.zsh:127-185`, `share/glide.zsh:188-287`

### Inferences

**Recommended module boundaries**

1. **`src/suggestions/` (new pure orchestration layer):** Define `SuggestionRequest`, `Suggestion`, `SuggestionKind` (`Correction`, `WordCompletion`, `NextWord`, `Phrase`), and a bounded `suggest(request, profile) -> Result<Vec<Suggestion>, _>` API. Return candidates with explicit replacement/insertion ranges and provenance; keep ranking separate from edit application. Limit displayed candidates (for example, top three) and keep all input/candidate lengths bounded.
2. **Reuse, do not replace, `src/spell/`:** Keep `accepted_suggestion` and `accept_suggestion` as the autocorrection authority. Add a candidate-list API over `SpellBackend` for typed-word predictions; current completion already exposes up to 16 candidates. Extend the static model or add a new indexed local lexicon for next-word/phrase candidates, since the current ranker only scores candidates it is handed. Preserve technical-term protections and capitalization handling.
3. **`src/personalization/` (new):** Add a versioned, local-only profile store with (a) explicit personal vocabulary/ignored words and casing, and (b) bounded preference weights learned from explicit accepts, alternative selection, and dismissal. Store accepted token/candidate relationships or compact counters rather than full prompt lines by default. Make learning opt-in, provide disable/clear controls, and write atomically. Use personal vocabulary to suppress autocorrection; use preferences only to rerank candidates.
4. **`src/live_mode/suggestion_state.rs` (new):** Add a monotonically increasing line revision and a `SuggestionState` containing the candidate set, selected index, anchor range/cursor, and revision. Accept only if the visible candidate still matches the current trusted snapshot. Workers can return results but must never write bytes or terminal output themselves.
5. **`src/live_mode/line_state.rs`:** Add a bounded `LineSnapshot` suitable for both (a) a trailing partial word and (b) a completed word / trailing-space context for next-word prediction. Preserve the existing trust rule: unknown/paste/non-ASCII/mid-line states hide suggestions rather than guessing. Include revision, cursor, replacement range, prefix, and bounded context.
6. **`src/live_mode/input_parser.rs` / `pty_session.rs`:** Add Up/Down classification only if an active suggestion menu needs cycling. Keep Tab as “accept current suggestion” only while a fresh candidate is visibly active; otherwise retain today's completion/fallback behavior. Right can accept an inline candidate only at its matching end-of-line anchor; otherwise forward the original Right bytes. Never consume a key on a no-suggestion or stale-suggestion path. If multiple candidates are shown, Up/Down cycle only while that menu is active; otherwise preserve child semantics and invalidate tracking when Glide cannot model the edit.
7. **Presentation adapters, not a universal PTY overlay:** Add a ZLE presentation adapter first, because it owns the editable buffer and already has a hint/redisplay mechanism. For `glide exec`, add per-app adapters only where an explicit integration protocol or editor-owned status surface is available. If an adapter is absent, do not display a ghost suffix by writing terminal escape sequences over the child TUI.
8. **Prediction scheduling:** Coalesce changes to the latest line revision and debounce until a short idle window; query only for trusted, eligible contexts. Keep input forwarding on the hot path and return candidate results asynchronously if the native backend permits it. Use a single bounded/latest-only work slot, discard stale results, and apply the repository's cleanup deadlines; first verify isolated `NSSpellChecker` ownership/threading. If that is not supported, keep native lookups explicit (Tab/Space) and use only a measured, pure-Rust local predictor for live previews.
9. **Wispr coexistence:** Treat dictation as another input source with no automatic source detection. Preserve existing behavior when no mode toggle is requested. Offer a user-controlled “manual corrections / dictation” mode if dictated text should not be auto-corrected, while leaving explicit Tab acceptance available. A toggle must be configurable and tested against the target terminal's key protocol; do not bind a key that Glide cannot reliably distinguish from child input. For paste-marked dictation, remain conservative and resume only after the tracker can be re-established.
10. **Protocol boundary:** Keep the existing `MESSAGE`/`APPLY`/`APPLY64` format unchanged for corrections. If a shell widget needs multiple candidates or phrases, introduce a separate versioned suggestion response (phrase payloads need unambiguous encoding), validate the entire response before changing `BUFFER`, and extend hostile-protocol tests. Do not overload the current single `COMPLETION <word>` record with arbitrary phrase text.

**Interaction contract**

- After each trusted text edit, update the tracker, bump revision, and schedule prediction without delaying forwarding of the original input bytes.
- Render a preview only through an editor-owned adapter and only for the current revision. On a non-accept edit, cursor move, unknown input, paste, or line reset, dismiss it immediately.
- `Tab` accepts the currently selected visible candidate (word, next word, or phrase) only if the anchor/revision still matches. If it does not, preserve today's completion behavior, including forwarding original Tab bytes when Glide has no completion.
- Right-arrow may accept the current inline preview when at the exact end anchor; otherwise it remains the child's Right-arrow. The acceptance write updates the tracker from the candidate's edit range and does not also forward the consumed key.
- Space remains the immediate typo-correction boundary. Prediction should not auto-apply a next word or phrase. No profile signal may turn a low-confidence prediction into an automatic correction.
- Separate voice and keyboard mode only by explicit user choice until Wispr Flow exposes a reliable source marker that Glide can observe.

### Gaps

- Decide the initial product surface: shell prompt via ZLE, one named terminal AI tool with an adapter, or generic `glide exec`. A generic child-app ghost UI cannot be promised from the current source boundaries.
- Decide whether learning is opt-in and what user controls are required (vocabulary add/remove, forget profile, disable learning). This affects file format and UX but not the boundaries above.
- Confirm whether phrase prediction means next word, a multiword continuation, or both. The current model directly supports neither candidate enumeration nor multiword phrase output.

## 3. Phased implementation and validation plan

### Takeaway

Ship this in gates: first validate the terminal/Wispr and native-thread constraints, then build pure candidate and profile APIs, then add editor-owned presentation and explicit acceptance, and only then add broader PTY/app adapters. Protect the current guarantees—input bytes forwarded once, conservative auto-correction, and bounded cleanup—through every phase.

### Cited Findings

- Repository requirements explicitly protect single forwarding, conservative tracker invalidation, bounded PTY cleanup, and local spell policy; the current live path already has tests for partial writes, Tab fallback, correction erasure, and child lifecycle behavior. — `src/live_mode/input_parser.rs:485-599`, `src/live_mode/pty_session.rs:1147-1225`, repository `AGENTS.md` critical contracts
- Contributor checks include format, locked tests, Clippy, zsh syntax/protocol tests, and diff checks. — repository `AGENTS.md` verification; `README.md:174-187`
- The existing macOS PTY integration harness can send input through a real PTY and capture exactly what the child receives. — `tests/cli.rs:194-258`, `tests/cli.rs:260-352`

### Inferences

**Phase 0 — feasibility spikes (no product behavior change)**

- Verify Wispr Flow's terminal insertion mode on the supported macOS/terminal matrix: ordinary keystrokes versus bracketed paste or another path; record which event sequences Glide actually receives. Verify whether `NSSpellChecker` can run on a dedicated worker and measure cold/warm word-completion latency. Confirm the chosen first UI surface can show and clear previews without colliding with child output.
- **Exit criteria:** documented input-mode result for each tested Flow path; no claim of automatic keyboard/dictation detection unless a stable marker is observed; native worker feasibility confirmed or an explicit synchronous/pure-Rust fallback selected.

**Phase 1 — candidate engine and personalization, no live UI**

- Add deterministic fake-backend tests for ranked correction, word, next-word, and phrase candidates; bound requests, contexts, candidate count, and persisted profile size. Add versioned local profile tests for explicit acceptance, dismissals, vocabulary protect/forget, atomic updates, malformed data, and no prompt-text persistence by default. Keep correction-policy tests unchanged and add proof that preference weights cannot relax autocorrection.
- Build an offline evaluation set of prompt-like technical text with held-out examples. Report correction precision/recall and prediction top-1/top-3/MRR against the existing native-first and frequency-only baselines. Do not claim a prediction-quality result until this corpus exists.
- **Proposed exit criteria:** automatic correction precision at least 99.5% on a frozen, reviewed 1,000-token held-out set before any policy expansion; personalized ranking changes after explicit feedback but never changes the autocorrection acceptance rule; profile remains local and contains no full prompt lines by default.

**Phase 2 — trusted snapshots and explicit acceptance**

- Add revisioned snapshots and candidate anchors; implement stale-result rejection and key semantics behind the current event loop. Start with `Tab` acceptance and the existing Right-arrow recognition. Add Up/Down only for an active multi-candidate selector. Keep empty/stale-candidate behavior byte-for-byte compatible with today's forwarding/completion path.
- Extend parser and PTY unit tests for every supported arrow encoding, partial escape sequences, no-result fallback, stale revisions, mid-line cursor position, Backspace/edit dismissal, replacement ranges, and partial-write invalidation. Extend the PTY harness to assert every input byte reaches the child exactly once unless it is an accepted suggestion key.
- **Proposed exit criteria:** zero byte loss or duplication in fixtures; zero keys consumed without a current visible candidate; 100% of stale suggestions rejected; child exit status, output forwarding, terminal restoration, and bounded cleanup regressions remain zero.

**Phase 3 — editor-owned preview and low-latency prediction**

- Implement the first preview only in a supported line editor (recommended first: `share/glide.zsh`, which already owns `BUFFER` and `CURSOR`). Benchmark a persistent local prediction service against per-keystroke process invocation; the current shell cache is only exact-input caching. If a persistent helper is needed, use a local stdio protocol rather than a network listener, bound messages, and validate every response before `BUFFER` mutation.
- Add zsh widget tests for preview display/clear, Tab and Right acceptance, alternative selection, original shell completion fallback, multiline buffers, cursor-in-middle cases, malformed/oversized protocol replies, and unchanged buffer on errors. Keep correction protocol tests intact.
- **Proposed exit criteria:** p95 preview availability under 100 ms on a documented target Mac, and no more than 5 ms p95 added input-forwarding latency versus the existing `glide exec` baseline. Prediction runs off the input hot path; stale responses never render. If these targets fail, reduce candidate work or limit the feature to explicit Tab instead of blocking keystrokes.

**Phase 4 — per-app PTY adapters and Wispr pilot**

- Add a PTY presentation adapter only for a named child app with a documented buffer/status integration. Serialize all Glide-originated UI through a single output owner if an adapter requires terminal rendering; do not let an independent renderer race the child output thread. Keep generic children on the existing no-overlay path.
- Test Wispr and keyboard sessions separately and interleaved: correction enabled/disabled mode, dictation punctuation and casing, paste behavior, accepted and rejected suggestions, return to keyboard typing, and recovery after unknown input. Use actual focused-terminal input rather than inferred timing heuristics.
- **Proposed exit criteria:** no child-screen corruption in scripted redraw/resize tests; no unintended correction in the user-selected manual/dictation mode; all accepted text is what the child receives; profile learning records only explicit feedback events and can be cleared.

**Ongoing benchmark and regression metrics**

- Track p50/p95 candidate latency (cold and warm), added input-forward latency, stale-result rate, correction precision/recall, prediction top-1/top-3/MRR, suggestion accept/dismiss rate, and profile size. Compare model changes to the frozen offline test set and a frequency-only baseline.
- Keep `cargo fmt --check`, `cargo test --locked`, `cargo clippy --all-targets -- -D warnings`, `zsh -n share/glide.zsh`, `zsh -f tests/zsh_protocol.zsh`, and `git diff --check` as gates; run real macOS PTY tests for behavior involving AppKit, Wispr, or terminal UI.

### Gaps

- The accuracy and latency thresholds above are proposed release goals; hardware, corpus, and baseline measurements have not been gathered in this repository analysis.
- Real Wispr/terminal UX, preview appearance, and child-TUI redraw safety require hands-on macOS verification and cannot be established from unit tests alone.
