# Independent review — privacy, learning behavior, and evaluation gates

**Disposition:** Privacy/evaluation are **not implementation-ready for Phases 5–6**. The plan has strong stated defaults and useful fail-closed principles, but the findings below leave schema, user controls, feedback attribution, deletion behavior, and the evidentiary meaning of release metrics unresolved. Earlier engine/host phases can proceed without enabling personalization or making quality claims.

## Findings

### MAJOR — V1 prompt-n-gram schema is contradictory

- **Plan location:** `docs/predictive-typing-implementation-plan.md:287,291,295`.
- **Evidence:** The plan says prompt learning is absent/off in V1, but `research_notes/Glide Predictive Typing Implementation Plan/personalization.md:36-55` includes both `learn_prompt_ngrams` and `prompt_ngrams` in its proposed schema. The later synthesis explicitly says to omit the n-gram table from V1 and add it in a new schema version only if the feature passes its gate (`synthesis-personalization-design.md:106,174-180`).
- **Why it matters:** These documents prescribe different V1 schemas and different migration obligations; an off-by-default setting/table is still part of the persisted schema and can be mistakenly exposed as a supported control.
- **Fix:** Define the exact V1 schema in the implementation plan. Prefer excluding both the setting and n-gram table from V1; add them only in a separately gated schema version, and align the personalization note and tests.

### MAJOR — The promised session no-learning control has no activation contract

- **Plan location:** `docs/predictive-typing-implementation-plan.md:49,291,295`.
- **Evidence:** The plan correctly says Glide cannot identify Wispr Flow and calls a per-session no-learning/manual mode valid, but Phase 5 specifies only settings such as `learn_explicit_choices` and a test that no-learning blocks writes. The prior privacy note says the session switch is needed precisely because Flow can be indistinguishable from ordinary input (`personalization-privacy.md:46-50`; implementation personalization note `personalization.md:121-127`).
- **Why it matters:** A persistent global learning toggle is not a per-session control. When Flow cannot be detected, a user has no specified way to prevent an otherwise attributable candidate choice in that session from being persisted without turning learning off globally.
- **Fix:** Specify how each supported adapter activates and displays session no-learning, its precedence over all interaction-derived writes, how the mode ends, and tests for it in ZLE and the Claude adapter. Do not describe Flow/dictation exclusion as user-controllable until that path exists.

### MAJOR — Negative feedback is required but its UI/event source is unspecified

- **Plan location:** `docs/predictive-typing-implementation-plan.md:277,289,295,254-260,268-271`.
- **Evidence:** Phase 5 proposes persisted rejection and correction-undo evidence and requires accepted/rejected/undone attribution. The ZLE phases define conditional Tab acceptance and invalidation but no deliberate dismiss/reject action; the Claude phase specifies native rows and Tab ownership but no event contract identifying a committed or dismissed Glide row. The design synthesis itself allows rejection only for a deliberate, attributable UI action and says to discard events when the transaction cannot be proved (`synthesis-personalization-design.md:44-69`).
- **Why it matters:** “Not selected,” typing onward, and merely displaying a candidate are explicitly not rejection. Without a defined action and transaction identity, implementing negative weights would either be impossible or silently infer feedback the privacy design forbids.
- **Fix:** Define, per adapter, the deliberate rejection action and the exact candidate/revision it refers to; define how an undo/manual replacement is tied to a live correction transaction and when that transaction expires. If an adapter cannot expose these events, gate out the corresponding learning signal and do not claim reject/undo learning for that surface.

### MAJOR — Reset/disable does not invalidate already-running profile caches or proposals

- **Plan location:** `docs/predictive-typing-implementation-plan.md:171,291,295`.
- **Evidence:** The plan says `profile reset` clears Glide-managed caches and `profile disable` stops profile reads, while prediction caches are in memory and keyed by profile generation. A persistent helper is an explicit transport option (`:169,242`), and the engine synthesis also proposes per-session caches keyed by profile generation without specifying how another process's reset changes that generation (`synthesis-engine-architecture.md:202-206`).
- **Why it matters:** A management command running in a separate process cannot directly erase or invalidate memory held by a live ZLE/Claude session or helper. A visible, already-rendered candidate can also remain acceptable after disable/reset. This does not meet the stated cache-clearing and profile-off semantics.
- **Fix:** Specify cross-process invalidation or require every new request and acceptance to revalidate the current profile revision, clear pending/rendered proposals on mismatch, and purge the helper cache. Add an active-session test for disable, forget, and reset. If changes only take effect after restart, state that explicitly instead of promising immediate cache clearing.

### MAJOR — The Claude Mod privacy gate does not explicitly test or constrain outbound requests

