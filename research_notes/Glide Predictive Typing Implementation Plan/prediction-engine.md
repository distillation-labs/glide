# Prediction Engine: Candidate Generation, Correction, and Phrase Prediction

## 1. Which job belongs to which engine, and where should Glide abstain?

### Takeaway

Keep correction, unfinished-word completion, next-word prediction, and multiword phrase completion as separate request modes and result kinds. `NSSpellChecker` is a useful macOS lexical source; edit-distance methods are useful for recovering typo candidates; a prefix trie enumerates words that preserve the typed prefix; sequence models rank or enumerate words after a boundary. None of those sources should decide on its own that generated text is safe to apply. Glide should return no candidate when evidence is weak, and only its existing conservative policy should authorize automatic correction.

### Cited Findings

- Apple documents `NSSpellChecker` as the Cocoa spell-check service. Its API separately exposes `correction(forWordRange:...)`, `guesses(forWordRange:...)`, `completions(forPartialWordRange:...)`, and `learnWord` / `unlearnWord`; the completion API describes completing a partial word in a supplied string, not predicting the next word or a phrase. These are macOS APIs; Apple does not publish Glide-specific accuracy or latency figures. — Apple Developer Documentation, [`NSSpellChecker` overview and Topics](https://developer.apple.com/documentation/appkit/nsspellchecker), [`correction`](https://developer.apple.com/documentation/appkit/nsspellchecker/correction(forwordrange:in:language:inspelldocumentwithtag:)), [`completions`](https://developer.apple.com/documentation/appkit/nsspellchecker/completions(forpartialwordrange:in:language:inspelldocumentwithtag:)), [`learnWord`](https://developer.apple.com/documentation/appkit/nsspellchecker/learnword(_:))
- The checked-in `SpellBackend` already has separate calls for a native spelling suggestion and a list of prefix-completion candidates. The macOS backend validates completion candidates, caps the native list at 16, and uses the preceding text as the partial-word context. Glide’s completion policy bounds a token at 64 bytes and context at 256 bytes. — [Glide `native_backend.rs`](../../src/spell/native_backend.rs), [completion policy](../../src/spell/completion_policy.rs)
- Glide’s existing fixed n-gram ranker only reorders candidates it already receives. It scores supplied completion candidates using unigram, bigram, and trigram counts, and gates reranking to longer coding-related contexts. Its code table has 9,299 vocabulary entries / 92,116 token counts, and its general table has 25,153 vocabulary entries / 508,536 token counts; it does not enumerate next words or emit phrases. — [Glide `completion_ranker.rs`](../../src/spell/completion_ranker.rs), especially `rank_candidate`, `score_log_probability`, and the table constants
- Error categories differ materially. Markus Näther’s *An In-Depth Comparison of 14 Spelling Correction Tools on a Common Benchmark* (LREC 2020, peer-reviewed conference paper, §§3–5) covers non-word typos, real-word confusions, capitalization, split/concatenated words, and clean-text stability; it reports that neural systems can introduce false positives on clean sentences. — [Paper](https://aclanthology.org/2020.lrec-1.228/)
- Authentic contextual typos need different evaluation from isolated misspellings. Michael Flor, Michael Fried, and Alla Rozovskaya’s *A Benchmark Corpus of English Misspellings and a Minimally-supervised Model for Spelling Correction* (BEA 2019, peer-reviewed workshop paper, §§2–4) introduces 6,121 annotated non-word misspellings in learner essays; 82.8% are edit-distance one, and removing contextual features reduces the reported accuracy by more than ten percentage points on that dataset. Those numbers do not transfer directly to AI prompts or shell commands. — [Paper](https://aclanthology.org/W19-4407/)
- Basic edit-distance correction generates nearby lexicon terms; distance and term frequency can rank plausible candidates, but they do not prove that a correctly spelled token is wrong in context. Wolf Garbe’s SymSpell description precalculates delete variants for dictionary entries and intersects them with query deletes, then verifies candidates by edit distance. Its headline speed ratios are author-reported comparisons under specific dictionary, edit-distance, and query settings, not an interactive Glide benchmark. — Garbe, “1000x Faster Spelling Correction algorithm” (2012, author’s technical blog, algorithm and benchmark sections), [article](https://seekstorm.com/blog/1000x-spelling-correction/); Peter Norvig, “How to Write a Spelling Corrector” (algorithm exposition), [article](https://norvig.com/spell-correct.html)
- Language models are useful for candidate ranking but can over-correct when the error detector is weak. Näther’s LREC benchmark separately evaluates detection and correction; Flor et al. show the contribution of context on their non-word corpus. A real-word error such as a valid word used in the wrong sentence requires contextual evidence and a separately calibrated decision. — [Näther 2020](https://aclanthology.org/2020.lrec-1.228/), [Flor et al. 2019](https://aclanthology.org/W19-4407/)

### Inferences

- **Completed-token correction:** run only after a boundary or explicit check. Candidate generation can use the existing exact mappings and macOS checker. Keep candidate filtering, protected terms, edit-distance validation, capitalization, and correction acceptance as the authority; a contextual score may inform that policy but must not replace it.
- **Prefix completion:** candidates must be strict extensions of the current unfinished token, preserve every typed byte/character, and insert only at the current token end. It is not a spelling correction and does not need to decide whether the prefix is a typo.
- **Next-word prediction:** trigger only at an insertion point after a token boundary. It needs a model that can enumerate candidate next words from context, rather than a ranker that only scores a supplied list.
- **Phrase completion:** return a bounded multi-token continuation as a distinct candidate. This can be produced by bounded n-gram search or a sequence model, but must be explicitly accepted; it is not grammar correction and must never be treated as a silent replacement.
- **Abstention is a normal result.** A candidate source’s rank or language-model log probability is not a calibrated probability that the text is correct or wanted. Calibrate confidence independently per result kind against held-out Glide examples; otherwise expose only ranking and abstain on low score margin, protected context, missing evidence, unsupported input, or failed validation.

### Gaps

- No public benchmark found in this review compares these approaches on interactive AI prompts mixed with commands, paths, flags, code, identifiers, and clean text.
- Apple documents the checker’s functions, but the reviewed Apple API pages do not settle whether every synchronous `NSSpellChecker` call is safe and responsive on an arbitrary worker thread. Verify initialization/thread behavior on supported macOS versions before moving the existing backend off the input thread.

## 2. How do bounded local candidate engines compare under Glide’s Rust 1.78 and macOS constraints?

### Takeaway

For the first engine, reuse `NSSpellChecker` and Glide’s correction policy, then add a small prefix index and deterministic word n-gram candidate enumeration in Rust. Keep SymSpell as an algorithm to benchmark or reimplement only if the existing lexical source misses too many useful corrections. KenLM and neural inference are viable research options, but neither is justified as the default until it improves prompt-specific acceptance enough to pay for extra model data, native build/runtime, and licensing review.

### Cited Findings

| Approach | What it can do | Resource, compatibility, and licensing evidence | Glide assessment |
|---|---|---|---|
| **`NSSpellChecker`** | Spelling correction suggestions, guesses, and partial-word completions; learned-word operations are vocabulary management, not sequence prediction. | Apple’s documented AppKit service is macOS-specific. The current Glide backend already calls it through Objective-C bindings and applies Glide-side bounds and validation. Apple publishes no model size, latency, or accuracy guarantee for this workload. — [Apple API](https://developer.apple.com/documentation/appkit/nsspellchecker), [Glide backend](../../src/spell/native_backend.rs), [`Cargo.toml`](../../Cargo.toml) | **Keep as default lexical backend.** Do not mistake its partial-word completion for next-word/phrase generation or its learned-word API for contextual learning. |
| **Bounded Damerau–Levenshtein / edit distance** | Finds lexicon candidates close to a completed typo; supports explicit distance limits and exact verification. It does not enumerate prefix continuations or detect a real-word error by itself. | A focused Rust implementation can use Glide’s existing Rust 2021/MSRV 1.78 and MIT licensing with no new dependency. Work is bounded by token length, edit threshold, dictionary size, and a hard candidate cap. — [Glide correction policy](../../src/spell/correction_policy.rs), [`Cargo.toml`](../../Cargo.toml), [Norvig’s edit generation](https://norvig.com/spell-correct.html) | **Retain as a final candidate validator and use a bounded lexicon search if needed.** Current correction accepts only 1–2 Damerau–Levenshtein edits after other checks; do not broaden that policy merely to improve recall. |
| **SymSpell** | Speeds dictionary candidate lookup by indexing delete variants; can return edit-distance candidates and frequency ranks. Its compound/bigram mode addresses word splitting or merging, not unrestricted phrase prediction. | Upstream Rust crate `symspell_rs` 7.0.1 is MIT, edition 2024, and declares Rust 1.91; the 6.8.4 release also declares Rust 1.91. Both are above Glide’s 1.78 MSRV. The upstream C# project describes dictionary precomputation/storage as the cost of faster lookup; each dictionary/model file has its own license/provenance. — [7.0.1 manifest](https://docs.rs/crate/symspell_rs/7.0.1/source/Cargo.toml.orig), [6.8.4 metadata](https://crates.io/crates/symspell_rs/6.8.4), [SymSpell algorithm](https://seekstorm.com/blog/1000x-spelling-correction/), [dictionary provenance](https://github.com/wolfgarbe/SymSpell#frequency-dictionary) | **Do not add the current crate at MSRV 1.78.** If the native backend’s candidate recall is measurably inadequate, benchmark a Glide-compatible bounded implementation or reevaluate only after an MSRV decision. Don’t use its upstream speed claim as a product latency estimate. |
| **Local prefix trie / radix trie** | Enumerates words that strictly extend a prefix; a node can also carry subtree frequency/top-k bounds for ranking or branch pruning. It does not find arbitrary edit-distance corrections or model context on its own. | `trie-rs` 0.4.2 is Rust 2021, MIT OR Apache-2.0, offers prefix/predictive search, and its repository says it tests Rust 1.75 with all features. Its latest crate release is May 2024, so current maintenance is not established by that release history. Glide could instead own a small internal implementation using its existing Rust/MSRV. — [`trie-rs` 0.4.2 docs](https://docs.rs/trie-rs/0.4.2/trie_rs/), [README/MSRV notes](https://github.com/laysakura/trie-rs#rust-version-supports), [crate version history](https://crates.io/crates/trie-rs/versions) | **Best first candidate enumerator** for local vocabulary and explicitly enabled project/user terms. Deduplicate and cap matches before ranking. A trie preserves prefix semantics; it must not be used as a typo corrector. |
| **Word and character n-grams** | Word n-grams can enumerate likely next words and rank a supplied prefix-completion list. Bounded beam expansion can form short phrases. Character n-grams can score partial/OOV strings, but need a candidate source and are not, by themselves, a trustworthy correction detector. | Glide already includes a read-only word unigram/bigram/trigram reranker. The paper *Real-Time Optimized N-gram for Mobile Devices* (Mani et al., IEEE ICSC 2019; arXiv preprint 2021, §D) describes a vocabulary trie for word completion plus n-gram reranking, and separate next-word prediction. Adhikary & Vertanen’s *Language Model Personalization for Improved Touchscreen Typing* (INTERSPEECH 2023, peer-reviewed, §§2–4) uses character n-grams and reports 9.9% relative keystroke-savings improvement and 36% relative word-error reduction against a static background model in simulated typing by 44 email users; it is not a terminal benchmark. — [Op-Ngram paper](https://arxiv.org/abs/2101.03967), [Adhikary & Vertanen](https://www.isca-archive.org/interspeech_2023/adhikary23_interspeech.html), [Glide ranker](../../src/spell/completion_ranker.rs) | **Recommended second deterministic layer.** Extend the data so context n-grams can enumerate top followers; use character scoring only as an optional reranker for candidates from the trie or personal vocabulary. Build or bundle data only after its provenance and size are clear. |
| **KenLM-style n-gram runtime** | Efficiently scores word sequences; its model does not itself choose a word vocabulary or generate a phrase. Prefix/next-word candidates still need an index or an explicit bounded search. | KenLM is C++, supports probing and compact trie model layouts, memory-mapped binaries, and macOS. Its 2011 WMT paper reports tradeoffs on large translation-language-model workloads, not Glide latency. Upstream code is LGPL-2.1-or-later with file-specific exceptions. A Rust FFI/community binding does not remove C++ build and license review; its MSRV needs checking against the exact release. — Heafield, *KenLM: Faster and Smaller Language Model Queries* (WMT 2011, peer-reviewed workshop paper, §§2–4), [paper](https://aclanthology.org/W11-2123/); Heafield et al., *Scalable Modified Kneser-Ney Language Model Estimation* (ACL 2013, peer-reviewed, estimation section), [paper](https://aclanthology.org/P13-2121/); [KenLM README/platforms](https://github.com/kpu/kenlm), [license](https://github.com/kpu/kenlm/blob/master/LICENSE) | **Defer as an embedded dependency.** Consider as an offline benchmark/training tool or later runtime only if Glide’s own data outgrows a simple Rust table and the C++/LGPL tradeoff is accepted. |
| **Small local neural predictor / phrase model** | Can predict next words or a multiword continuation from learned sequential context; open-ended generation needs stricter output and acceptance rules than lexical lookup. | Yu et al., *On-Device Neural Language Model Based Word Prediction* (COLING 2018 System Demonstrations, peer-reviewed, §§2–4) report 7.40 MB and 6.47 ms average prediction on a Samsung Galaxy S7; it is a keyboard word predictor, not a released Glide-ready model. The paper’s result establishes feasibility, not current Mac latency. — [ACL Anthology paper and PDF](https://aclanthology.org/C18-2028/) | **Defer custom model training until deterministic baselines are measured.** The paper’s model/weights/license were not verified as reusable artifacts; task-specific training could be a later way to keep the runtime small. |

- **Recent LLM evidence is mixed on utility and interactive cost.** Bahmani & Vertanen, *Personalization of Large Language Models for Predictive Typing* (COLM 2026 workshop paper, §§3–4 and Tables 1–2), report a 13% keystroke-savings increase over an n-gram model in simulated Enron-email typing, but their reported OPT-13B FP16 inference was on an NVIDIA A100; even their zero-left-context setting is listed at 0.115 seconds per character. This is not a small local Mac or terminal-prompt result. — [Paper](https://keithv.com/pub/personalizationllm/bahmani2026_personalization_llm.pdf), [COLM workshop listing](https://colm.eventhosts.cc/virtual/2026/3276)
- **A concrete optional runtime/model comparison point exists, but it is expensive and mismatched.** `llama.cpp` is MIT-licensed C/C++ and its macOS build enables Metal by default. Rust crate `llama-cpp-2` 0.1.161 is MIT OR Apache-2.0 and exposes a `metal` feature, but its manifest does not declare `rust-version`; the project says it tracks llama.cpp closely and does not meaningfully follow semver. Its low-level crate requires bindgen/clang. Therefore Rust 1.78 compatibility and upgrade safety must be proven, not inferred from its 2021 edition. — [llama.cpp build guide](https://github.com/ggml-org/llama.cpp/blob/master/docs/build.md), [license](https://github.com/ggml-org/llama.cpp/blob/master/LICENSE), [`llama-cpp-2` manifest](https://docs.rs/crate/llama-cpp-2/0.1.161/source/Cargo.toml), [binding README](https://github.com/utilityai/llama-cpp-rs)
- Qwen2.5-Coder-0.5B base is Apache-2.0, has a 32K context, and is trained for code including Fill-in-the-Middle (FIM); the report’s base-model HumanEval-FIM average is 77.7 across Python, Java, and JavaScript. The same report’s MultiPL-E Bash code-generation score is 7.0. Neither is a terminal-prompt completion benchmark. The official Q4_K_M GGUF size of 491 MB belongs to the **Instruct** repository, not the base FIM checkpoint. — Hui et al., *Qwen2.5-Coder Technical Report* (arXiv 2024, §6.1 Table 6 and §6.2 Table 7), [report](https://arxiv.org/html/2409.12186v3); [base model card](https://huggingface.co/Qwen/Qwen2.5-Coder-0.5B); [official Instruct GGUF files/sizes](https://huggingface.co/Qwen/Qwen2.5-Coder-0.5B-Instruct-GGUF)
- The runtime license and model license are separate from dictionary and training-corpus rights. SymSpell’s English frequency data, for example, is assembled from Google Books Ngram and SCOWL sources with their own terms; review those files independently before redistribution. — [SymSpell frequency dictionary notes](https://github.com/wolfgarbe/SymSpell#frequency-dictionary), [Google Books Ngram license](https://creativecommons.org/licenses/by/3.0/), [SCOWL license notes](http://wordlist.aspell.net/scowl-readme/)

### Inferences

- A local trie and word n-gram table can be implemented within Glide’s existing Rust 2021/MSRV boundary without a C++ runtime. A Rust crate such as `trie-rs` is an alternative if its maintenance/dependency surface is acceptable; prefix enumeration is simple enough that a dedicated implementation may better preserve tight resource limits.
- Use word n-grams for next-word candidate generation and short bounded phrase search; use the existing ranker for its current task of reranking supplied word completions. A character n-gram model can help rank user-specific or OOV candidates but should not authorize an edit or replace the trie/lexicon source.
- SymSpell is valuable when dictionary candidate lookup is proven to be a bottleneck or a recall gap. Glide currently has at most 16 native completion candidates and short bounded tokens, so importing a large precomputed delete index before measuring candidate recall would optimize a problem not yet demonstrated.
- The COLING 2018 result and COLM 2026 typing study support the claim that sequence models can improve keyboard prediction, but neither settles Glide’s choice: their task, hardware, context, model availability, and interactive workload differ. Keep any neural model optional, local, revision-pinned, explicitly installed, and acceptance-only.

### Gaps

- No reliable, current Apple Silicon measurement was found for Glide’s own `NSSpellChecker`, local trie/word n-gram engine, or Qwen/llama.cpp request path. Published mobile keyboard timings are not directly comparable.
- A specific, licensed dictionary and terminal-prompt training corpus have not been selected. Code/model licenses do not settle dataset or generated model-data terms.
- Compatibility of `llama-cpp-2` 0.1.161 and its transitive C++ build with Rust 1.78 was not verified. Do not mark it MSRV-compatible solely because its manifest uses edition 2021.

## 3. What staged Rust API, resource limits, and evaluation should Glide use?

### Takeaway

Build one bounded orchestration API over separate candidate providers and an explicit policy layer. First keep correction behavior intact and add deterministic prefix/next-word candidate enumeration; then evaluate character scoring and short phrase search; only then test a local neural phrase provider. Every result should be anchored to a trusted text snapshot and kind-specific edit, carry provenance and rank features, and permit abstention. The editor adapter applies nothing until the user accepts a fresh candidate.

### Cited Findings

- Glide’s package is a Rust 2021 binary, not a public Rust library, declares Rust 1.78, and currently links macOS Objective-C/AppKit bindings only for the existing spelling service. — [Glide `Cargo.toml`](../../Cargo.toml), [repository guide](../../AGENTS.md)
- Glide’s policy and protocol already depend on bounded candidates, validated source ranges, and fail-closed behavior; the existing `APPLY64` path is correction-specific and should not be overloaded with phrases. — [correction policy](../../src/spell/correction_policy.rs), [protocol report](../../src/spell/protocol_report.rs), [Zsh protocol validation](../../share/glide.zsh)
- Keyboard evaluation papers distinguish measures: Yu et al. report keystroke savings and word prediction rate; Näther reports detection/correction and clean-text metrics; the COLM 2026 workshop paper reports keystroke savings, perplexity, and hardware-specific inference time. These metrics do not substitute for Glide’s prompt-specific acceptance and false-correction rates. — [Yu et al., COLING 2018](https://aclanthology.org/C18-2028/), [Näther, LREC 2020](https://aclanthology.org/2020.lrec-1.228/), [Bahmani & Vertanen, COLM Workshop 2026](https://keithv.com/pub/personalizationllm/bahmani2026_personalization_llm.pdf)

### Inferences

#### Proposed API (illustrative pseudocode; this is **not** an existing Glide API)

```rust
// Proposed types only. Offsets are UTF-8 byte ranges in the immutable request snapshot.
enum SuggestionKind {
    Correction,       // replace one completed token; policy-controlled auto-apply only
    PrefixCompletion, // append to an unfinished token; typed prefix is immutable
    NextWord,         // insert one word at the current boundary
    PhraseCompletion, // insert a bounded multi-token continuation
}

struct SuggestionRequest<'a> {
    revision: u64,
    buffer: &'a str,
    cursor_byte: usize,
    kind: SuggestionKind,
    token_range: Option<std::ops::Range<usize>>,
    context: &'a str,
    limits: Limits,
}

struct Candidate {
    kind: SuggestionKind,
    replace: std::ops::Range<usize>,
    insert: String,
    source: CandidateSource,
    features: ScoreFeatures,          // edit distance, lexical/context score, etc.
    confidence: Option<Calibrated>,   // calibrated per kind; never raw LM probability
}

struct SuggestionBatch {
    revision: u64,
    candidates: Vec<Candidate>,
    abstain: Option<AbstainReason>,
}

trait CandidateProvider {
    fn candidates(
        &self,
        request: &SuggestionRequest<'_>,
        budget: &mut Budget,
    ) -> Result<Vec<Candidate>, ProviderError>;
}

fn suggest(request: SuggestionRequest<'_>) -> SuggestionBatch;
```

`CandidateProvider` should be implemented separately for the native spell service, local lexicon/trie, word/character n-gram tables, and any optional neural runtime. Deduplicate and rank in the orchestration layer; keep `CorrectionPolicy::auto_apply` separate. The UI adapter must verify revision, buffer/cursor snapshot, and edit anchor again at acceptance time. Reject stale or malformed candidates, and let the adapter—not a worker/model—modify the line. `AbstainReason` should make `NoCandidates`, `LowMargin`, `ProtectedToken`, `UntrustedSnapshot`, `UnsupportedInput`, `BudgetExceeded`, and `InvalidCandidate` ordinary empty-result cases. These boundaries are proposals based on Glide’s current range/protocol contracts. — [Glide policy](../../src/spell/correction_policy.rs), [line-state trust model](../../src/live_mode/line_state.rs), [protocol report](../../src/spell/protocol_report.rs)

Keep the API’s UTF-8 byte-range contract explicit. The generic PTY tracker currently trusts only supported ASCII edits and invalidates on non-ASCII or unknown input, so its adapter must abstain until that parser/tracker contract is deliberately extended and tested; a ZLE adapter can use its own authoritative buffer/cursor snapshot and translate ranges carefully. — [Glide input parser](../../src/live_mode/input_parser.rs), [line state](../../src/live_mode/line_state.rs)

#### Stages and hard bounds

1. **Stage 0 — measure without changing behavior.** Instrument current correction/completion candidate counts and cold/warm latency; test `NSSpellChecker` initialization/thread behavior; retain the current correction protocol and policy.
2. **Stage 1 — deterministic candidates.** Add a local prefix trie for safe bundled vocabulary and opt-in user/project terms; merge its strict-prefix candidates with `NSSpellChecker`; keep existing edit-distance and technical-term policy for corrections. Add a word n-gram index that can enumerate top next-word candidates instead of only reranking the current completion list.
3. **Stage 2 — bounded context and phrases.** Use word n-gram scores to rank prefix results and produce a small beam of one-to-four-token continuations. Add character n-gram scoring only if the evaluation shows a useful OOV/personal-vocabulary gain. Keep it a ranking signal, not correction authority.
4. **Stage 3 — optional local neural provider.** Compare a task-specific small word/phrase predictor first. If testing an existing model, use a pinned local model and `llama.cpp`/Metal only as an optional experiment; do not bundle or download a large model by default. Test the correct base/FIM versus instruct variant for the intended continuation task, and report artifact size separately from resident/runtime memory.

Initial ceilings below are **engineering proposals**, not external standards or measured Glide results:

| Resource | Proposed initial bound | Rationale |
|---|---:|---|
| Partial/completed token | 64 UTF-8 bytes | Reuses Glide’s current word/completion ceiling; preserve current eligibility rules. — [correction policy](../../src/spell/correction_policy.rs), [completion policy](../../src/spell/completion_policy.rs) |
| Left context | 256 UTF-8 bytes and at most 32 normalized word tokens | Reuses the existing context-byte bound; the token cap prevents unexpectedly dense n-gram/model input. — [completion policy](../../src/spell/completion_policy.rs) |
| Candidates per provider | 16 | Matches the existing native completion cap. — [native backend](../../src/spell/native_backend.rs) |
| Merged candidates / visible choices | 48 total after source caps; show at most 3 | Hard bound across at most three initial sources; UI should not turn into an unbounded picker. |
| Correction search | Preserve current accepted edit-distance range (1–2); reject anything outside the existing policy | Candidate generation must not relax correction policy. — [correction policy](../../src/spell/correction_policy.rs) |
| Phrase search | At most 4 added tokens, 96 output bytes, beam width 8, and 128 n-gram expansions per request | Bounds combinatorial growth while allowing a short phrase; tune against prompt evaluation. |
| Neural request | One in-flight request, at most 128 model input tokens and 8 generated tokens; cancel/discard if revision changes | Prevents unbounded generation and stale UI work; the model remains optional and local. |
| Interactive scheduling | Latest request wins; no model/native call should block byte forwarding; use a soft deterministic work budget and measure p95 before enabling live preview | Glide’s PTY path forwards input synchronously and the current native call path is synchronous. — [PTY session](../../src/live_mode/pty_session.rs), [architecture notes](../Glide%20Predictive%20Typing%20Strategy/glide-architecture.md) |

For output policy, show predictions but never silently apply `NextWord` or `PhraseCompletion`. Tab can accept a visible, current candidate only in an explicit accept-on-Tab mode; default Tab behavior should remain ordinary completion or pass-through. If no fresh suggestion is visible, forward/use the original Tab behavior. Do not let a prediction model rewrite already typed text or authorize execution. — [ZLE behavior and Tab tradeoff](../Glide%20Predictive%20Typing%20Strategy/macos-integration.md), [PTY input contract](../../AGENTS.md)

#### Evaluation gates

- Build a frozen, human-reviewed set with separate slices for isolated non-word typos; contextual/real-word errors; keyboard-neighbor, insertion/deletion, and transposition errors; clean AI prompts; and command-oriented text with flags, paths, URLs, numbers, package names, identifiers, code, shell metacharacters, and multilingual input. Keep the clean slice large enough to expose harmful false positives. LREC 2020 provides error-category and clean-text evaluation precedent; TOEFL-Spell supplies authentic contextual non-word examples but is not a terminal dataset. — [Näther 2020](https://aclanthology.org/2020.lrec-1.228/), [Flor et al. 2019](https://aclanthology.org/W19-4407/)
- **Correction:** report candidate recall@k, precision among automatically changed tokens, error coverage/recall, false corrections on clean prompts, and precision-versus-coverage as abstention thresholds move. Keep technical-token and clean-text stability as release gates. Do not use whole-sentence accuracy alone.
- **Prefix completion:** report exact top-1/top-3 completion, accepted suffix characters, acceptance/dismissal/undo, and breakdowns for natural-language words versus technical/project terms.
- **Next word and phrase:** report top-1/top-3, MRR, accepted characters/keystrokes saved, phrase acceptance versus dismissal, and rates by natural-language prompt, shell-like input, code, and identifiers.
- **Runtime:** measure p50/p95/p99 key-to-candidate latency, cold process/model startup separately from warm inference, resident memory, packaged/index/model bytes, and any extra input-forwarding time on documented Macs. The 6.47 ms keyboard paper result and Qwen/LLM tokens-per-second figures are not Glide’s end-to-end metric.
- Do not retain raw prompts by default for training or telemetry. Public academic corpora can be used as reference sets only after their data licenses and redistribution terms are reviewed; a prompt-specific clean/error suite should be authored or collected with explicit consent and held locally.

#### Corrections and additions to the existing strategy notes

- A trie is a practical MSRV-compatible option that was not singled out in the earlier dependency notes: `trie-rs` 0.4.2 documents predictive prefix search and Rust 1.75 testing under MIT OR Apache-2.0. It is an index, not a context model; its 2024 release date argues for checking maintenance before adopting it. — [`trie-rs` docs](https://docs.rs/trie-rs/0.4.2/trie_rs/), [MSRV/license](https://github.com/laysakura/trie-rs#rust-version-supports)
- Pinning `symspell_rs` 6.8.4 does **not** solve the current MSRV mismatch: its published metadata says Rust 1.91, as does 7.0.1. Recheck exact crate metadata before any future pin. — [6.8.4 crates.io metadata](https://crates.io/crates/symspell_rs/6.8.4), [7.0.1 manifest](https://docs.rs/crate/symspell_rs/7.0.1/source/Cargo.toml.orig)
- Keep Qwen’s evidence attached to the exact artifact: 77.7 is the base model’s HumanEval-FIM average, 7.0 is its MultiPL-E Bash code-generation score, while 491 MB is the official Instruct GGUF Q4_K_M file size. None measures Glide prompt completion. The base card explicitly positions the base model for FIM rather than conversation; test model/task alignment before selecting an Instruct GGUF for free continuation. — [Qwen report §6.1–6.2](https://arxiv.org/html/2409.12186v3), [base card](https://huggingface.co/Qwen/Qwen2.5-Coder-0.5B), [Instruct GGUF](https://huggingface.co/Qwen/Qwen2.5-Coder-0.5B-Instruct-GGUF)

### Gaps

- No numeric confidence threshold, model-size ceiling, or latency target in this note is a validated product result. Keep the earlier report’s proposed p95 preview gate (under 100 ms) explicitly labeled as a proposal until measured on target Macs and prompt fixtures. — [existing strategy report](../../reports/Glide%20Predictive%20Typing%20Strategy.md)
- The first product surface is still a product decision: shell prompt with ZLE-owned buffer, or the prompt inside a running AI CLI. A generic PTY child does not expose authoritative buffer/cursor state; engine output must not be displayed or applied there without an adapter that owns that state. — [Glide line tracker](../../src/live_mode/line_state.rs), [PTY session](../../src/live_mode/pty_session.rs)
