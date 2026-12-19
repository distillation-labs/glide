#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")"

cargo build --release --locked --quiet

python3 - <<'PY'
import base64
import math
import statistics
import subprocess
import time
import errno
import fcntl
import os
import pty
import select
import signal
import struct
import sys
import termios

BIN = "./target/release/glide"
CASES = [
    ("Explian how neurel networks work", "Explain how neural networks work", True),
    ("pleaes refractor this functon", "please refactor this function", True),
    ("Fix teh authntication bug", "Fix the authentication bug", True),
    ("recieve the request and serialise it", "receive the request and serialize it", True),
    ("Add unit tests for the parser", "Add unit tests for the parser", False),
    ("Show git diff and explainn it", "Show git diff and explain it", True),
    ("Update the TypeScript componant", "Update the TypeScript component", True),
    ("Use kubectl to deply the servcie", "Use kubectl to deploy the service", True),
    ("Can you implement this API endpoint", "Can you implement this API endpoint", False),
    ("definatly add better errror handeling", "definitely add better error handling", True),
    ("Fix improvment in the parser cache", "Fix improvement in the parser cache", True),
    ("OpenCode should use the same protocol", "OpenCode should use the same protocol", False),
    ("Claude Code should accept this prompt", "Claude Code should accept this prompt", False),
    ("Gemini and Codex can call glide check", "Gemini and Codex can call glide check", False),
    ("Grok Build and Pi are coding harnesses", "Grok Build and Pi are coding harnesses", False),
    ("Keep src/lib.rs foo_bar and x86_64 unchanged", "Keep src/lib.rs foo_bar and x86_64 unchanged", False),
    ("independant", "independent", True),
    ("treshold", "threshold", True),
    ("responce", "response", True),
    ("consistant", "consistent", True),
    ("minumum", "minimum", True),
    ("seperation", "separation", True),
    ("knowlege", "knowledge", True),
    ("manuever", "maneuver", True),
    ("succesful", "successful", True),
    ("acquitance", "acquaintance", True),
    ("mispeling", "misspelling", True),
    ("accomodation", "accommodation", True),
    ("seperately", "separately", True),
    ("definately", "definitely", True),
    ("tommorow", "tomorrow", True),
    ("Use responsable_name as the identifier", "Use responsable_name as the identifier", False),
    ("Inngest Meltano Valibot Gunicorn Traefik Kustomize pytest Qdrant", "Inngest Meltano Valibot Gunicorn Traefik Kustomize pytest Qdrant", False),
    ("Kubernetes OpenTelemetry GraphQL Graph CloudFront Svelte SvelteKit ClickHouse Cloudflare LangChain Tailwind TailwindCSS Terraform Dockerfile TypeScript PostgreSQL fooBar my_api_v2 src/lib.rs x86_64 OAuth2 Nuxt React ReactJS Rust Rustfmt Git GitHub GitLab SQL SQLite SQLx Next NextJS Node NodeJS", "Kubernetes OpenTelemetry GraphQL Graph CloudFront Svelte SvelteKit ClickHouse Cloudflare LangChain Tailwind TailwindCSS Terraform Dockerfile TypeScript PostgreSQL fooBar my_api_v2 src/lib.rs x86_64 OAuth2 Nuxt React ReactJS Rust Rustfmt Git GitHub GitLab SQL SQLite SQLx Next NextJS Node NodeJS", False),
]

# Negative cases cover impossible prefixes and ambiguous protected roots.
# They should produce no context-forced completion.
COMPLETION_CASES = [
    ("expl", "explain", {"explain"}),
    ("neura", "neural", {"neural"}),
    ("pleas", "please", {"please"}),
    ("receiv", "receive", {"receive", "received"}),
    ("servi", "service", {"service"}),
    ("netw", "network", {"network"}),
    ("functi", "function", {"function"}),
    ("erro", "error", {"error"}),
]
TECHNICAL_COMPLETION_CASES = [
    ("qdr", "qdrant"),
    ("pyte", "pytest"),
    ("inng", "inngest"),
    ("traef", "traefik"),
    ("kustom", "kustomize"),
    ("valib", "valibot"),
    ("gunic", "gunicorn"),
    ("nux", "nuxt"),
    ("nodej", "nodejs"),
    ("reactj", "reactjs"),
    ("rustf", "rustfmt"),
    ("gith", "github"),
    ("gitl", "gitlab"),
    ("nextj", "nextjs"),
    ("sqlit", "sqlite"),
]
CONTEXT_COMPLETION_CASES = [
    ("receiv", "please ", "receive"),
    ("receiv", "I will ", "receive"),
    ("receiv", "we have ", "received"),
    ("functi", "write a ", "function"),
    ("functi", "write the ", "function"),
    ("servi", "start a ", "service"),
    ("servi", "use our ", "services"),
    ("configu", "update the ", "configuration"),
    ("expla", "please ", "explain"),
    ("compon", "change this ", "component"),
    ("correc", "apply a ", "correction"),
    ("addres", "send the ", "address"),
    ("melt", "install ", "meltano"),
    ("postgr", "query ", "postgresql"),
    ("kube", "deploy the ", "kubernetes"),
    ("graphq", "query the ", "graphql"),
    ("sveltek", "deploy the ", "sveltekit"),
    ("click", "query ", "clickhouse"),
    ("cloudfl", "configure ", "cloudflare"),
    ("langc", "install ", "langchain"),
    ("tailwindc", "install ", "tailwindcss"),
    ("terrafo", "configure ", "terraform"),
    ("reactj", "install ", "reactjs"),
    ("rustf", "install ", "rustfmt"),
    ("gith", "install ", "github"),
    ("gitl", "install ", "gitlab"),
    ("nextj", "install ", "nextjs"),
    ("sqlit", "install ", "sqlite"),
    ("nodej", "server in ", "nodejs"),
]
CONTEXT_COMPLETION_NEGATIVE_CASES = [
    ("xqz", "please use "),
    ("zzqv", "I will update "),
    ("qzx", "we have received "),
    ("node", "initial server in "),
]

