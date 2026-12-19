# Predictive Typing Engine — Architecture Synthesis

## Decision summary

**Keep the correction engine and its wire contract as they are. Add a crate-private, typed suggestion layer beside `spell`, then let host adapters transport and present those results without giving a predictor authority to edit or execute text.** A request must name exactly one operation—correction, prefix completion, next word, or phrase—and each returned candidate must carry an edit kind, an exact source anchor, and the request/revision identity it belongs to.

The first UI remains **provisionally ZLE**, because it owns the shell's real `BUFFER` and `CURSOR`. `glide exec` remains a conservative PTY byte transformer, not a generic ghost-text renderer. An IMK integration remains a separate future app/input-source product. These host and transport choices are not final until the open terminal, ZLE, and IMK experiments answer the evidence questions in §8.

This is a repository synthesis, not a source change. Labels used below:

- **Verified** — present in the inspected checkout and cited to the codebase map and source.
- **Proposed** — a design seam or behavior that does not exist yet.
- **Provisional** — a proposal that the pending host/latency research can change.

## 1. Verified baseline and non-negotiable boundaries

### Existing APIs and behavior

- **Verified:** Glide is a Rust 2021 binary with a `[[bin]]` target and no library target. `main.rs` uses private `mod` declarations. `SpellEngine`, its methods, `SpellBackend`, and the CLI command type are `pub(crate)` or narrower; they are internal crate seams, not a supported public Rust API. Do not describe a new module as an exported library or service. ([codebase-map.md §1, L11, L15, L40](codebase-map.md#L11-L40); [`Cargo.toml:1-23`](../../Cargo.toml#L1-L23); [`src/main.rs:3-6`](../../src/main.rs#L3-L6); [`AGENTS.md:5-10`](../../AGENTS.md#L5-L10))
- **Verified:** The current `SpellEngine` owns `RefCell<HashMap<...>>` caches and exposes `check`, `suggest_prompt`, `suggest_prompt_word`, and one-result completion methods. Its existing `suggest_prompt` is a legacy correction-or-completion path: it can return the correction protocol or `COMPLETION <word>`. Keep that command's output and existing callers stable; do not make it the general prediction API. ([codebase-map.md §1, L13-L15](codebase-map.md#L13-L15); [`src/spell.rs:85-111`](../../src/spell.rs#L85-L111); [`src/spell.rs:162-163`](../../src/spell.rs#L162-L163); [`src/spell.rs:248-331`](../../src/spell.rs#L248-L331))
- **Verified:** Correction authority is `correction_policy`: bounded eligible words, exact mappings, protected terms, capitalization rules, and edit-distance acceptance. `check` returns only accepted corrections. Prediction ranking or personalization must not relax that policy. ([codebase-map.md §1, L17](codebase-map.md#L17); [`src/spell/correction_policy.rs:5-89`](../../src/spell/correction_policy.rs#L5-L89); [`src/spell/correction_policy.rs:165-203`](../../src/spell/correction_policy.rs#L165-L203))
- **Verified:** Completion is a separate policy: at most 64 bytes per word, 16 native candidates, and 256 bytes of context; eligible prefixes and candidates are ASCII letter/apostrophe strings, and a valid completion is a strict prefix extension. `completion_ranker::rank_candidate` reranks a bounded list it is given; it does not enumerate next words or phrases. Keep the existing one-result completion behavior unchanged. ([codebase-map.md §1, L19](codebase-map.md#L19); [codebase-map.md §1, L52](codebase-map.md#L52); [`src/spell/completion_policy.rs:3-6`](../../src/spell/completion_policy.rs#L3-L6); [`src/spell/completion_policy.rs:71-110`](../../src/spell/completion_policy.rs#L71-L110); [`src/spell/completion_ranker.rs:58-92`](../../src/spell/completion_ranker.rs#L58-L92))
- **Verified:** `SpellBackend` already has native correction calls and list-returning prefix-completion calls; the macOS backend caps and validates completion results. Its checker resources are lazily owned and closed by `NativeBackend`. This is a useful lexical source, but it does not establish a safe worker-thread contract. ([codebase-map.md §1, L21, L54](codebase-map.md#L21-L21); [`src/spell/native_backend.rs:10-35`](../../src/spell/native_backend.rs#L10-L35); [`src/spell/native_backend.rs:133-160`](../../src/spell/native_backend.rs#L133-L160); [`src/spell/native_backend.rs:218-282`](../../src/spell/native_backend.rs#L218-L282))
- **Verified:** `TextSpan` and `Correction` are UTF-8 byte-range types. The correction serializer emits ordered `MESSAGE` records followed by `APPLY` and authoritative `APPLY64`; `apply_corrections` validates ordered, non-overlapping ranges and exact original text. Empty `glide check` output means no corrections. These semantics remain correction-only and unchanged. ([codebase-map.md §1, L23](codebase-map.md#L23); [codebase-map.md §1, L37](codebase-map.md#L37); [`src/spell/protocol_report.rs:14-61`](../../src/spell/protocol_report.rs#L14-L61); [`src/spell/protocol_report.rs:64-97`](../../src/spell/protocol_report.rs#L64-L97); [`AGENTS.md:33-37`](../../AGENTS.md#L33-L37))
- **Verified:** PTY line state is an input-derived hypothesis. It accepts only known supported edits, invalidates on unknown/non-ASCII/paste paths, and exposes a trusted trailing ASCII word/context only at line end. The child owns its editor and display; child output is copied through rather than composed with a Glide overlay. ([codebase-map.md §1, L25, L27](codebase-map.md#L25-L27); [`src/live_mode/line_state.rs:13-19`](../../src/live_mode/line_state.rs#L13-L19); [`src/live_mode/line_state.rs:21-140`](../../src/live_mode/line_state.rs#L21-L140); [`src/live_mode/pty_session.rs:850-898`](../../src/live_mode/pty_session.rs#L850-L898))
- **Verified:** ZLE is a distinct shell adapter. It reads and changes the real `BUFFER`/`CURSOR`, invokes `glide complete` synchronously on cache misses, applies the current completion to `BUFFER`, and falls back to a hard-coded `expand-or-complete`. It has no `POSTDISPLAY` preview today. ([codebase-map.md §1, L42](codebase-map.md#L42); [`share/glide.zsh:405-483`](../../share/glide.zsh#L405-L483); [`share/glide.zsh:571-615`](../../share/glide.zsh#L571-L615))

### Contracts to preserve

1. Leave `SpellEngine::check`, its correction policy, and `MESSAGE` / `APPLY` / `APPLY64` unchanged. The new typed-suggestion response is a different API and a different protocol.
2. Leave `complete` and `suggest` behavior stable. In particular, do not overload `COMPLETION <word>` with multiple candidates, Unicode payloads, or phrases.
3. Keep suggestion generation separate from application. An accepted candidate is an edit proposal, not permission to execute, submit, or silently change the line.
4. Keep byte offsets tied to the exact immutable UTF-8 request snapshot, with an exclusive end. Each adapter must convert its own native cursor units explicitly and validate at its boundary.
5. Unknown or stale state means no candidate and no consumed key. PTY bytes continue to be forwarded once, and PTY lifecycle/terminal-restoration guarantees remain unaffected. ([`AGENTS.md:25-37`](../../AGENTS.md#L25-L37); [codebase-map.md §3, L100-L110](codebase-map.md#L100-L110))

## 2. Proposed core model: one operation per request

**Proposed:** Add a pure crate-private `suggestions` orchestration layer. Model operation type with an enum and use mode-specific candidates so a prefix extension cannot be mistaken for a correction and a phrase cannot be mistaken for a word completion. A request asks for one kind; a batch contains zero or more candidates of only that kind.

This operation split follows the strategy report's four-job distinction and the algorithm note's separation of detection, candidate generation, ranking, and permission to apply; the repository architecture note likewise recommends a distinct suggestion/presentation layer rather than a replacement correction engine. ([prior strategy report, L9-L11, L29-L32](../../reports/Glide%20Predictive%20Typing%20Strategy.md#L9-L32); [glide-architecture.md, L50-L68](../Glide%20Predictive%20Typing%20Strategy/glide-architecture.md#L50-L68); [correction-algorithms.md, L7-L25](../Glide%20Predictive%20Typing%20Strategy/correction-algorithms.md#L7-L25))

```rust
// Illustrative crate-private API; these declarations do not exist yet.
pub(crate) enum SuggestionKind {
    Correction,
    PrefixCompletion,
    NextWord,
    Phrase,
}

pub(crate) struct SuggestionRequest<'a> {
    pub(crate) request_id: u64,
    pub(crate) revision: u64,
    pub(crate) cursor_byte: usize,
    pub(crate) buffer_len_bytes: usize,
    pub(crate) task: SuggestionTask<'a>,
}

pub(crate) enum SuggestionTask<'a> {
    Correction { original: &'a str, range: Range<usize> },
    PrefixCompletion {
        prefix: &'a str,
        context: &'a str,
        range: Range<usize>,
    },
    NextWord { context: &'a str, at: usize },
    Phrase { context: &'a str, at: usize },
}

pub(crate) struct TextEdit {
    /// UTF-8 byte range in the exact host buffer snapshot; end is exclusive.
    pub(crate) range: Range<usize>,
    /// Exact text expected at `range`; empty for a zero-width insertion.
    pub(crate) expected: String,
    /// Exact replacement/insert text. Separators are explicit, not inferred by UI.
    pub(crate) replacement: String,
}

pub(crate) enum Suggestion {
    Correction { edit: TextEdit },
    PrefixCompletion { edit: TextEdit },
    NextWord { edit: TextEdit },
    Phrase { edit: TextEdit, token_count: u8 },
}

pub(crate) struct RankedSuggestion {
    pub(crate) suggestion: Suggestion,
    pub(crate) source: CandidateSource,
    /// Stable order only; do not expose an uncalibrated model score as confidence.
    pub(crate) rank: u8,
}

pub(crate) struct SuggestionBatch {
    pub(crate) request_id: u64,
    pub(crate) revision: u64,
    pub(crate) kind: SuggestionKind,
    pub(crate) candidates: Vec<RankedSuggestion>,
    pub(crate) abstain: Option<AbstainReason>,
}

pub(crate) fn suggest<B: SpellBackend>(
    spell: &SpellEngine<B>,
    request: SuggestionRequest<'_>,
    cancel: &CancellationToken,
) -> Result<SuggestionBatch, SuggestionError>;
```

**Shape rules (proposed):**

| Kind | Source anchor and edit meaning | Authority / UI rule |
|---|---|---|
| `Correction` | Non-empty exact token range; `expected` is that original token and `replacement` is one policy-approved spelling. | Call the existing `suggest_prompt_word`/`check` path; do not introduce a second correction threshold. Existing Space/Enter autocorrection remains its own behavior. A predictive adapter may display this as a replacement proposal but must not auto-apply it. |
| `PrefixCompletion` | Exact active prefix range; replacement is the full completed word and must preserve every typed byte/character as a strict extension. | Reuse current eligibility, capitalization, context, and candidate validation. Render only a suffix if the host supports it; never submit a full word as a correction. |
| `NextWord` | Zero-width insertion exactly at the captured cursor/boundary; replacement is the exact word text (including any required separator). | Requires a token boundary. Explicit acceptance only. |
| `Phrase` | Zero-width insertion at the captured cursor/boundary; replacement is a bounded multi-token continuation, with an explicit token count. | Explicit acceptance only. Never treat as grammar correction, execution, or line submission. |

The same `TextEdit` can support validation, but `Suggestion`'s enum variant preserves behavior and validation rules by kind. The adapter verifies the source slice equals `expected`; correction/prefix edits require a valid non-empty range, while next-word/phrase edits require a zero-width range at the requested cursor. All offsets are UTF-8 bytes in the original host snapshot. A ZLE character index or an IMK `NSRange` must not be copied directly into this field. ([codebase-map.md §1, L23, L35, L37](codebase-map.md#L23-L37); [prediction-engine.md §3, L82-L131](prediction-engine.md#L82-L131))

`Correction` here is a **new suggestion variant**, not `spell::protocol_report::Correction`. It can only be populated from the old policy-approved result. `AbstainReason` should make `NoCandidates`, `ProtectedContext`, `LowMargin`, `UntrustedSnapshot`, `UnsupportedInput`, and `BudgetExceeded` ordinary empty-result outcomes. Invalid ranges, wrong-mode candidates, or malformed provider output fail validation and are not serialized.

## 3. Crate-private seams and candidate providers

### Module boundary

**Proposed layout:**

```text
src/main.rs                         // add private `mod suggestions;` only if a CLI surface ships
src/suggestions.rs                  // request/batch types and orchestration facade
src/suggestions/
  model.rs                          // SuggestionKind, Suggestion, TextEdit, source and abstain types
  validation.rs                     // mode-specific bounds and source-anchor validation
  providers.rs                      // provider trait and bounded merge/dedup
  local_ngram.rs                    // later deterministic next-word / phrase enumerator
  protocol.rs                       // separate versioned request/reply codec, if process transport ships
  scheduler.rs                      // latest-only work and cancellation, only if async is needed
  profile.rs                        // later opt-in local preference store; not phase 1
```

Keep the module private in `main.rs`, following the existing binary structure. The suggestion layer may call existing `SpellEngine` crate-visible methods. Add one narrow crate-private candidate-list seam for prefix UI only if multiple prefix choices are needed; do not change `complete_prompt_word[_in_context] -> Option<String>`. The existing native trait already returns a candidate list. If the new sibling module needs a generic fake-backend test seam, re-export `SpellBackend` as `pub(crate)` from `spell.rs` or put that bridge inside `spell`; do not make it public API. ([codebase-map.md §1, L15, L21, L34-L36](codebase-map.md#L15-L36); [`src/spell.rs:85-111`](../../src/spell.rs#L85-L111); [`src/spell/native_backend.rs:10-35`](../../src/spell/native_backend.rs#L10-L35))

### Provider responsibilities

- **Correction provider:** adapts `SpellEngine::suggest_prompt_word` or a validated `CheckReport` correction into a typed edit. It does not choose a new policy or accept profile preferences as correction authority.
- **Prefix provider:** asks the existing native backend for its bounded list, retains strict prefix/case/range checks, and feeds candidates to a new suggestion-list ranker if alternatives are shown. Existing `completion_ranker::rank_candidate` remains a one-candidate completion reranker; do not repurpose it as next-word generation.
- **Next-word/phrase provider:** new deterministic local candidate source. A bounded trie can enumerate prefix words; a word n-gram/index must enumerate likely followers. Existing bundled n-gram data only reranks supplied completions, so it is not a next-word provider. Keep model assets and phrase generation out of the first engine change until the deterministic fixture baseline and data provenance are decided. ([codebase-map.md §1, L19](codebase-map.md#L19); [codebase-map.md §1, L21](codebase-map.md#L21); [codebase-map.md §2, L73-L76](codebase-map.md#L73-L76); [prediction-engine.md §1-2, L21-L25, L36, L55-L60](prediction-engine.md#L21-L60))
- **Ranking:** merge/deduplicate only after each provider has applied its local cap and validity checks. Preserve deterministic tie order. Record source/rank for diagnosis; do not label a raw n-gram or model score as probability or calibrated confidence.
- **Policy:** decides eligibility, kind-specific output bounds, and abstention. Keep it separate from provider enumeration and from adapter application.
- **Profile:** not included in the initial engine. A future local profile may rerank visible results or suppress known terms, but cannot change automatic correction eligibility. Give it its own versioned storage, explicit opt-in, deletion/reset, and tests. ([prior strategy report, L31-L39](../../reports/Glide%20Predictive%20Typing%20Strategy.md#L31-L39); [prior strategy report, L53-L57](../../reports/Glide%20Predictive%20Typing%20Strategy.md#L53-L57); [codebase-map.md §2, L75, L86](codebase-map.md#L75-L86))

### Engine/dependency compatibility gate

The completed engine note adds concrete compatibility constraints that should govern any implementation choice:

- **Default direction:** retain `NSSpellChecker` as the macOS lexical source and prefer a small Rust prefix index plus deterministic word n-gram enumeration for next-word/phrase candidates. The existing ranker still only reranks supplied completion candidates. ([prediction-engine.md §2, L36, L42-L47; §2 Inferences, L55-L60](prediction-engine.md#L36-L60))
- **`trie-rs` is an option, not an automatic dependency choice:** version 0.4.2 documents Rust 1.75 testing, Rust 2021, and MIT OR Apache-2.0. That is within the repository's declared Rust 1.78 floor, but the note does not establish current maintenance, compatibility of every transitive feature, or Glide build/test success. Compare it with a small internal trie before adopting it. ([prediction-engine.md §2, L45](prediction-engine.md#L45); [prediction-engine.md §2, L57](prediction-engine.md#L57); [prediction-engine.md §3, L166](prediction-engine.md#L166); [`Cargo.toml:1-5`](../../Cargo.toml#L1-L5))
- **Do not add `symspell_rs` 6.8.4 at the current MSRV:** its published metadata declares Rust 1.91, as does 7.0.1; both exceed Glide's Rust 1.78 floor. Keep SymSpell as an algorithm/quality benchmark or consider a Glide-compatible implementation only if evaluation finds a candidate-recall gap. Any dictionary/index data has its own provenance and license review. ([prediction-engine.md §2, L44](prediction-engine.md#L44); [prediction-engine.md §2, L59](prediction-engine.md#L59); [prediction-engine.md §3, L167](prediction-engine.md#L167); [`Cargo.toml:1-5`](../../Cargo.toml#L1-L5))
- **Do not conflate Qwen artifacts and metrics:** the 77.7 HumanEval-FIM result is for the Qwen2.5-Coder-0.5B **base** model; the 491 MB Q4_K_M file size is for the official **Instruct** GGUF repository. Neither result measures Glide prompt completion. Any Qwen experiment must name the exact artifact/task and remain optional, local, acceptance-only, and gated on prompt-specific quality, cold/warm latency, memory/download size, licensing, and runtime compatibility. `llama-cpp-2` 0.1.161 does not declare `rust-version`, so Rust 1.78 compatibility is unverified. ([prediction-engine.md §2, L51-L53](prediction-engine.md#L51-L53); [prediction-engine.md §2, L60, L64-L66](prediction-engine.md#L60-L66); [prediction-engine.md §3, L168](prediction-engine.md#L168); [prior strategy report, L25](../../reports/Glide%20Predictive%20Typing%20Strategy.md#L25))

These corrections affect provider selection and later model experiments, **not API visibility**: `SuggestionRequest`, `SuggestionBatch`, providers, and any bridge remain proposed and crate-private in the current binary. Neither a crate dependency nor an IMK host turns the present target into a public Rust library. ([codebase-map.md §1, L11, L15, L40](codebase-map.md#L11-L40); [prediction-engine.md §3, L76-L82](prediction-engine.md#L76-L82))

## 4. Transport: keep the old protocol and add a separate envelope

**Verified:** the current correction protocol has no representation for alternatives or phrases; ZLE validates its entire correction response before mutating `BUFFER`. The existing `COMPLETION <word>` record is a single ASCII word. ([codebase-map.md §1, L23](codebase-map.md#L23); [codebase-map.md §1, L42](codebase-map.md#L42); [`share/glide.zsh:127-287`](../../share/glide.zsh#L127-L287); [`share/glide.zsh:405-483`](../../share/glide.zsh#L405-L483))

**Proposed:** add a distinct, versioned stdio request/reply for the new `SuggestionBatch`. A possible line-oriented v1 response is:

```text
GLIDE-SUGGESTIONS/1 <request-id> <revision> <kind>
CANDIDATE <ordinal> <kind> <start-byte> <end-byte> <expected-b64-or-> <replacement-b64>
...
END <candidate-count>
```

`expected-b64-or-` uses `-` for the empty expected string; the replacement is always encoded, so spaces, punctuation, and Unicode cannot break framing. The payload is text data only—never shell source. A valid no-result is a complete `END 0` response, not empty output; empty output remains the old `glide check` no-correction meaning. **Provisional:** finalize exact request framing and the base64 decoder path only after the ZLE/terminal transport spike. A JSON or binary frame is acceptable if the shell and native host can validate it completely under the same byte limits.

Protocol validation must finish before candidates enter adapter state: exactly one known header/version, request ID and revision match, candidate kind matches the requested mode, ordinals are unique/ordered, count matches, fields decode canonically to bounded UTF-8, edit ranges fit the captured buffer, expected text matches that exact snapshot, and mode-specific edit rules hold. Unknown records, truncation, duplicate/oversized fields, invalid UTF-8, malformed ranges, or trailing data reject the **entire** response. Never partially display a batch.

If an external command is justified, use a new command such as `glide predict` with a bounded stdin request rather than changing `check`, `suggest`, or `complete`. The same frame could serve either a short-lived invocation or a persistent local helper. Choose one-shot versus helper only after measuring startup and native-call behavior; do not add a network listener or claim a public API. ([codebase-map.md §1, L13](codebase-map.md#L13); [codebase-map.md §1, L23](codebase-map.md#L23); [codebase-map.md §1, L42](codebase-map.md#L42); [codebase-map.md §2, L80](codebase-map.md#L80); [codebase-map.md §2, L92-L94](codebase-map.md#L92-L94); [`Cargo.toml:21-23`](../../Cargo.toml#L21-L23))

## 5. Bounds, cache, cancellation, and stale-result rules

### Initial bounds

Reuse verified lexical limits where the operation matches them; new sequence-model limits are proposals, not existing Glide guarantees.

| Resource | Initial rule | Status |
|---|---:|---|
| Active correction/completion word | 64 UTF-8 bytes; retain current per-kind ASCII eligibility until Unicode behavior is separately designed. | Existing spell/completion cap. |
| Left context | 256 UTF-8 bytes, cut only at a UTF-8 boundary; initially at most 32 normalized tokens. | 256 bytes is existing; 32 tokens is provisional. |
| Native prefix candidates | 16 maximum per provider. | Existing native completion cap. |
| Merged engine candidates | 48 total; display at most 3. | Provisional. |
| Phrase result | At most 4 added tokens and 96 UTF-8 bytes; beam width 8 and 128 expansions/request. | Provisional, from `prediction-engine.md`. |
| Optional neural request | One in-flight request, at most 128 model input tokens and 8 generated tokens; cancel/discard if the revision changes. | Provisional and gated; not part of the initial deterministic engine. |
| In-flight requests | One active/latest request per host session; supersede older work. | Proposed invariant. |
| Total input/response/frame size | Hard cap before allocation; initially derive from bounded context, word, and result limits. Do not truncate a request or result and then apply its offsets. | Exact byte cap must be set with the transport implementation. |

Source of established bounds: [codebase-map.md §1, L17-L21](codebase-map.md#L17-L21), [`src/spell/completion_policy.rs:3-6`](../../src/spell/completion_policy.rs#L3-L6), [`src/spell/native_backend.rs:218-271`](../../src/spell/native_backend.rs#L218-L271). Proposed phrase/search ceilings: [prediction-engine.md §3, L140-L151](prediction-engine.md#L140-L151).

### Cache and scheduler

- Cache only bounded provider output (candidate strings/order), not a ready-to-apply edit or host revision. At each new request, re-anchor cached candidates to the new exact request. Key by kind, exact eligible prefix/context, language/configuration, provider-data version, and profile generation if a profile is later added. Keep this cache in memory and bounded; do not persist prompt text.
- Do not assume the existing `SpellEngine` caches are thread-safe: they are `RefCell`s, and the native checker has lazy Objective-C/AppKit-owned state. Keep calls serialized on their owning thread until the native ownership/thread spike has evidence. A pure-Rust predictor can be evaluated separately for a worker. ([codebase-map.md §1, L15](codebase-map.md#L15); [codebase-map.md §2, L54](codebase-map.md#L54); [`src/spell.rs:85-105`](../../src/spell.rs#L85-L105); [`src/spell/native_backend.rs:133-160`](../../src/spell/native_backend.rs#L133-L160))
- If asynchronous work is needed, use a one-slot/latest-only queue and a cancellation token checked between provider stages. Cancellation is cooperative; a returned result is still discarded unless its request ID and revision are current. A worker only returns candidates; it never writes PTY bytes, ZLE globals, or UI text.
- Bump the host revision and invalidate visible state on every text edit, cursor movement, paste/yank, unknown input, selection/keymap state that affects eligibility, line reset, and relevant configuration change. Require exact current buffer/cursor equality as well as request ID/revision at render and acceptance. The ID prevents an old response from becoming valid after the user edits away and back to identical text.
- On acceptance, verify the adapter still owns the rendered proposal, it is still visible, its request/revision is current, its anchor/cursor is unchanged, and the current source slice equals `expected`. If any check fails, dismiss and take the original key path. No candidate or stale candidate must never consume the key. ([codebase-map.md §2, L73-L80](codebase-map.md#L73-L80); [synthesis-evaluation-gates.md, L15-L19](synthesis-evaluation-gates.md#L15-L19))

## 6. Host adapters use the same result, not the same UI

### ZLE — provisional first presentation host

ZLE can provide an authoritative shell `BUFFER`/`CURSOR`; it is not the text field inside a running AI CLI. For a first preview, limit `POSTDISPLAY` to end-of-buffer candidates, keep `BUFFER` unchanged until explicit acceptance, and use only a Glide-owned display state. Corrections need a replacement hint/list or separate widget rather than pretending a replacement is a suffix. Prefix/next-word/phrase can render as a suffix when the exact anchor permits it.

Do not overwrite a competing nonempty `POSTDISPLAY`; clear only Glide's own suffix/highlight. On acceptance require exact buffer, cursor, revision, request ID, and suffix equality. Keep normal Tab semantics by default; if conditional smart-Tab is offered, save/delegate to the exact prior widget for the active keymap when no current Glide candidate exists. Do not accept another plugin's suffix. These are provisional until real ZLE tests establish hook availability, `POSTDISPLAY` coexistence, and keymap behavior. ([codebase-map.md §1, L42-L44](codebase-map.md#L42-L44); [zle-integration.md §1, L26-L36](zle-integration.md#L26-L36); [zle-integration.md §2, L62-L74](zle-integration.md#L62-L74); [zle-integration.md §3, L91-L123](zle-integration.md#L91-L123); [`share/glide.zsh:571-615`](../../share/glide.zsh#L571-L615))

### `glide exec` PTY live mode — no generic ghost overlay

Keep current Space correction and Tab completion behavior. The PTY adapter may call the same engine only when `LineTracker` supplies a trusted, eligible snapshot. Until the user has a visible supported presentation surface, do not consume a key to accept a hidden next-word/phrase result. A future named child-app adapter may reuse `SuggestionRequest` and `SuggestionBatch` only if it receives authoritative buffer/cursor state from a documented app/editor integration. Do not widen parser trust or screen-scrape a child TUI as a shortcut. ([codebase-map.md §1, L25-L27](codebase-map.md#L25-L27); [codebase-map.md §3, L100-L110](codebase-map.md#L100-L110); [prior strategy report, L41-L43](../../reports/Glide%20Predictive%20Typing%20Strategy.md#L41-L43))

### Future IMK / native app adapter

An IMK host could map a cooperating `NSTextInputClient` session to the same semantic request and candidate types. It must validate the client's actual selected/substring ranges and translate Cocoa UTF-16 ranges to UTF-8 byte ranges before calling or accepting a Rust candidate. Prefer a candidate UI for suggestions; do not use marked text as a generic ghost suffix. Terminal support for composition does not prove that the terminal exposes the TUI's prompt buffer or honors arbitrary replacement ranges.

This is **not** a current adapter/API. Glide has no IMK target, library target, or exported C ABI. An IMK app would require a separately designed Swift/Objective-C host and a deliberate Rust boundary (supported library/C ABI or bounded local helper), plus packaging and release work. ([codebase-map.md §1, L11-L21](codebase-map.md#L11-L21); [codebase-map.md §1, L58-L60](codebase-map.md#L58-L60); [macos-input-method.md, L68-L87](macos-input-method.md#L68-L87); [macos-input-method.md, L106-L121](macos-input-method.md#L106-L121); [macos-input-method.md, L127-L153](macos-input-method.md#L127-L153))

## 7. Phased file ownership and verification map

| Phase | Likely files / owner | Tests and exit condition |
|---|---|---|
| **0 — evidence only; no behavior change** | Research notes and measurement harness. Confirm target surface; measure current `complete` startup/warm latency; test `NSSpellChecker` ownership/threading; test ZLE `POSTDISPLAY` and plugin/keymap behavior; run target terminal + Wispr Flow insertion tests. | Record concrete supported Zsh/terminal/macOS versions, latency distribution, input mode, and failure cases. Do not begin a generic PTY overlay or select a persistent helper before these results. |
| **1 — typed engine core, no transport/UI** | Add `src/suggestions.rs`, `src/suggestions/model.rs`, `validation.rs`, `providers.rs`; a narrow `src/spell.rs` candidate-list/test seam only if required. Keep correction and existing completion methods untouched. | Unit tests with deterministic fake lexical/prediction providers: one-kind-per-request; correction-policy delegation; strict prefix preservation; insertion/replacement anchor rules; byte boundaries; deterministic ranking; abstention; candidate/context/phrase caps; cancellation between stages. Existing spell tests remain unchanged. |
| **2 — separate transport (only if host needs a process boundary)** | Add `src/suggestions/protocol.rs`; add `Predict` parser/dispatch in `src/command_line.rs` and `src/main.rs` only after deciding request framing. Keep `src/spell/protocol_report.rs` unchanged. | Round-trip and hostile-protocol tests for every malformed/truncated/oversized/unknown/stale case; validate complete batch before exposure; zero-result framing; Unicode phrase payload; wrong-kind and anchor rejection. Add `tests/cli.rs` coverage. |
| **3 — ZLE preview and explicit acceptance** | Modify `share/glide.zsh`; extend `tests/zsh_protocol.zsh`; add a real `zsh/zpty` integration test if supported; update README after behavior is accepted. Add `scheduler.rs` only if measurements justify async/persistent work. | Stub tests for malformed/stale/no-result fallback, then real ZLE tests for POSTDISPLAY render/clear, keymap/widget delegation, cursor-in-middle, burst/out-of-order responses, plugin coexistence/load order, and unload/rebind. Tab fallback must preserve the prior widget; no stale proposal is displayed or accepted. ([codebase-map.md §1, L44](codebase-map.md#L44); [codebase-map.md §2, L74](codebase-map.md#L74)) |
| **4 — opt-in personalization, later** | Add `src/suggestions/profile.rs` (or a deliberately chosen sibling profile module), storage and explicit controls. Do not put profile logic in `correction_policy.rs`. | Versioning, size bounds, atomic write, malformed-file recovery, explicit accept/reject semantics, no raw prompt-line persistence by default, per-item deletion, export/reset/disable, and proof that profile ranking cannot change automatic-correction eligibility. |
| **5 — PTY-specific/IMK/app adapters or model expansion** | Only after a named supported host is proven. PTY additions stay in `src/live_mode/`; IMK gets a separate app target/build/package and explicit Rust bridge decision. Model/data assets have separate provenance/licensing/release owners. SymSpell and neural runtimes remain disabled/gated until measured value and compatibility are established; do not add `symspell_rs` 6.8.4 at Rust 1.78. | Real host matrix and latency/resource tests; preserve PTY single-forwarding, exit/signal, cleanup, and terminal restoration. For IMK include selected-range/replacement, secure input, IME switching, dictation, packaging, and signing tests. For any model, test the exact model artifact and task; do not transfer the base-Qwen FIM result to the 491 MB Instruct Q4_K_M artifact. No generic TUI compatibility claim. |

Run the narrow tests first, then the repo's required gates: `cargo fmt --check`, `cargo test --locked`, `cargo clippy --all-targets -- -D warnings`, `zsh -n share/glide.zsh`, `zsh -n tests/zsh_protocol.zsh`, `zsh -f tests/zsh_protocol.zsh`, and `git diff --check`. Any PTY lifecycle work also needs real PTY exit/signal/descendant/terminal-restoration exercises. ([`AGENTS.md:49-63`](../../AGENTS.md#L49-L63); [codebase-map.md §1, L44-L46](codebase-map.md#L44-L46))

## 8. Decisions explicitly gated on pending terminal, ZLE, and IMK evidence

These are not resolved by source inspection. The current research notes contain API and repository findings, but direct host behavior is still unverified; let the still-running terminal, ZLE, and IMK research/experiments report evidence before turning these provisional choices into requirements.

| Decision | Evidence still needed | Default until proven |
|---|---|---|
| **First product surface: shell prompt or prompt inside an AI TUI?** | Terminal research must test named terminals and target TUIs to establish whether input is ordinary keystrokes/paste, whether the TUI exposes authoritative text/cursor state, and whether redraw/cursor behavior can support any adapter. | ZLE covers only the Zsh command line. Do not claim or implement generic PTY ghost text. |
| **ZLE presentation and key contract** | ZLE research must run real supported Zsh versions/keymaps and popular autosuggestion/completion plugins in both load orders; verify POSTDISPLAY ownership/clearing, hook availability, cursor anchoring, queued-input behavior, and original-widget delegation. | Preview is opt-in; Tab keeps its existing behavior; render only at a validated end-of-buffer anchor; yield on another provider's display. |
| **Short-lived CLI versus persistent helper; sync versus async** | Terminal/ZLE research must measure cold and warm process startup, debounce-to-visible latency, cancellation, out-of-order results, and `NSSpellChecker` initialization/thread/ownership behavior on target Macs. | Keep input hot paths nonblocking; serialize native calls on a known owner thread; do not assume `SpellEngine` is shareable across threads. |
| **Wispr Flow and paste/dictation policy** | Terminal and IMK research must inspect real focused-terminal/IMK event paths and verify whether a stable source marker is observable. Existing source only says Glide sees input bytes/control sequences, not producer identity. | Never infer dictation from timing/casing/punctuation. Unknown/paste input abstains; offer an explicit no-learning/manual mode only after key semantics are tested. ([codebase-map.md §3, L108](codebase-map.md#L108-L108)) |
| **IMK as a supported host and the Rust integration boundary** | IMK research must test current macOS registration/activation, TextEdit/browser/Terminal/iTerm/WezTerm and actual target TUIs, actualRange and nonempty replacementRange behavior, composition/redraw, secure fields/Secure Keyboard Entry, macOS Dictation, Wispr, switching CJK IMEs, and signed/notarized packaging. | IMK is a separate opt-in app/input source, not a CLI feature; no Rust library/C ABI or persistent helper is promised until the host spike passes. |
| **Unicode and native range conversion** | ZLE and IMK tests must establish the concrete indexing units and range behavior for non-ASCII, combining characters, and cursor-in-middle edits. | Keep current ASCII completion eligibility; explicitly convert and validate units per adapter; abstain where conversion or source range is ambiguous. |
| **Phrase model, profile schema, and numerical launch gates** | Engine evaluation must compare a deterministic trie/ngram baseline on reviewed terminal-prompt fixtures; product/privacy review must choose profile signals, persistence, licensed data, and resource limits. | No neural provider/profile in the first core phase. Existing `99.5%`, `100 ms`, and `5 ms` values remain unvalidated hypotheses, not current measurements or universal standards. ([codebase-map.md §3, L112-L116](codebase-map.md#L112-L116); [synthesis-evaluation-gates.md, L24-L33](synthesis-evaluation-gates.md#L24-L33)) |

**Decision hierarchy:** the ongoing evidence can change the host, scheduler, and transport; it should not change the separation of correction/completion/next-word/phrase semantics, the existing correction authority, the correction protocol, or the rule that stale/untrusted suggestions abstain.