- **Plan location:** `docs/predictive-typing-implementation-plan.md:63,269,295,325,377`.
- **Evidence:** The plan rules out network inference and telemetry, but the Claude phase requires only disclosure of privileged local execution/data behavior and non-persistence. The reviewed host documentation says Mods run with the user's permissions and can make network requests (`research_notes/Glide Predictive Typing Implementation Plan/terminal-integration.md:32`). The Phase 5 “no network access” test is not explicitly scoped to the privileged Mod and its local-process boundary.
- **Why it matters:** “No telemetry/network” is a product claim about behavior, not a sandbox guarantee. A host extension with network capability can transmit prompt text even when the profile store is local and non-persistent.
- **Fix:** Make the Mod's no-outbound-prompt/profile-data behavior an explicit Phase 4 invariant and test it with synthetic canaries across the Mod and local Glide process. Request the narrowest host permissions available; if outbound access cannot be technically restricted, document that trust boundary and avoid implying the Mod is sandboxed.

### MAJOR — The 99.5% confidence gate lacks a deployment sampling frame

- **Plan location:** `docs/predictive-typing-implementation-plan.md:305,317,319-321,327`.
- **Evidence:** The rule-of-three statement is conditional on roughly 600 independent, representative automatic decisions with zero errors, and the plan correctly warns that clusters reduce effective sample size. However, the proposed corpus is synthetic by default plus separately reported public data, and the evaluation note says no representative terminal-AI prompt corpus exists (`evaluation.md:41,90-92`). The plan also says this finite benchmark is not universal proof (`:319,327`).
- **Why it matters:** The binomial bound is valid only for the stated sample assumptions. A confidence interval over a curated synthetic fixture set measures that fixture distribution; it does not establish 99.5% correctness on deployed prompts unless a representative sampling frame and weighting are defined.
- **Fix:** Define the target population, surface/task strata, sampling unit, source mix, and cluster-aware interval before using the number as a release claim. Label fixture-only intervals as such. If representative prompt data cannot be collected with consent and privacy safeguards, keep 99.5% explicitly limited to the frozen test set and do not claim a population precision guarantee.

### MAJOR — The desktop utility study has no power/sample-size plan

- **Plan location:** `docs/predictive-typing-implementation-plan.md:301,313,321,325`.
- **Evidence:** The plan requires a consented controlled desktop study, pre-registered outcomes, confidence intervals, and a product-approved useful improvement, but it does not specify a minimum detectable effect, sample-size/power method, assignment design, or user-level analysis plan. The evaluation note likewise defines outcomes and a controlled study without a participant/sample-size criterion (`evaluation.md:75,79,119,147`).
- **Why it matters:** Without a prospective evidence-size/design rule, a small or imbalanced pilot can be treated as support for benefit or non-benefit after results are seen; repeated observations from one user are not independent participants.
- **Fix:** Before Phase 6, pre-register the primary effect and guardrails, meaningful effect size, randomized/crossover or other assignment method, participant and observation units, user-clustered analysis, and sample-size or sequential-stopping rule. Keep acceptance percentage descriptive, not a pass criterion.

### MAJOR — Future prompt-n-gram acquisition scope is not reconciled with the earlier privacy recommendation

- **Plan location:** `docs/predictive-typing-implementation-plan.md:287,291,295`.
- **Evidence:** The plan describes extracting exact bigrams/trigrams from committed prompt text. The earlier strategy instead proposed n-grams from explicit accepted completions (`research_notes/Glide Predictive Typing Strategy/personalization-privacy.md:71-76`). The new personalization note discloses that dictated words may be retained, but does not define which prompt tokens/sequences are extracted or whether the full committed line is scanned (`research_notes/Glide Predictive Typing Implementation Plan/personalization.md:121-133`).
- **Why it matters:** These are materially different collection scopes: an accepted completion is a narrow choice signal; scanning committed prompt text can retain sequences the user never selected as a suggestion. The separate opt-in does not by itself specify what data processing the user is consenting to.
- **Fix:** Before any prompt-learning version is designed, choose and state the exact extraction source and algorithm—prefer accepted continuation text if that meets the goal—or explicitly disclose that committed prompt text is scanned. Define eligible contexts, no-learning/no-echo/paste behavior, and exact stored sequence examples in the opt-in copy and tests. Keep the feature absent from V1.

### MINOR — User-local evaluation fixtures lack a concrete storage/retention lifecycle

- **Plan location:** `docs/predictive-typing-implementation-plan.md:303,305,323`.
- **Evidence:** The plan requires optional local fixtures to be opt-in, reviewed/redacted, local, and deletable, and keeps raw review text outside repository/CI artifacts. The evaluation note similarly requires local storage and deletion (`evaluation.md:84-86`), but neither specifies a location/permissions or a retention/deletion procedure for raw review text and holdout fixtures.
- **Why it matters:** “Outside the repository” prevents accidental source-control inclusion but does not define who can read local copies, when they are removed, or whether profile reset also affects them.
- **Fix:** Specify a local-only fixture location with restrictive permissions, explicit retention and deletion behavior, and separate controls from profile reset/export. Test that raw fixtures are excluded from logs, CI artifacts, and network paths.