COMPLETION_NEGATIVE_PREFIXES = ["xqz", "zzqv", "qzx"]

# These words are absent from the exact-correction map, so this lane measures
# native spell-checker autocorrection independently of the prompt exact-map lane.
NATIVE_AUTOCORRECTION_CASES = [
    ("occassion", "occasion"),
    ("begining", "beginning"),
    ("concensus", "consensus"),
    ("occuring", "occurring"),
    ("thier", "their"),
    ("enviroment", "environment"),
    ("refered", "referred"),
    ("cieling", "ceiling"),
    ("goverment", "government"),
    ("compairison", "comparison"),
    ("appeareance", "appearance"),
    ("begginning", "beginning"),
    ("convinient", "convenient"),
    ("existance", "existence"),
    ("maintainance", "maintenance"),
    ("occurrance", "occurrence"),
    ("sucessful", "successful"),
    ("tommorrow", "tomorrow"),
    ("tranlation", "translation"),
    ("untill", "until"),
    ("wierd", "weird"),
    ("enviromental", "environmental"),
    ("acheive", "achieve"),
    ("arguement", "argument"),
    ("calender", "calendar"),
    ("comming", "coming"),
    ("definitly", "definitely"),
    ("embarass", "embarrass"),
    ("fourty", "forty"),
    ("liason", "liaison"),
    ("posession", "possession"),
    ("publically", "publicly"),
    ("secratary", "secretary"),
    ("maintenence", "maintenance"),
    ("reccomend", "recommend"),
    ("committment", "commitment"),
    ("prefered", "preferred"),
    ("beginining", "beginning"),
    ("excercise", "exercise"),
    ("foriegn", "foreign"),
    ("priviledge", "privilege"),
    ("occassionally", "occasionally"),
    ("succesfully", "successfully"),
    ("noticable", "noticeable"),
    ("acommodate", "accommodate"),
]

WARMUP_ROUNDS = 1
MEASURED_ROUNDS = 7
NATIVE_MEASURED_ROUNDS = 7
COMPLETION_MEASURED_ROUNDS = 10
COMPLETION_TIMEOUT_SECONDS = 5
CONTEXT_COMPLETION_MEASURED_ROUNDS = 10
TECHNICAL_COMPLETION_MEASURED_ROUNDS = 10

SUGGEST_MEASURED_INVOCATIONS = 100


def check(source):
    started = time.perf_counter_ns()
    completed = subprocess.run(
        [BIN, "check", "--text", source],
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        check=False,
    )
    elapsed_ms = (time.perf_counter_ns() - started) / 1_000_000
    if completed.returncode != 0:
        raise SystemExit(
            f"benchmark check failed for {source!r}: exit {completed.returncode}: "
            f"{completed.stderr.decode('utf-8', 'replace')}"
        )
    if completed.stderr:
        raise SystemExit(f"benchmark emitted stderr for {source!r}: {completed.stderr!r}")

    try:
        lines = completed.stdout.decode("utf-8", "strict").splitlines()
    except UnicodeDecodeError as error:
        raise SystemExit(f"invalid correction UTF-8 for {source!r}: {error}") from error
    if not lines:
        return source, elapsed_ms
    if len(lines) < 3 or not lines[-2].startswith("APPLY ") or not lines[-1].startswith("APPLY64 "):
        raise SystemExit(f"malformed correction protocol for {source!r}: {lines!r}")

    source_bytes = source.encode("utf-8")
    corrected = bytearray()
    cursor = 0
    for line in lines[:-2]:
        fields = line.split(" ")
        if len(fields) != 5 or fields[0] != "MESSAGE":
            raise SystemExit(f"malformed MESSAGE record for {source!r}: {line!r}")
        original, replacement = fields[1], fields[2]
        try:
            start, end = int(fields[3]), int(fields[4])
        except ValueError as error:
            raise SystemExit(f"invalid MESSAGE span for {source!r}: {line!r}") from error
        original_bytes = original.encode("utf-8")
        if start < cursor or end <= start or end > len(source_bytes):
            raise SystemExit(f"invalid MESSAGE range for {source!r}: {line!r}")
        if source_bytes[start:end] != original_bytes:
            raise SystemExit(f"MESSAGE original does not match source for {source!r}: {line!r}")
        corrected.extend(source_bytes[cursor:start])
        corrected.extend(replacement.encode("utf-8"))
        cursor = end
    corrected.extend(source_bytes[cursor:])

    apply_text = lines[-2][6:]
    apply64 = lines[-1][8:]
    try:
        apply64_text = base64.b64decode(apply64, validate=True).decode("utf-8", "strict")
    except Exception as error:
        raise SystemExit(f"invalid APPLY64 for {source!r}: {error}") from error
    expected = corrected.decode("utf-8", "strict")
    if apply_text != expected or apply64_text != expected:
        raise SystemExit(f"MESSAGE/APPLY/APPLY64 disagree for {source!r}: {lines!r}")
    return expected, elapsed_ms


