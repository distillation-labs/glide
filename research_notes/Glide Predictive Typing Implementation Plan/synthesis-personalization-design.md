# Glide Personalization Design — Phase 2 Synthesis

## Decision summary

Glide should ship a real, user-controllable personalization path without silently learning from prompt text:

1. **User-authored profile (first tier):** exact keep-this-spelling terms, shortcuts, and phrases that a user deliberately adds. This is the clearest way to support personal vocabulary and style without inferring it from private prompts.
2. **Explicit choice learning (second tier):** optional, local ranking evidence from an attributable single-word candidate acceptance, explicit rejection, or correction undo/manual replacement. Off by default and unavailable until an adapter can prove which visible candidate the user acted on.
3. **Prompt n-gram learning (third tier):** not part of the first implementation. Consider only after measuring incremental benefit over tiers 1–2; require a separate, unchecked opt-in and an explicit disclosure that exact prompt words may be retained, including dictated words.

V1 may store user-authored shortcuts/phrases for inspection and later explicit expansion, but Glide's present correction/completion surface is single-word. Do not imply that storing a phrase makes Glide predict or insert phrases; that behavior needs its own candidate and presentation feature. [P §1; R §1, §3]

On a fresh install, preserve today's behavior: **do not create a profile or learn from ordinary prompt input**. Keep `use_profile`, `learn_explicit_choices`, and any future `learn_prompt_ngrams` setting off by default. A direct profile-management command is an explicit request to store the named item, but it does not silently turn on profile use or interaction learning. If the profile is inactive, report that plainly and offer an explicit enable action. This adds an inspectable route to personal style while keeping incidental prompt text out of durable state. [P §1, §2; S-privacy §1–3]

This document uses two decision classes:

- **Required design invariant** — must hold regardless of UI, model, or tuned values.
- **Tunable product setting** — initial recommendation, not an externally validated Glide threshold.

Evidence labels point to the source documents listed at the end. Recommendations that go beyond their evidence are marked as such.

## 1. Learning tiers and activation

| Tier | What it does | Initial activation | Stored data |
| --- | --- | --- | --- |
| 0. Baseline | Existing general correction/completion only | Always available; no profile state created automatically | None |
| 1. User-authored profile | User adds exact vocabulary/keep rules, shortcuts, and phrases | Explicit profile command; profile use remains a separate explicit enable | Exact user-entered item and type |
| 2. Explicit choice learning | Adjusts ranking from an exact, attributable action on a single-word candidate | Separate opt-in; off by default; only after the presentation adapter exposes a real candidate transaction | Exact input-token/prefix → selected or rejected single-word candidate, bounded weights, coarse last-evidence day |
| 3. Prompt n-grams | Learns short word sequences from opted-in prompt interactions | Not in v1; future distinct opt-in, off by default, after local evaluation proves incremental benefit | Exact short sequences, which remain prompt content |

**Required design invariant:** Profile use, interaction learning, and prompt-sequence learning are separate controls. Enabling one must not enable the others. Profile use off means profile contents do not affect correction or ranking; learning off means no interaction-derived profile writes. A session no-learning mode overrides interaction-derived writes. Keep explicit profile-management commands distinct from live prompt processing and state clearly when they write an item. [P §2; S-privacy §2]

**Tunable product setting — activation defaults:** For a new profile, use `false` for all three settings. Do not initialize a profile merely because Glide runs. A management command such as `profile add-word` can create profile state even when interaction learning is off, because it is a direct user-authored action; it must not automatically enable profile use. Print an actionable message, for example: “Saved locally. Personal profile use is off; run `glide profile enable` to apply it.” This two-step behavior is a recommendation to make storage consent and behavior activation independently understandable. [P §1–2]

**Required design invariant:** The learned layer may reorder or suppress candidates only after the existing candidate filters and correction policy have run. It must not relax edit-distance, capitalization, technical-token, confidence, or other automatic-correction safeguards. An explicit user-authored `keep` rule may protect its exact term; an inferred preference may never become a hidden “never correct” rule. [P §1; S-architecture §1–2; AG §Critical Contracts]

