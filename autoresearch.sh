#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")"

cargo build --release --locked --quiet

python3 - <<'PY'
import base64
import statistics
import subprocess
import time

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
]
WARMUP_ROUNDS = 1
MEASURED_ROUNDS = 7


def check(source):
    completed = subprocess.run(
        [BIN, "check", "--text", source],
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        check=False,
    )
    if completed.returncode != 0:
        raise SystemExit(
            f"benchmark check failed for {source!r}: exit {completed.returncode}: "
            f"{completed.stderr.decode('utf-8', 'replace')}"
        )
    if completed.stderr:
        raise SystemExit(f"benchmark emitted stderr for {source!r}: {completed.stderr!r}")

    lines = completed.stdout.decode("utf-8", "strict").splitlines()
    if not lines:
        return source

    apply64 = [line[8:] for line in lines if line.startswith("APPLY64 ")]
    if len(apply64) != 1 or not lines[-1].startswith("APPLY64 "):
        raise SystemExit(f"malformed correction protocol for {source!r}: {lines!r}")
    try:
        return base64.b64decode(apply64[0], validate=True).decode("utf-8", "strict")
    except Exception as error:
        raise SystemExit(f"invalid APPLY64 for {source!r}: {error}") from error


def run_round(measure):
    started = time.perf_counter_ns()
    results = [check(source) for source, _expected, _has_typos in CASES]
    elapsed_ms = (time.perf_counter_ns() - started) / 1_000_000
    if not measure:
        return elapsed_ms, results
    return elapsed_ms / len(CASES), results


run_round(False)
latencies = []
results = None
for _ in range(MEASURED_ROUNDS):
    latency, results = run_round(True)
    latencies.append(latency)

if results is None:
    raise SystemExit("benchmark produced no results")

exact_typos = 0
total_typos = 0
exact_clean = 0
total_clean = 0
harmful_clean = 0
for (_source, expected, has_typos), actual in zip(CASES, results):
    exact = actual == expected
    if has_typos:
        total_typos += 1
        exact_typos += exact
    else:
        total_clean += 1
        exact_clean += exact
        harmful_clean += not exact

missed_typo_prompts = total_typos - exact_typos
p50_ms = statistics.median(latencies)
p95_ms = sorted(latencies)[-2]
objective_ms = p50_ms + 12.0 * missed_typo_prompts + 40.0 * harmful_clean

print(f"METRIC prompt_objective_ms={objective_ms:.6f}")
print(f"METRIC prompt_latency_p50_ms={p50_ms:.6f}")
print(f"METRIC prompt_latency_p95_ms={p95_ms:.6f}")
print(f"METRIC typo_exact_pct={100.0 * exact_typos / total_typos:.6f}")
print(f"METRIC clean_exact_pct={100.0 * exact_clean / total_clean:.6f}")
print(f"METRIC prompt_exact_pct={100.0 * (exact_typos + exact_clean) / len(CASES):.6f}")
print(f"METRIC missed_typo_prompts={missed_typo_prompts}")
print(f"METRIC harmful_clean_prompts={harmful_clean}")
PY