def complete(prefix, context=None):
    command = [BIN, "complete", "--prefix", prefix]
    if context is not None:
        command.extend(["--context", context])
    label = f"{prefix!r}" if context is None else f"{prefix!r} with context {context!r}"
    started = time.perf_counter_ns()
    try:
        completed = subprocess.run(
            command,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            check=False,
            timeout=COMPLETION_TIMEOUT_SECONDS,
        )
    except subprocess.TimeoutExpired as error:
        raise SystemExit(f"benchmark completion timed out for {label}") from error
    elapsed_ms = (time.perf_counter_ns() - started) / 1_000_000
    if completed.returncode != 0:
        raise SystemExit(
            f"benchmark completion failed for {label}: exit {completed.returncode}: "
            f"{completed.stderr.decode('utf-8', 'replace')}"
        )
    if completed.stderr:
        raise SystemExit(f"benchmark completion emitted stderr for {label}: {completed.stderr!r}")
    if not completed.stdout:
        return None, elapsed_ms
    if not completed.stdout.endswith(b"\n"):
        raise SystemExit(f"malformed completion protocol for {label}: missing newline")
    try:
        lines = completed.stdout.decode("utf-8", "strict").splitlines()
    except UnicodeDecodeError as error:
        raise SystemExit(f"invalid completion UTF-8 for {label}: {error}") from error
    if len(lines) != 1 or not lines[0].startswith("COMPLETION "):
        raise SystemExit(f"malformed completion protocol for {label}: {lines!r}")
    word = lines[0][11:]
    if not word or "\n" in word:
        raise SystemExit(f"malformed completion value for {label}: {word!r}")
    return word, elapsed_ms

def suggest(text):
    started = time.perf_counter_ns()
    completed = subprocess.run(
        [BIN, "suggest", "--text", text],
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        check=False,
        timeout=COMPLETION_TIMEOUT_SECONDS,
    )
    elapsed_ms = (time.perf_counter_ns() - started) / 1_000_000
    if completed.returncode != 0:
        raise SystemExit(
            f"benchmark suggest failed for {text!r}: exit {completed.returncode}: "
            f"{completed.stderr.decode('utf-8', 'replace')}"
        )
    if completed.stderr:
        raise SystemExit(f"benchmark suggest emitted stderr for {text!r}: {completed.stderr!r}")
    try:
        lines = completed.stdout.decode("utf-8", "strict").splitlines()
    except UnicodeDecodeError as error:
        raise SystemExit(f"invalid suggest UTF-8 for {text!r}: {error}") from error

    if lines and lines[0].startswith("COMPLETION "):
        if len(lines) != 1 or not completed.stdout.endswith(b"\n"):
            raise SystemExit(f"malformed suggest completion protocol for {text!r}: {lines!r}")
        word = lines[0][11:]
        if not word or "\n" in word:
            raise SystemExit(f"malformed suggest completion value for {text!r}: {word!r}")
        return "completion", word, elapsed_ms

    if len(lines) < 3 or not lines[-2].startswith("APPLY ") or not lines[-1].startswith("APPLY64 "):
        raise SystemExit(f"malformed suggest correction protocol for {text!r}: {lines!r}")
    source_bytes = text.encode("utf-8")
    corrected = bytearray()
    cursor = 0
    for line in lines[:-2]:
        fields = line.split(" ")
        if len(fields) != 5 or fields[0] != "MESSAGE":
            raise SystemExit(f"malformed suggest MESSAGE record for {text!r}: {line!r}")
        original, replacement = fields[1], fields[2]
        try:
            start, end = int(fields[3]), int(fields[4])
        except ValueError as error:
            raise SystemExit(f"invalid suggest MESSAGE span for {text!r}: {line!r}") from error
        original_bytes = original.encode("utf-8")
        if start < cursor or end <= start or end > len(source_bytes):
            raise SystemExit(f"invalid suggest MESSAGE range for {text!r}: {line!r}")
        if source_bytes[start:end] != original_bytes:
            raise SystemExit(f"suggest MESSAGE original does not match input for {text!r}: {line!r}")
        corrected.extend(source_bytes[cursor:start])
        corrected.extend(replacement.encode("utf-8"))
        cursor = end
    corrected.extend(source_bytes[cursor:])
    expected = corrected.decode("utf-8", "strict")
    apply_text = lines[-2][6:]
    try:
        apply64_text = base64.b64decode(lines[-1][8:], validate=True).decode("utf-8", "strict")
    except Exception as error:
        raise SystemExit(f"invalid suggest APPLY64 for {text!r}: {error}") from error
    if apply_text != expected or apply64_text != expected:
        raise SystemExit(f"suggest MESSAGE/APPLY/APPLY64 disagree for {text!r}: {lines!r}")
    return "correction", expected, elapsed_ms








def run_round():
    return [check(source) for source, _expected, _has_typos in CASES]


run_round()  # One unmeasured correction warmup, as in the original benchmark.
prompt_latencies = []
measured_results = []
exact_map_latencies = []
for _ in range(MEASURED_ROUNDS):
    round_results = run_round()
    measured_results.extend(round_results)
    prompt_latencies.extend(latency for _actual, latency in round_results)
    exact_map_latencies.extend(
        latency
        for (_source, _expected, has_typos), (_actual, latency) in zip(CASES, round_results)
        if has_typos
    )
