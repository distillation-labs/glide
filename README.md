# Glide

Glide fixes spelling while you type in terminal AI tools on macOS. You
install one small program. You then start your AI tool through Glide, as
usual. When you finish a misspelled word and press Space, Glide can fix
that word for you before the tool sees it.

Glide is free and open source software. It runs fully on your Mac. It
does not send your text to any server.

## Install

Glide works only on macOS, because it uses the spell checker built into
macOS.

Install it with Homebrew. The Glide repo itself serves as the tap, so
there is no extra repo to maintain:

```bash
brew tap distillation-labs/tools https://github.com/distillation-labs/glide.git
brew trust distillation-labs/tools
brew install distillation-labs/tools/glide
```

Use the full name when you install and update. An unrelated app also
answers to the short name `glide` in Homebrew. Update later with:

```bash
brew upgrade distillation-labs/tools/glide
```

## Use it

Start your AI tool through Glide instead of starting it directly.

```bash
glide exec opencode
glide exec copilot
glide exec claude
glide exec codex
glide exec gemini
```

Any terminal tool works this way, not only these examples. You can pass
the tool's own options after its name. For example, options you normally
give to OpenCode still go to OpenCode.

Type as you normally would. When you press Space after a word, Glide
checks that one word. If the word looks like a simple typo, Glide erases
it and types the correction. Then it sends your Space as usual. If the
word looks fine, or Glide is not sure, it changes nothing.

When you quit the tool, Glide quits too. Your tool will not notice that
Glide was in the middle, and its exit code and output stay unchanged.

## How it works

1. Glide starts your tool inside a private terminal that Glide controls.
2. Glide watches the words you type and keeps track of the current line.
3. On Space, Glide asks the macOS spell checker about the last word alone.
4. Glide applies a fix only when the suggestion is close and uses the same
   capital letters. Otherwise it leaves your text alone.
5. On Tab in the optional zsh helper, Glide first offers any typo
   correction. If there is none, it can complete a final ASCII word
   prefix at the end of the line using macOS dictionary suggestions.
   When nearby text suggests a coding task, a built-in technical name
   can take priority over a generic word only when the prefix identifies
   it unambiguously.

Completion uses macOS dictionary suggestions. A small offline n-gram ranker
blends a coding-focused table with a general-English table to reorder those
candidates when the bounded context is at least 20 bytes and includes an
explicit coding cue; elsewhere native order is preserved. The blended ranker
is fully local and makes no runtime network requests.

Some common coding typos are also fixed from a small built-in list, even
when the macOS dictionary does not know them.

## Good to know

- Glide fixes only the last word, and only when your cursor is at the end
  of the line. It works when you press Space, not on each letter.
- Glide skips words that look like code. Words with numbers, symbols, or
  mixed capital and small letters are left alone. Known technical words,
  such as `webpack` or `supabase`, are also left alone.
- Glide cannot tell whether you are in a prompt, a code block, or an
  editor inside your tool. A normal word in code can still be changed.
- Paste, mouse clicks, and non-English typing stop Glide from tracking
  the line. Fixing starts again on your next line.
- A suggestion can still be wrong. Glide checks how close the letters
  are, not what you meant to say.
- Glide works only in a terminal. It cannot help inside an editor, such
  as the Copilot chat in VS Code.

## Check one line of text

Scripts and shell tools can ask Glide to check a full line at once.

```bash
glide check --text "Explian how neurel networks works"
```

```text
MESSAGE Explian Explain 0 7
MESSAGE neurel neural 12 18
APPLY Explain how neural networks works
APPLY64 RXhwbGFpbiBob3cgbmV1cmFsIG5ldHdvcmtzIHdvcmtz
```

Each `MESSAGE` line names one word, its fix, and where the word sits in
your text. `APPLY64` holds the full corrected line, encoded so scripts
can read it safely. Empty output means Glide found nothing to fix.

## Complete a word

Scripts and shell tools can ask Glide to complete a word from an ASCII
prefix, optionally providing the text immediately before it as context:

```bash
glide complete --prefix "..."
glide complete --prefix "receiv" --context "please "
```

When a completion is available, Glide prints exactly
`COMPLETION <full word>` followed by a newline. No suggestion produces
empty output. Completion starts with macOS dictionary candidates and also
uses a small built-in list of technical names. In long contexts with an
explicit coding cue, an offline n-gram ranker may reorder the native
candidates. Protected technical names retain their existing precedence
and ambiguity rules. No model is downloaded and no runtime network is used.

The bundled n-gram tables are derived from OpenAssistant/oasst2 and are
licensed under Apache-2.0; see `LICENSE-OASST2`.

## Suggest for shell integrations

Scripts can use one command to prefer a correction and fall back to a
completion of the final prefix on the last line:

```bash
glide suggest --text "please receiv"
```

When a correction is available, `suggest` prints the same `MESSAGE`,
`APPLY`, and `APPLY64` records as `check`. Otherwise, a matching final
ASCII prefix can produce `COMPLETION <full word>`; no result produces
empty output. Corrections query the word alone. Completion uses the preceding
text as bounded context.

## Optional: use it in your shell

Glide also has an optional helper for the zsh shell. It checks the line
you are typing before you run it. Load it with this command:

```zsh
source ./share/glide.zsh
```

Space and Enter show a hint. Tab applies a typo fix when one is available;
otherwise Glide completes a final ASCII word prefix at the end of the
current line using the preceding text as context, then falls back to
normal shell completion. This helper is separate from the terminal mode
above, and it does not change running tools.

## Build from source

You need macOS and Rust 1.78 or newer.

```bash
cargo build --release
./target/release/glide --help
```

## For contributors

Run these checks after you change code:

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test --locked
zsh -n share/glide.zsh
zsh -f tests/zsh_protocol.zsh
```

The main source files are `src/main.rs` for commands, `src/live_mode/`
for the terminal session, and `src/spell/` for spelling and output.

### Regenerate the completion ranker

The checked-in completion tables are reproducible from the pinned OASST2
training split. PyArrow is needed only for regeneration:

```bash
python3 -m pip install pyarrow
curl -L 'https://huggingface.co/datasets/OpenAssistant/oasst2/resolve/179dd21fc55192153d94adb0e0ce8f69e222bf75/data/train-00000-of-00001-88ba0162028a73fc.parquet' -o /tmp/oasst2-train.parquet
python3 scripts/generate-completion-ranker.py --input /tmp/oasst2-train.parquet
```

The coding-focused and general-English tables are blended at runtime with
50% and 50% log-score weights. The generated tables and binary offset indexes
are included with Glide; runtime does not require PyArrow or the source dataset.


## Releasing

1. Bump `version` in `Cargo.toml`, then run `cargo update -w`.
2. Commit, then push a `vX.Y.Z` tag. Automation tests the code, builds
   the app for Intel and Apple silicon Macs, and publishes the release.
3. Update `tag:` in `Formula/glide.rb` to the new version, then push
   `main`. Users then update with `brew upgrade distillation-labs/tools/glide`.

## License

Glide's code is MIT. The bundled completion ranker data is derived from
OpenAssistant/oasst2 (Apache-2.0); see `LICENSE-OASST2` for the data license.