## 2. Exact feedback contract

Feedback is an action that can be tied to one current, visible candidate or one still-live correction transaction. There is no generic “user typed this” learning event. The current code has no persistent profile or separate candidate-preview/accept/reject feedback API; therefore choice learning must wait until an adapter can identify and validate the event. The first proposed preview surface is ZLE, which owns the buffer; this design does not imply a generic PTY overlay. [P §1; S-architecture §1; R §1, §3]

### Positive evidence

1. **Explicit add / keep / shortcut / phrase command:** store the exact user-authored item in its own category. This is durable authored data, not inferred choice evidence. A `keep` rule means protect that exact spelling from automatic correction; it does not imply a broad style preference.
2. **Explicit acceptance of a visible single-word candidate:** when the user presses the adapter's documented accept action (for example, Right at the exact end-of-buffer anchor or a configured chord; Tab only when the user opted into smart-Tab behavior and a fresh candidate is visible), record one positive event for that exact input token/prefix → candidate pair, only if `learn_explicit_choices=true` and no-learning is inactive. By default, Tab must retain its prior shell/child completion behavior, including forwarding/fallback when no fresh validated candidate is visible.
3. **Manual replacement of a Glide-applied correction:** if the adapter observed the correction and can prove the final replacement is one transaction, record positive evidence for the exact final single token and negative evidence for the replaced Glide candidate. Keep the event token-level; discard the rest of the line.