exact_typos = 0
total_typos = 0
exact_clean = 0
total_clean = 0
harmful_clean = 0
for round_index in range(MEASURED_ROUNDS):
    round_results = measured_results[round_index * len(CASES):(round_index + 1) * len(CASES)]
    for (_source, expected, has_typos), (actual, _latency) in zip(CASES, round_results):
        exact = actual == expected
        if has_typos:
            total_typos += 1
            exact_typos += exact
        else:
            total_clean += 1
            exact_clean += exact
            harmful_clean += not exact

missed_typo_prompts = total_typos - exact_typos
p50_ms = statistics.median(prompt_latencies)
p95_ms = sorted(prompt_latencies)[math.ceil(0.95 * len(prompt_latencies)) - 1]
prompt_exact = exact_typos + exact_clean
exact_map_p50_ms = statistics.median(exact_map_latencies)
exact_map_p95_ms = sorted(exact_map_latencies)[math.ceil(0.95 * len(exact_map_latencies)) - 1]
print(f"METRIC prompt_latency_samples={len(prompt_latencies)}")
print(f"METRIC prompt_latency_p50_ms={p50_ms:.6f}")
print(f"METRIC prompt_latency_p95_ms={p95_ms:.6f}")
print(f"METRIC exact_map_latency_samples={len(exact_map_latencies)}")
print(f"METRIC exact_map_latency_p50_ms={exact_map_p50_ms:.6f}")
print(f"METRIC exact_map_latency_p95_ms={exact_map_p95_ms:.6f}")
print(f"METRIC typo_exact={exact_typos}/{total_typos}")
print(f"METRIC typo_exact_pct={100.0 * exact_typos / total_typos:.6f}")
print(f"METRIC clean_exact={exact_clean}/{total_clean}")
print(f"METRIC clean_exact_pct={100.0 * exact_clean / total_clean:.6f}")
print(f"METRIC prompt_exact={prompt_exact}/{len(measured_results)}")
print(f"METRIC prompt_exact_pct={100.0 * prompt_exact / len(measured_results):.6f}")
print(f"METRIC missed_typo_prompts={missed_typo_prompts}")
print(f"METRIC harmful_clean_prompts={harmful_clean}")
for _ in range(WARMUP_ROUNDS):
    for source, _expected in NATIVE_AUTOCORRECTION_CASES:
        check(source)
native_latencies = []
native_exact = 0
native_total = 0
for _ in range(NATIVE_MEASURED_ROUNDS):
    for source, expected in NATIVE_AUTOCORRECTION_CASES:
        actual, elapsed_ms = check(source)
        native_latencies.append(elapsed_ms)
        native_total += 1
        native_exact += actual == expected
native_p50_ms = statistics.median(native_latencies)
native_p95_ms = sorted(native_latencies)[math.ceil(0.95 * len(native_latencies)) - 1]
print(f"METRIC native_autocorrection_latency_samples={len(native_latencies)}")
print(f"METRIC native_autocorrection_latency_p50_ms={native_p50_ms:.6f}")
print(f"METRIC native_autocorrection_latency_p95_ms={native_p95_ms:.6f}")
print(f"METRIC native_autocorrection_exact={native_exact}/{native_total}")
print(f"METRIC native_autocorrection_exact_pct={100.0 * native_exact / native_total:.6f}")
SUGGEST_CORRECTION_CASE = ("mispeling", "misspelling")
SUGGEST_CONTEXT_COMPLETION_CASE = ("please receiv", "please receive")
SUGGEST_EXACT_MAP_CASE = ("teh", "the")
source, expected = SUGGEST_EXACT_MAP_CASE
kind, actual, _elapsed_ms = suggest(source)
if kind != "correction" or actual != expected:
    raise SystemExit(
        f"suggest exact-map warmup mismatch for {source!r}: "
        f"expected correction {expected!r}, got {kind} {actual!r}"
    )
suggest_exact_map_latencies = []
suggest_exact_map_exact = 0
for _ in range(SUGGEST_MEASURED_INVOCATIONS):
    kind, actual, elapsed_ms = suggest(source)
    suggest_exact_map_latencies.append(elapsed_ms)
    if kind != "correction" or actual != expected:
        raise SystemExit(
            f"suggest exact-map mismatch for {source!r}: "
            f"expected correction {expected!r}, got {kind} {actual!r}"
        )
    suggest_exact_map_exact += 1
suggest_exact_map_p50_ms = statistics.median(suggest_exact_map_latencies)
suggest_exact_map_p95_ms = sorted(suggest_exact_map_latencies)[
    math.ceil(0.95 * len(suggest_exact_map_latencies)) - 1
]
print(f"METRIC suggest_exact_map_latency_samples={len(suggest_exact_map_latencies)}")
print(f"METRIC suggest_exact_map_latency_p50_ms={suggest_exact_map_p50_ms:.6f}")
print(f"METRIC suggest_exact_map_latency_p95_ms={suggest_exact_map_p95_ms:.6f}")
print(f"METRIC suggest_exact_map_exact={suggest_exact_map_exact}/{len(suggest_exact_map_latencies)}")

suggest_correction_latencies = []
suggest_correction_exact = 0
for _ in range(SUGGEST_MEASURED_INVOCATIONS):
    source, expected = SUGGEST_CORRECTION_CASE
    kind, actual, elapsed_ms = suggest(source)
    suggest_correction_latencies.append(elapsed_ms)
    if kind != "correction" or actual != expected:
        raise SystemExit(
            f"suggest correction mismatch for {source!r}: expected {expected!r}, "
            f"got {kind} {actual!r}"
        )
    suggest_correction_exact += 1
