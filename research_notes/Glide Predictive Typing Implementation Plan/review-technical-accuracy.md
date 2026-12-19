# Technical and source-accuracy review

**Reviewed:** `docs/predictive-typing-implementation-plan.md` (full draft), the implementation-plan research notes and syntheses, the prior strategy report and linked technical notes, current Glide sources at `0fa84dc`, and primary Claude Code Mods, Zsh, crate, and model sources.

**Summary:** No BLOCKER findings. One MAJOR and three MINOR findings are below. The repository signatures/line references, ZLE API descriptions, Rust 1.78 dependency claims, correction protocol, and Qwen benchmark/artifact attribution checked out against the cited sources.

## Findings

### MAJOR — `prompt.autocomplete` does not return Claude's built-in rows through `next(e)`

**Plan:** §1, “Interaction contract,” line 47; §2, “Claude Code Mods,” lines 61–63; §6 Phase 0 pass criteria, line 216; §6 Phase 4, line 268.

**Evidence:** Anthropic's current `PromptAutocompleteResult` declaration says the result contains rows plugins add; “from core, none,” and explicitly says the engine's own rows “are not on this event and stay where they were drawn.” The `prompt.autocomplete` event documentation separately says engine rows draw first and plugin rows join beneath them. `PromptAutocompleteSuggestion.text` is what the host writes over the active token when a row is taken.

- [Anthropic-maintained Mods declarations](https://github.com/anthropics/claude-code/blob/main/mods/types/claude-code.d.ts) — `PromptAutocompleteResult`, `PromptAutocompleteSuggestion`, `PromptAutocompleteInput`
- [Claude Code Mods events](https://code.claude.com/docs/en/plugins/mods/events.md) — autocomplete behavior

**Issue:** `await next(e)` preserves rows from other Mod hooks, not Claude's built-in autocomplete rows. “Return the native result unchanged” and “retain native `next(e)` suggestions” incorrectly attribute the built-in rows to the middleware result. This can make adapter code or tests rely on `next(e)` for built-in fallback or coexistence that the host provides independently.

**Recommended correction:** Say: “If Glide has no valid row, return the result from `await next(e)` unchanged to preserve other Mods' rows; Claude's engine rows are rendered independently and remain host-owned.” In Phase 4, say to append Glide rows to the other-Mod rows returned by `next(e)`, then independently verify that Claude's built-in rows remain visible and that Claude owns selection/fallback. Change the Phase 0 gate to distinguish built-in rows from middleware rows.

### MINOR — State the general Mods minimum separately from per-event version availability

**Plan:** §2, “Claude Code Mods,” line 61; §10, “Primary platform and host API documentation,” line 403.

**Evidence:** The official [Mods creation guide](https://code.claude.com/docs/en/plugins/mods/create.md) says to use Claude Code **v2.1.287 or later** for Mods. The reviewed documentation does not state a separate introduction version for `prompt.autocomplete` or `prompt.edit`; the draft correctly calls out that per-event gap.

**Recommended correction:** Add the general Mods floor (`v2.1.287+`) while retaining the distinction that no separate minimum version is documented for these two events. Keep the installed build's generated types and behavior as the actual compatibility gate.

### MINOR — Qualify which hooks share the 50 ms budget

**Plan:** §2, “Claude Code Mods,” line 61.

**Evidence:** The official [Mods reference, Limits](https://code.claude.com/docs/en/plugins/mods/reference.md#limits) specifies a **50 ms limit for a `prompt.edit` hook** and a separate **combined 50 ms limit for all `ui.key` hooks handling one key press**. It does not describe one combined 50 ms budget shared by the Mods hook system generally.

**Recommended correction:** Replace “the combined hook budget is 50 ms” with “all `ui.key` hooks for one key press share a 50 ms budget.” Preserve the separate `prompt.edit` limit, and do not imply either limit applies to `prompt.autocomplete` unless its installed-build contract says so.

### MINOR — Define the empty `expected` field encoding consistently

**Plan:** §4, “Separate prediction protocol or transport,” lines 181–186.

**Evidence:** The proposed candidate record uses `expected-b64-or-` at line 181, but line 186 says every free-text field—including empty `expected`—is encoded as canonical Base64. These are inconsistent for a whitespace-delimited record: `-` is a sentinel, while canonical Base64 for the empty string is an empty field.

**Recommended correction:** Explicitly specify that `-` is the sole empty-`expected` sentinel and that non-empty `expected` and all replacements use canonical Base64; update the line 186 wording accordingly. Alternatively, remove the sentinel and define framing that can unambiguously encode an empty field.

## Readiness

No BLOCKER findings. Coding agents can begin **Phase 0 only**, since it is an evidence-gathering/no-product-behavior phase and is supposed to verify the installed Mods contract. Correct the MAJOR `next(e)` description before Phase 4 adapter implementation or tests are written against that assumption.