An auto-applied correction followed by ordinary typing is **not** positive feedback. A highlighted or previewed candidate is not accepted until the explicit accept action occurs. A selected item in a future menu is only accepted when committed, not merely highlighted. Do not consume any key on an absent/stale-candidate path. [P §1; S-privacy §2; R §4; AOSP `UserHistoryDictionary.java` records manual picks separately from cancellations: https://android.googlesource.com/platform/packages/inputmethods/LatinIME/+/7247bff/java/src/com/android/inputmethod/latin/UserHistoryDictionary.java]

### Negative evidence

1. **Explicit dismissal/rejection of a visible candidate:** record a bounded rejection for that exact candidate and input pair only when the UI has a deliberate reject/dismiss action. Do not infer rejection from a candidate that was not chosen.
2. **Undo/backspace restoring the exact original token after Glide applied a correction:** immediately suppress that correction for the current interaction. Persist a bounded rejection only when the correction transaction is still attributable and choice learning is opted in.
3. **Manual replacement of a Glide correction:** as above, negative evidence applies to the exact replaced Glide candidate, alongside positive evidence for the explicit replacement.

An undo or rejection must not create a permanent `keep` rule. Only the user's explicit `keep` action can create that durable rule. For persistent scoring, use the same event increment initially for explicit rejection and attributable undo; the immediate in-session suppression for undo supplies its stronger short-term behavior. This avoids asserting unvalidated numeric differences between feedback types. [P §1; S-privacy §2]

### Not feedback

Never count any of the following as acceptance or rejection:

- A candidate was visible, previewed, or highlighted but no accept/reject action occurred.
- The user typed onward, pressed Enter on ordinary text, or did not undo an auto-correction.
- An ordinary word was committed without a direct selection/correction event.
- A candidate was not selected when another candidate was selected.
- Input arrived through paste, unknown bytes, non-ASCII input that invalidates Glide's tracked state, or an expired/stale transaction.

No-learning mode, an untrusted/stale line, or a lost transaction suppresses feedback capture. If the adapter cannot prove attribution, discard the event rather than guess. Retain the existing fail-closed tracker behavior; do not broaden input tracking for the sake of learning. [P §1, §3; S-architecture §1; AG §Critical Contracts]

**Implementation consequence:** Hold only an ephemeral in-memory transaction identifier, original/proposed token, candidate identity, and buffer revision long enough to resolve accept/reject/undo. Invalidate it on unrelated edits, cursor motion, paste/unknown input, line reset, timeout, or revision mismatch. Do not write an event log. [P §1; S-architecture §2]

## 3. What the profile can and cannot retain

### V1 profile shape

Use a readable, versioned JSON profile as the initial store. Proposed shape:

```json
{
  "schema_version": 1,
  "revision": 1,
  "settings": {
    "use_profile": false,
    "learn_explicit_choices": false
  },
  "terms": [
    {"text": "ExactCase", "rule": "keep", "origin": "user"}
  ],
  "preferences": [
    {
      "input": "typed-token-or-prefix",
      "candidate": "selected-single-word",
      "accept_weight": 0,
      "reject_weight": 0,
      "last_evidence_day": "YYYY-MM-DD"
    }
  ],
  "shortcuts": [
    {"trigger": "...", "expansion": "...", "origin": "user"}
  ],
  "phrases": [
    {"text": "...", "origin": "user"}
  ]
}
```

Do not include a prompt-ngram table in v1. When/if that feature passes its gate, add it as a new schema version with a separate opt-in. Keep exact case and spelling: case can matter in commands, identifiers, and prompts. Store only the smallest input/candidate pair needed for ranking; do not retain neighboring tokens or context in `preferences`. V1 phrase records are authored data only; do not auto-expand or suggest them until a separate, explicit phrase interaction is designed and tested. [P §1–2; S-privacy §1–3; R §1, §3]

### Allowed by default

- Exact terms, keep rules, shortcuts, and phrases deliberately entered by the user.
- If explicit choice learning is enabled, exact single-word input/candidate pairs plus bounded accept/reject weights and a coarse UTC evidence day.
- Profile metadata needed for validation and safe updates (`schema_version`, `revision`, settings).

These records are still user data, not anonymous statistics. The inspect view must show their exact strings and distinguish user-authored items from inferred preferences. [P §1–2; S-privacy §2]

### Never retain by default

- Full prompt lines, raw typed-event streams, shell history, clipboard content, Wispr transcripts/audio, or surrounding words saved with a correction.
- Per-keystroke timestamps, detailed event histories, process/session IDs, current directory, terminal/application names, or guessed keyboard/dictation provenance.
- Automatically learned content from password/no-echo or pasted/unknown input; prompt content copied into logs, diagnostics, crash reports, analytics, or telemetry. Do not claim Glide can reliably identify every secret: use reliable no-echo/paste signals and any secret-shape filter only as defense in depth. The primary boundary is no prompt learning by default, with exact, disclosed opt-in for token-level feedback.
- Automatically generated backups, network sync, model uploads, federated updates, or profile telemetry.

Do not rely on secret regexes/classifiers to make retention safe; use opt-in and non-retention as the boundary. Do not hash retained words as a privacy measure: short vocabulary is guessable and hashing weakens inspection/deletion. Local-only means Glide does not send the profile over the network; it is not a guarantee against same-user processes, OS snapshots, or the user's own backup tools. [P §3; S-privacy §2; Suliman & Leith, reconstruction from tested keyboard-model updates: https://arxiv.org/abs/2210.16947]

### Wispr Flow / dictation

**Required design invariant:** Glide must not infer Wispr Flow or dictation from burst timing, punctuation, casing, insertion length, or writing style. Current Glide input events do not carry source identity; Flow documentation describes paste-oriented terminal insertion, but does not establish a stable marker or exact bytes observable by a third-party CLI. If Flow text arrives as ordinary input, treat it as ordinary input; if it is observed as bracketed paste/unknown input, retain current conservative invalidation and do not learn from that payload. [P §3; S-architecture §1; R §1, §4]

Offer a user-controlled no-learning/session mode and, if product behavior calls for it, an explicit manual-correction/dictation mode. No-learning must prevent interaction-derived writes even if Flow is indistinguishable from typing. An explicit acceptance after dictation is a preference about that one candidate, not consent to retain the transcript. If prompt n-grams are ever offered, disclose that dictated words may be included when the terminal provides no source marker. Validate real Flow/terminal paths before making any claim that Glide can exclude them automatically. [P §3; S-architecture §1, §3; R §1, §4]

**Known separate exposure:** the current Zsh adapter passes the live buffer as `--text` in a child-process argument. That is transient process-argument exposure, not profile persistence; a profile implementation must not claim to solve it. Passing text through stdin/a pipe is a separate hardening task if it fits Glide's threat model. [P §3]

## 4. Bounds, ranking, decay, and storage

The numeric values below are **initial tunable recommendations**, not findings validated for terminal prompts. The cited keyboard systems establish that bounded/decaying history is practical, but not Glide-specific thresholds or a correct half-life. [P §1; AOSP history implementation; S-privacy §1, §3]

| Bound | Initial recommendation |
| --- | ---: |
| Whole serialized profile | 1 MiB maximum |
| User terms | 4,096 |
| Exact input/candidate preference pairs | 512 |
| Shortcuts | 128 |
| User-authored phrases | 128 |
| Term/shortcut trigger | 256 UTF-8 bytes |
| Phrase/shortcut expansion | 512 UTF-8 bytes |
| Inferred accept/reject weight | each in `[0, 8]` |
| Inferred evidence decay | 90-day half-life, coarse day only |

Update an inferred weight as `min(8, old_weight * 2^(-elapsed_days / 90) + 1)` on each attributable event. Apply decay to inferred evidence only; never decay or silently delete user-authored terms, keep rules, shortcuts, or phrases. For deterministic cap eviction, recommend evicting the lowest current effective inferred contribution first, then oldest `last_evidence_day`, with a stable lexical tie-break; never evict authored entries silently—reject the new item with a clear limit error or require explicit deletion. These eviction rules are recommendations, since the research notes do not prescribe them. [P §1]

Keep the general-language score as baseline and apply only a small bounded delta to candidates that already pass existing checks. A profile term may suppress correction of its exact spelling; positive learned weight cannot lower safeguards or authorize automatic edits. Use immediate in-memory suppression for an attributable undo; stored rejection affects later ranking only. [P §1; S-architecture §1]

Store under `~/Library/Application Support/Glide/profile.json`, not in a project, shell history, or global spell dictionary. Proposed filesystem protections are directory mode `0700`; profile, lock, temp, and export files `0600`; no-follow opens; verify regular file/current-user ownership; and reject unsafe symlink/ownership/permission cases. Serialize the entire read-modify-write with a short advisory lock, reload under lock, write/flush a same-directory temp file, atomically rename, and sync as supported. These are security-engineering recommendations, not Apple-mandated modes. [P §2; Apple file and atomic-write references cited there]

## 5. User controls and exact semantics

Provide commands or equivalent controls for:

- `profile status`: report whether profile use/choice learning are enabled, item counts, schema/revision, and path; do not dump items by default.
- `profile list`: show exact retained text, category, whether authored or inferred, current effective weights, and coarse last-evidence day. Never show a hidden prompt history because none exists.
- `profile enable` / `profile disable`: enable or pause profile reads/ranking. **Disable preserves data** and does not imply deletion.
- `profile learning on|off`: independently enable/disable explicit interaction learning. Off stops future inferred writes but retains already stored items until forgotten/reset.
- `profile add-word`, `profile keep`, `profile add-shortcut`, `profile add-phrase`: write only the exact item directly named by the user. Management commands remain available with interaction learning off. A global/session no-learning mode must take precedence for writes initiated by live prompt processing.
- `profile forget <item>`: remove the exact selected authored item and all inferred pairs or optional n-grams that contain/reference it. Require disambiguation if more than one exact match exists.
- `profile export <path>`: user-invoked, readable JSON; show the destination and warn that it contains vocabulary/preferences. No automatic exports/backups.
- `profile import <path>`: preview counts/types, validate strict limits, then require explicit merge vs replace. Do not import unsupported future schemas.
- `profile reset`: under the profile lock, clear active profile, temp/rollback files, and Glide-managed caches. Confirm that this clears Glide-managed copies, not forensic SSD blocks, OS snapshots, or exports/backups outside Glide's control.
- Session `no-learning`: suppress all prompt-derived profile writes for that session. A distinct `no-profile-use` mode may also suppress profile reads/ranking without deleting anything.

These controls follow the inspect/forget/export/reset/disable proposal in the implementation plan. The exact CLI spelling is tunable; the semantics are not. [P §2; S-privacy §2]

## 6. Versioning and migration sequence

1. **No legacy inference/migration:** Glide currently has no persistent personalization profile. Do not mine shell history, prior prompts, or AppKit's learned vocabulary to seed the new profile. Create no file until a user explicitly manages the profile or opts into a feature. [P §1–2; S-architecture §1]
2. **V1 authored profile/store:** implement strict versioned parsing, size/count/string bounds, local atomic updates, status/list/add/forget/export/import/reset, and profile-use disable/enable. Defaults are off. Do not capture interaction feedback yet.
3. **V1 explicit-choice opt-in:** after an adapter provides visible, revision-anchored single-word candidates and exact accept/reject/undo events, add the separately disabled choice-learning setting and token-pair weights. Do not add a generic “committed word” learner or multiword context capture.
4. **Ranking integration:** use bounded weights only to rerank eligible suggestions; evaluate the individual benefit and false-correction impact. Keep existing automatic-correction acceptance behavior unchanged.
5. **Possible V2 prompt n-grams:** only after tiers 1–2 show value and a local evaluation shows incremental improvement, add a separate opt-in, exact stored sequence list, explicit inspection/deletion/export, documented cap/decay, and migration tests. If the benefit does not justify retaining prompt content, do not ship this tier.

For any future version upgrade, migrate a copy in memory, validate the entire result against current bounds, then atomically commit. A short-lived rollback copy may exist only until the new profile reopens and validates, then must be removed. Do not keep migration history. If a newer unsupported schema is found, fail closed with an actionable error and do not overwrite it. Reset/import/export and cleanup must account for temporary rollback state. [P §2]

## 7. Required test plan and release gates

### Unit and profile-store tests

- Positive events: explicit single-word candidate accept; user-authored term/keep/shortcut/phrase; attributable manual replacement records only the final token and exact replaced candidate.
- Negative events: explicit visible-candidate dismissal; attributable undo/restoration suppresses current correction and records only bounded pair evidence when opted in.
- Non-events: displayed/highlighted-but-not-accepted candidate, typing onward, normal Enter, ordinary committed word, unselected menu options, stale/expired transaction, cursor motion, unknown/paste input, and no-learning mode produce no learned preference.
- Assert exact case preservation, pair-level inspectability, independent authored/inferred categories, and that no full prompt, neighboring words, event sequence, or timestamp is serialized.
- Assert each setting independently: profile off does not read/rerank; choice learning off does not persist feedback; prompt-ngram feature is absent/disabled in V1; explicit profile commands persist only their named data.
- Test cap and decay deterministically, stable eviction/rejection behavior, and that inferred positive weights never relax correction policy. Keep the existing correction-policy tests unchanged and add explicit non-regression coverage. [P §1–2; S-architecture §2]

### Storage/lifecycle tests

- Missing file/default settings; valid round trip; malformed JSON; oversized file; count/string-limit violations; unknown and newer schema; migration success/failure; stale revision; interrupted temp write; atomic rename/reopen validation; two concurrent writers.
- Reject symlinks, non-regular files, wrong owner, and unsafe permissions without writing through them. Check directory/file modes on supported macOS.
- Verify export destination disclosure; import preview and merge/replace validation; forgetting exact item removes associated pair data; reset removes active/temp/rollback/cache state; no automatic backups or network access.
- Use synthetic secret canaries in fixtures and assert they do not enter profile, logs, or diagnostics, including no-echo/paste/unknown paths. Do not claim a detector is complete. [P §2–3; S-privacy §2]

### Adapter and quality tests

- Do not enable interaction learning until candidate visibility and accept/reject/undo attribution exist. Add revision/stale-result and byte-preservation tests for every adapter; no key may be consumed on a missing/stale candidate. Preserve existing PTY contracts: input bytes forwarded once, unknown input invalidates tracking, terminal restoration and bounded cleanup. [S-architecture §2–3; AG §Critical Contracts, §Verification]
- Run real macOS PTY/terminal tests for correction undo, child input, terminal restoration, and actual Wispr/terminal insertion behavior. Test Flow and keyboard interleaved; report no automatic source detection absent a stable observed marker. [P §3; S-architecture §3]
- Compare baseline vs user lexicon vs explicit-pair ranking using synthetic/public shell, command, path, flag, identifier, and prose fixtures; include cold start and chronological holdout. Track false corrections as a primary safety metric, alongside correction precision/recall, prediction top-k, undo/rejection, and edits saved. Evaluate per user/profile, not aggregate alone. [S-privacy §3; P §1]
- CI uses synthetic fixtures only. Any opt-in local pilot stays local and emits no text, words, n-grams, or per-user profile. No small-cell telemetry by default. [S-privacy §3]
- Repository gates remain `cargo fmt --check`, `cargo test --locked`, `cargo clippy --all-targets -- -D warnings`, `zsh -n share/glide.zsh`, `zsh -n tests/zsh_protocol.zsh`, `zsh -f tests/zsh_protocol.zsh`, and `git diff --check`; PTY lifecycle changes also require real PTY exit/signal/descendant/terminal-restoration coverage. [AG §Verification]

## 8. Required invariants vs tunable settings checklist

### Required design invariants

- No prompt, transcript, clipboard, or typing-history retention by default; no network upload/sync/telemetry of profile data.
- No learning from mere display, non-undo, continued typing, or ordinary committed text.
- Feedback requires a current, explicit, attributable user action; unknown/stale state fails closed.
- Wispr/dictation source is never guessed from text shape or timing.
- Inspectable exact strings, per-item forgetting, user-controlled disable/no-learning, and full reset are first-class.
- Profile preferences do not relax existing correction eligibility or byte-forwarding/terminal safety contracts.
- Explicit authored rules, inferred choice weights, and any future prompt n-grams remain separate categories and controls.

### Tunable initial product settings

- All settings default off for a new profile; profile-management actions can create authored state but do not silently enable profile use.
- JSON v1, `~/Library/Application Support/Glide/profile.json`, 1 MiB cap, table/entry limits listed above.
- Weight range `[0, 8]`, 90-day half-life, one increment per explicit event, deterministic cap eviction.
- Exact CLI command names, phrasing, and confirmation UX.
- V2 prompt n-gram cap and decay only if that feature passes the incremental-benefit and consent gate.

All numeric thresholds are launch parameters to measure and tune, not claims established by the reviewed literature. [P §1, §2; S-privacy §1, §3]

## Sources

- **[P]** [Implementation plan — personalization](personalization.md): signal policy, proposed schema/bounds, storage controls, prompt-retention and Wispr discussion.
- **[R]** [Earlier product strategy report](../../reports/Glide%20Predictive%20Typing%20Strategy.md): product direction, ZLE-first UI, explicit acceptance and Tab fallback semantics, and Wispr Flow evidence limits.
- **[S-privacy]** [Earlier strategy report — personalization and privacy](../Glide%20Predictive%20Typing%20Strategy/personalization-privacy.md): local/symbolic-first approach, signal distinctions, privacy risks, evaluation, and gaps.
- **[S-architecture]** [Earlier strategy report — repository architecture](../Glide%20Predictive%20Typing%20Strategy/glide-architecture.md): current code boundaries, no feedback API/profile, line-tracker fail-closed behavior, adapter constraints, and Wispr source-identity gap.
- **[AG]** [Repository agent guide](../../AGENTS.md): product scope, critical terminal/protocol invariants, verification gates, and change boundaries.
- Primary research and platform sources are linked inline where used; their relevance and limitations are summarized in [P] and [S-privacy]. This synthesis relies on those already-reviewed notes and does not add new web research.