suggest_correction_p50_ms = statistics.median(suggest_correction_latencies)
suggest_correction_p95_ms = sorted(suggest_correction_latencies)[
    math.ceil(0.95 * len(suggest_correction_latencies)) - 1
]
print(f"METRIC suggest_correction_latency_samples={len(suggest_correction_latencies)}")
print(f"METRIC suggest_correction_latency_p50_ms={suggest_correction_p50_ms:.6f}")
print(f"METRIC suggest_correction_latency_p95_ms={suggest_correction_p95_ms:.6f}")
print(f"METRIC suggest_correction_exact={suggest_correction_exact}/{len(suggest_correction_latencies)}")

suggest_context_completion_latencies = []
suggest_context_completion_exact = 0
for _ in range(SUGGEST_MEASURED_INVOCATIONS):
    source, expected = SUGGEST_CONTEXT_COMPLETION_CASE
    kind, actual, elapsed_ms = suggest(source)
    suggest_context_completion_latencies.append(elapsed_ms)
    if kind != "completion":
        raise SystemExit(
            f"suggest contextual completion mismatch for {source!r}: "
            f"expected completion, got {kind} {actual!r}"
        )
    before_prefix, _separator, _prefix = source.rpartition(" ")
    actual_text = f"{before_prefix} {actual}" if before_prefix else actual
    if actual_text != expected:
        raise SystemExit(
            f"suggest contextual completion mismatch for {source!r}: "
            f"expected {expected!r}, got {actual_text!r}"
        )
    suggest_context_completion_exact += 1
suggest_context_completion_p50_ms = statistics.median(suggest_context_completion_latencies)
suggest_context_completion_p95_ms = sorted(suggest_context_completion_latencies)[
    math.ceil(0.95 * len(suggest_context_completion_latencies)) - 1
]
print(f"METRIC suggest_context_completion_latency_samples={len(suggest_context_completion_latencies)}")
print(f"METRIC suggest_context_completion_latency_p50_ms={suggest_context_completion_p50_ms:.6f}")
print(f"METRIC suggest_context_completion_latency_p95_ms={suggest_context_completion_p95_ms:.6f}")
print(
    f"METRIC suggest_context_completion_exact="
    f"{suggest_context_completion_exact}/{len(suggest_context_completion_latencies)}"
)

TAB_LATENCY_PREFIX = "expl"
TAB_LATENCY_COMPLETION = "explain"
TAB_LATENCY_SAMPLES = 100


def assert_tab_latency_legacy_outputs():
    corrected, _check_ms = check(TAB_LATENCY_PREFIX)
    if corrected != TAB_LATENCY_PREFIX:
        raise SystemExit(
            f"legacy check changed {TAB_LATENCY_PREFIX!r}: got {corrected!r}"
        )
    completion, _completion_ms = complete(TAB_LATENCY_PREFIX)
    if completion != TAB_LATENCY_COMPLETION:
        raise SystemExit(
            f"legacy completion mismatch for {TAB_LATENCY_PREFIX!r}: "
            f"expected {TAB_LATENCY_COMPLETION!r}, got {completion!r}"
        )


def assert_tab_latency_suggest_output():
    kind, actual, _elapsed_ms = suggest(TAB_LATENCY_PREFIX)
    if kind != "completion" or actual != TAB_LATENCY_COMPLETION:
        raise SystemExit(
            f"unified suggest mismatch for {TAB_LATENCY_PREFIX!r}: "
            f"expected completion {TAB_LATENCY_COMPLETION!r}, got {kind} {actual!r}"
        )


# Warm both lanes once without including startup/warm cache effects in measurements.
assert_tab_latency_legacy_outputs()
assert_tab_latency_suggest_output()
legacy_tab_latencies = []
unified_tab_latencies = []
for _ in range(TAB_LATENCY_SAMPLES):
    started = time.perf_counter_ns()
    assert_tab_latency_legacy_outputs()
    legacy_tab_latencies.append((time.perf_counter_ns() - started) / 1_000_000)

    started = time.perf_counter_ns()
    assert_tab_latency_suggest_output()
    unified_tab_latencies.append((time.perf_counter_ns() - started) / 1_000_000)

legacy_tab_p50_ms = statistics.median(legacy_tab_latencies)
legacy_tab_p95_ms = sorted(legacy_tab_latencies)[math.ceil(0.95 * len(legacy_tab_latencies)) - 1]
unified_tab_p50_ms = statistics.median(unified_tab_latencies)
unified_tab_p95_ms = sorted(unified_tab_latencies)[math.ceil(0.95 * len(unified_tab_latencies)) - 1]
print(f"METRIC tab_legacy_latency_samples={len(legacy_tab_latencies)}")
print(f"METRIC tab_legacy_latency_p50_ms={legacy_tab_p50_ms:.6f}")
print(f"METRIC tab_legacy_latency_p95_ms={legacy_tab_p95_ms:.6f}")
print(f"METRIC tab_unified_latency_samples={len(unified_tab_latencies)}")
print(f"METRIC tab_unified_latency_p50_ms={unified_tab_p50_ms:.6f}")
print(f"METRIC tab_unified_latency_p95_ms={unified_tab_p95_ms:.6f}")


for _ in range(WARMUP_ROUNDS):
    for prefix, _expected, _accepted in COMPLETION_CASES:
        complete(prefix)
    for prefix in COMPLETION_NEGATIVE_PREFIXES:
        complete(prefix)
    for prefix, context, _expected in CONTEXT_COMPLETION_CASES:
        complete(prefix, context)
    for prefix, context in CONTEXT_COMPLETION_NEGATIVE_CASES:
        complete(prefix, context)

completion_latencies = []
completion_exact = 0
completion_accepted_set = 0
completion_positive_total = 0
completion_false_positives = 0
for _ in range(COMPLETION_MEASURED_ROUNDS):
    for prefix, expected, accepted in COMPLETION_CASES:
        actual, elapsed_ms = complete(prefix)
        completion_latencies.append(elapsed_ms)
        completion_positive_total += 1
        completion_exact += actual == expected
        completion_accepted_set += actual in accepted
    for prefix in COMPLETION_NEGATIVE_PREFIXES:
        actual, elapsed_ms = complete(prefix)
        completion_latencies.append(elapsed_ms)
        completion_false_positives += actual is not None

completion_p50_ms = statistics.median(completion_latencies)
completion_p95_ms = sorted(completion_latencies)[math.ceil(0.95 * len(completion_latencies)) - 1]
completion_negative_total = len(COMPLETION_NEGATIVE_PREFIXES) * COMPLETION_MEASURED_ROUNDS
print(f"METRIC completion_latency_samples={len(completion_latencies)}")
print(f"METRIC completion_latency_p50_ms={completion_p50_ms:.6f}")
print(f"METRIC completion_latency_p95_ms={completion_p95_ms:.6f}")
print(f"METRIC completion_top1_accepted={completion_exact}/{completion_positive_total}")
print(f"METRIC completion_top1_accepted_pct={100.0 * completion_exact / completion_positive_total:.6f}")
print(f"METRIC completion_accepted_set={completion_accepted_set}/{completion_positive_total}")
print(f"METRIC completion_accepted_set_pct={100.0 * completion_accepted_set / completion_positive_total:.6f}")
print(f"METRIC completion_false_positives={completion_false_positives}/{completion_negative_total}")
print(f"METRIC completion_false_positive_pct={100.0 * completion_false_positives / completion_negative_total:.6f}")
context_completion_latencies = []
context_completion_positive_latencies = []
context_completion_negative_latencies = []
context_completion_exact = 0
context_completion_false_positives = 0
for _ in range(CONTEXT_COMPLETION_MEASURED_ROUNDS):
    for prefix, context, expected in CONTEXT_COMPLETION_CASES:
        actual, elapsed_ms = complete(prefix, context)
        context_completion_latencies.append(elapsed_ms)
        context_completion_positive_latencies.append(elapsed_ms)
        context_completion_exact += actual == expected
    for prefix, context in CONTEXT_COMPLETION_NEGATIVE_CASES:
        actual, elapsed_ms = complete(prefix, context)
        context_completion_latencies.append(elapsed_ms)
        context_completion_negative_latencies.append(elapsed_ms)
        context_completion_false_positives += actual is not None
context_completion_positive_total = len(context_completion_positive_latencies)
context_completion_negative_total = len(context_completion_negative_latencies)
context_completion_p50_ms = statistics.median(context_completion_latencies)
context_completion_p95_ms = sorted(context_completion_latencies)[
    math.ceil(0.95 * len(context_completion_latencies)) - 1
]
context_completion_positive_p50_ms = statistics.median(context_completion_positive_latencies)
context_completion_positive_p95_ms = sorted(context_completion_positive_latencies)[
    math.ceil(0.95 * len(context_completion_positive_latencies)) - 1
]
context_completion_negative_p50_ms = statistics.median(context_completion_negative_latencies)
context_completion_negative_p95_ms = sorted(context_completion_negative_latencies)[
    math.ceil(0.95 * len(context_completion_negative_latencies)) - 1
]
print(f"METRIC context_completion_latency_samples={len(context_completion_latencies)}")
print(f"METRIC context_completion_latency_p50_ms={context_completion_p50_ms:.6f}")
print(f"METRIC context_completion_latency_p95_ms={context_completion_p95_ms:.6f}")
print(f"METRIC context_completion_positive_cases={len(CONTEXT_COMPLETION_CASES)}")
print(f"METRIC context_completion_positive_samples={context_completion_positive_total}")
print(f"METRIC context_completion_top1_exact={context_completion_exact}/{context_completion_positive_total}")
print(
    f"METRIC context_completion_top1_exact_pct="
    f"{100.0 * context_completion_exact / context_completion_positive_total:.6f}"
)
print(f"METRIC context_completion_positive_latency_samples={len(context_completion_positive_latencies)}")
print(f"METRIC context_completion_positive_latency_p50_ms={context_completion_positive_p50_ms:.6f}")
print(f"METRIC context_completion_positive_latency_p95_ms={context_completion_positive_p95_ms:.6f}")
print(f"METRIC context_completion_negative_cases={len(CONTEXT_COMPLETION_NEGATIVE_CASES)}")
print(f"METRIC context_completion_negative_samples={context_completion_negative_total}")
print(f"METRIC context_completion_false_positives={context_completion_false_positives}/{context_completion_negative_total}")
print(
    f"METRIC context_completion_false_positive_pct="
    f"{100.0 * context_completion_false_positives / context_completion_negative_total:.6f}"
)
print(f"METRIC context_completion_negative_latency_samples={len(context_completion_negative_latencies)}")
print(f"METRIC context_completion_negative_latency_p50_ms={context_completion_negative_p50_ms:.6f}")
print(f"METRIC context_completion_negative_latency_p95_ms={context_completion_negative_p95_ms:.6f}")
technical_completion_latencies = []
technical_completion_exact = 0
for prefix, expected in TECHNICAL_COMPLETION_CASES:
    actual, _elapsed_ms = complete(prefix)
    if actual != expected:
        raise SystemExit(
            f"technical completion warmup mismatch for {prefix!r}: "
            f"expected {expected!r}, got {actual!r}"
        )
for _ in range(TECHNICAL_COMPLETION_MEASURED_ROUNDS):
    for prefix, expected in TECHNICAL_COMPLETION_CASES:
        actual, elapsed_ms = complete(prefix)
        technical_completion_latencies.append(elapsed_ms)
        if actual != expected:
            raise SystemExit(
                f"technical completion mismatch for {prefix!r}: "
                f"expected {expected!r}, got {actual!r}"
            )
        technical_completion_exact += 1
technical_completion_p50_ms = statistics.median(technical_completion_latencies)
technical_completion_p95_ms = sorted(technical_completion_latencies)[
    math.ceil(0.95 * len(technical_completion_latencies)) - 1
]
print(f"METRIC technical_completion_latency_samples={len(technical_completion_latencies)}")
print(f"METRIC technical_completion_latency_p50_ms={technical_completion_p50_ms:.6f}")
print(f"METRIC technical_completion_latency_p95_ms={technical_completion_p95_ms:.6f}")
print(
    f"METRIC technical_completion_exact="
    f"{technical_completion_exact}/{len(technical_completion_latencies)}"
)

LIVE_SESSION_SAMPLES = 100
LIVE_STARTUP_TIMEOUT_SECONDS = 10
LIVE_SAMPLE_TIMEOUT_SECONDS = 5
LIVE_EXIT_TIMEOUT_SECONDS = 5
LIVE_LANE_TIMEOUT_SECONDS = 90


class LivePty:
    READY = b"__GLIDE_BENCH_READY__"
    RESULT_END = b"__GLIDE_BENCH_END__"

    def __init__(self, request_count):
        script = (
            'printf "__GLIDE_BENCH_READY__\\n"; '
            'i=0; while [ "$i" -lt '
            + str(request_count)
            + ' ]; do IFS= read -r line || exit 3; '
            'printf "__GLIDE_BENCH_RESULT_%03d__%s__GLIDE_BENCH_END__\\n" "$i" "$line"; '
            'i=$((i + 1)); done'
        )
        self.pid, self.master_fd = pty.fork()
        if self.pid == 0:
            try:
                os.execv(BIN, [BIN, "exec", "/bin/sh", "-c", script])
            except OSError as error:
                os.write(2, (str(error) + "\n").encode())
                os._exit(127)

        self.reaped = False
        self.output = bytearray()
        try:
            os.set_blocking(self.master_fd, False)
            fcntl.ioctl(
                self.master_fd,
                termios.TIOCSWINSZ,
                struct.pack("HHHH", 24, 80, 0, 0),
            )
        except BaseException:
            self.cleanup()
            raise

    def write(self, data, timeout_seconds):
        deadline = time.monotonic() + timeout_seconds
        offset = 0
        while offset < len(data):
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                raise TimeoutError("timed out writing to live benchmark PTY")
            _readable, writable, _exceptional = select.select([], [self.master_fd], [], remaining)
            if not writable:
                raise TimeoutError("timed out writing to live benchmark PTY")
            try:
                offset += os.write(self.master_fd, data[offset:])
            except BlockingIOError:
                continue

    def read_more(self, deadline):
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            raise TimeoutError("timed out waiting for live benchmark PTY output")
        readable, _writable, _exceptional = select.select([self.master_fd], [], [], remaining)
        if not readable:
            raise TimeoutError("timed out waiting for live benchmark PTY output")
        try:
            chunk = os.read(self.master_fd, 65536)
        except OSError as error:
            if error.errno == errno.EIO:
                raise RuntimeError("live benchmark PTY closed before its result") from error
            raise
        if not chunk:
            raise RuntimeError("live benchmark PTY closed before its result")
        self.output.extend(chunk)

    def wait_for_token(self, token, timeout_seconds):
        deadline = time.monotonic() + timeout_seconds
        while True:
            position = self.output.find(token)
            if position >= 0:
                del self.output[:position + len(token)]
                return
            self.read_more(deadline)

    def read_result(self, sample_index, timeout_seconds):
        marker = f"__GLIDE_BENCH_RESULT_{sample_index:03d}__".encode()
        deadline = time.monotonic() + timeout_seconds
        while True:
            start = self.output.find(marker)
            if start >= 0:
                value_start = start + len(marker)
                end = self.output.find(self.RESULT_END, value_start)
                if end >= 0:
                    result = bytes(self.output[value_start:end])
                    del self.output[:end + len(self.RESULT_END)]
                    return result
            self.read_more(deadline)

    def wait_for_exit(self, timeout_seconds):
        deadline = time.monotonic() + timeout_seconds
        while True:
            pid, status = os.waitpid(self.pid, os.WNOHANG)
            if pid == self.pid:
                self.reaped = True
                return os.waitstatus_to_exitcode(status)
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                raise TimeoutError("timed out waiting for live benchmark glide exec to exit")
            readable, _writable, _exceptional = select.select(
                [self.master_fd], [], [], min(remaining, 0.05)
            )
            if readable:
                try:
                    chunk = os.read(self.master_fd, 65536)
                except OSError as error:
                    if error.errno == errno.EIO:
                        continue
                    raise
                self.output.extend(chunk)

    def cleanup(self):
        try:
            if not self.reaped:
                try:
                    os.killpg(self.pid, signal.SIGTERM)
                except ProcessLookupError:
                    pass
                deadline = time.monotonic() + 1
                while time.monotonic() < deadline:
                    pid, _status = os.waitpid(self.pid, os.WNOHANG)
                    if pid == self.pid:
                        self.reaped = True
                        break
                    time.sleep(0.01)
                if not self.reaped:
                    try:
                        os.killpg(self.pid, signal.SIGKILL)
                    except ProcessLookupError:
                        pass
                    deadline = time.monotonic() + 1
                    while time.monotonic() < deadline:
                        pid, _status = os.waitpid(self.pid, os.WNOHANG)
                        if pid == self.pid:
                            self.reaped = True
                            break
                        time.sleep(0.01)
                    if not self.reaped:
                        raise RuntimeError("failed to reap live benchmark glide exec")
        finally:
            os.close(self.master_fd)


def bounded_live_timeout(deadline, phase_limit):
    remaining = deadline - time.monotonic()
    if remaining <= 0:
        raise TimeoutError("live PTY benchmark exceeded its lane timeout")
    return min(remaining, phase_limit)


def run_live_lane(label, prefix, trigger, expected):
    startup_latencies_ms = []
    first_use_latencies_ms = []
    cached_latencies_ms = []
    verified = 0
    lane_deadline = time.monotonic() + LIVE_LANE_TIMEOUT_SECONDS
    for session_index in range(LIVE_SESSION_SAMPLES):
        startup_started = time.perf_counter_ns()
        session = LivePty(2)
        try:
            session.wait_for_token(
                LivePty.READY,
                bounded_live_timeout(lane_deadline, LIVE_STARTUP_TIMEOUT_SECONDS),
            )
            startup_latencies_ms.append((time.perf_counter_ns() - startup_started) / 1_000_000)
            for event_index in range(2):
                session.write(
                    prefix,
                    bounded_live_timeout(lane_deadline, LIVE_SAMPLE_TIMEOUT_SECONDS),
                )
                started = time.perf_counter_ns()
                session.write(
                    trigger + b"\r",
                    bounded_live_timeout(lane_deadline, LIVE_SAMPLE_TIMEOUT_SECONDS),
                )
                actual = session.read_result(
                    event_index,
                    bounded_live_timeout(lane_deadline, LIVE_SAMPLE_TIMEOUT_SECONDS),
                )
                elapsed_ms = (time.perf_counter_ns() - started) / 1_000_000
                if actual != expected:
                    raise SystemExit(
                        f"live {label} session {session_index} event {event_index} "
                        f"delivered {actual!r}; expected {expected!r}"
                    )
                verified += 1
                if event_index == 0:
                    first_use_latencies_ms.append(elapsed_ms)
                else:
                    cached_latencies_ms.append(elapsed_ms)
            exit_code = session.wait_for_exit(
                bounded_live_timeout(lane_deadline, LIVE_EXIT_TIMEOUT_SECONDS)
            )
            if exit_code != 0:
                raise SystemExit(f"live {label} glide exec exited with status {exit_code}")
        finally:
            session.cleanup()

    startup_p50_ms = statistics.median(startup_latencies_ms)
    startup_p95_ms = sorted(startup_latencies_ms)[math.ceil(0.95 * len(startup_latencies_ms)) - 1]
    first_use_p50_ms = statistics.median(first_use_latencies_ms)
    first_use_p95_ms = sorted(first_use_latencies_ms)[
        math.ceil(0.95 * len(first_use_latencies_ms)) - 1
    ]
    cached_p50_ms = statistics.median(cached_latencies_ms)
    cached_p95_ms = sorted(cached_latencies_ms)[math.ceil(0.95 * len(cached_latencies_ms)) - 1]
    print(f"METRIC live_{label}_sessions={LIVE_SESSION_SAMPLES}")
    print(f"METRIC live_{label}_samples={verified}")
    print(f"METRIC live_{label}_verified={verified}/{2 * LIVE_SESSION_SAMPLES}")
    print(f"METRIC live_{label}_startup_latency_samples={len(startup_latencies_ms)}")
    print(f"METRIC live_{label}_startup_latency_p50_ms={startup_p50_ms:.6f}")
    print(f"METRIC live_{label}_startup_latency_p95_ms={startup_p95_ms:.6f}")
    print(f"METRIC live_{label}_first_use_latency_samples={len(first_use_latencies_ms)}")
    print(f"METRIC live_{label}_first_use_latency_p50_ms={first_use_p50_ms:.6f}")
    print(f"METRIC live_{label}_first_use_latency_p95_ms={first_use_p95_ms:.6f}")
    print(f"METRIC live_{label}_same_session_cached_latency_samples={len(cached_latencies_ms)}")
    print(f"METRIC live_{label}_same_session_cached_latency_p50_ms={cached_p50_ms:.6f}")
    print(f"METRIC live_{label}_same_session_cached_latency_p95_ms={cached_p95_ms:.6f}")


if sys.platform == "darwin":
    run_live_lane("correction", b"mispeling", b" ", b"misspelling ")
    run_live_lane("native_correction", b"occassion", b" ", b"occasion ")
    run_live_lane("completion", b"expl", b"\t", b"explain")
    run_live_lane("context_meltano", b"install melt", b"\t", b"install meltano")
    run_live_lane("context_postgresql", b"query postgr", b"\t", b"query postgresql")
    run_live_lane("context_graphql", b"query the graphq", b"\t", b"query the graphql")
    run_live_lane("context_clickhouse", b"query click", b"\t", b"query clickhouse")
    run_live_lane("context_completion", b"please receiv", b"\t", b"please receive")
else:
    print(f"METRIC live_pty_skipped_platform={sys.platform}")
PY
