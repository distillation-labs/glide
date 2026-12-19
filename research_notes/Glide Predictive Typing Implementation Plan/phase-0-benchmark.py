#!/usr/bin/env python3
"""Reproducible direct-binary Phase 0 latency baseline for synthetic inputs."""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import platform
import statistics
import subprocess
import sys
import time
from datetime import datetime, timezone
from pathlib import Path


CASES = {
    "process_startup": {
        "argv": ["help"],
        "fixture_id": "phase0-cli-help",
    },
    "correction_check": {
        "argv": ["check", "--text", "teh quick brown fox"],
        "fixture_id": "phase0-correction-teh",
    },
    "native_correction_check": {
        "argv": ["check", "--text", "mispelled"],
        "fixture_id": "phase0-native-correction-mispelled",
    },
    "clean_check": {
        "argv": ["check", "--text", "The quick brown fox jumps over the lazy dog"],
        "fixture_id": "phase0-clean-sentence",
    },
    "prefix_complete": {
        "argv": ["complete", "--prefix", "pro", "--context", "install the "],
        "fixture_id": "phase0-prefix-pro",
    },
    "unified_suggest": {
        "argv": ["suggest", "--text", "teh quick brown fox"],
        "fixture_id": "phase0-suggest-teh",
    },
    "predict_jsonl": {
        "argv": ["predict", "--jsonl-v1"],
        "fixture_id": "phase2-predict-gated-nextword",
        "stdin": (
            b'{"protocol":"glide.suggestions","version":1,'
            b'"request_id":"phase2-benchmark-next-word","generation":1,'
            b'"kind":"next_word","snapshot":"hello ","cursor_byte":6,'
            b'"anchor_bytes":[6,6],"expected":"","context":"hello ",'
            b'"configuration_revision":"phase2-benchmark-v1"}\n'
        ),
    },
}


def validate_output(case: str, returncode: int, stdout: bytes) -> None:
    if returncode != 0:
        raise RuntimeError(f"{case}: Glide exited {returncode}")
    if case == "process_startup" and b"USAGE:" not in stdout:
        raise RuntimeError("process_startup: help output did not contain USAGE:")
    if case == "correction_check" and stdout != (
        b"MESSAGE teh the 0 3\n"
        b"APPLY the quick brown fox\n"
        b"APPLY64 dGhlIHF1aWNrIGJyb3duIGZveA==\n"
    ):
        raise RuntimeError("correction_check: output differed from the exact expected protocol")
    if case == "native_correction_check" and stdout != (
        b"MESSAGE mispelled misspelled 0 9\n"
        b"APPLY misspelled\n"
        b"APPLY64 bWlzc3BlbGxlZA==\n"
    ):
        raise RuntimeError("native_correction_check: output differed from the exact expected protocol")
    if case == "clean_check" and stdout:
        raise RuntimeError("clean_check: expected empty no-correction output")
    if case == "prefix_complete" and stdout != b"COMPLETION production\n":
        raise RuntimeError("prefix_complete: output differed from the exact expected response")
    if case == "unified_suggest" and stdout != (
        b"MESSAGE teh the 0 3\n"
        b"APPLY the quick brown fox\n"
        b"APPLY64 dGhlIHF1aWNrIGJyb3duIGZveA==\n"
    ):
        raise RuntimeError("unified_suggest: output differed from the exact expected protocol")
    if case == "predict_jsonl":
        if not stdout.endswith(b"\n") or stdout.count(b"\n") != 1:
            raise RuntimeError("predict_jsonl: expected exactly one LF-terminated JSON response")
        try:
            response = json.loads(stdout)
        except (UnicodeDecodeError, json.JSONDecodeError) as error:
            raise RuntimeError("predict_jsonl: response was not valid JSON") from error
        expected_echo = {
            "protocol": "glide.suggestions",
            "version": 1,
            "request_id": "phase2-benchmark-next-word",
            "generation": 1,
            "kind": "next_word",
            "cursor_byte": 6,
            "anchor_bytes": [6, 6],
            "configuration_revision": "phase2-benchmark-v1",
        }
        if not isinstance(response, dict) or any(
            response.get(key) != value for key, value in expected_echo.items()
        ):
            raise RuntimeError("predict_jsonl: response correlation fields differed")
        if response.get("candidates") != [] or response.get("abstain_reason") != "feature_not_enabled":
            raise RuntimeError("predict_jsonl: expected a gated empty response")


def percentile(sorted_samples: list[float], value: float) -> float:
    """Return nearest-rank percentile in milliseconds."""
    index = max(0, math.ceil(value * len(sorted_samples)) - 1)
    return sorted_samples[index]


def run_case(binary: Path, case: str, warmups: int, samples: int) -> dict[str, object]:
    argv = [str(binary), *CASES[case]["argv"]]
    input_bytes = CASES[case].get("stdin")
    timings_ms: list[float] = []
    output_hashes: set[str] = set()

    for sample_index in range(warmups + samples):
        started = time.perf_counter_ns()
        if input_bytes is None:
            result = subprocess.run(
                argv,
                stdin=subprocess.DEVNULL,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                check=False,
                timeout=10,
            )
        else:
            result = subprocess.run(
                argv,
                input=input_bytes,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                check=False,
                timeout=10,
            )
        elapsed_ms = (time.perf_counter_ns() - started) / 1_000_000
        validate_output(case, result.returncode, result.stdout)
        if result.stderr:
            raise RuntimeError(f"{case}: unexpected stderr: {result.stderr!r}")
        output_hashes.add(hashlib.sha256(result.stdout).hexdigest())
        if sample_index >= warmups:
            timings_ms.append(elapsed_ms)

    ordered = sorted(timings_ms)
    result_data: dict[str, object] = {
        "fixture_id": CASES[case]["fixture_id"],
        "measured_samples": samples,
        "discarded_warmups": warmups,
        "provider_cache": "process-local; each invocation starts a fresh process",
        "os_cache_note": "warmups do not flush OS filesystem or framework caches",
        "elapsed_ms": {
            "min": round(ordered[0], 4),
            "p50_nearest_rank": round(percentile(ordered, 0.50), 4),
            "p95_nearest_rank": round(percentile(ordered, 0.95), 4),
            "p99_nearest_rank": round(percentile(ordered, 0.99), 4),
            "max": round(ordered[-1], 4),
            "mean": round(statistics.fmean(ordered), 4),
        },
        "stdout_sha256_variants": sorted(output_hashes),
        "measured_elapsed_ms": [round(sample, 6) for sample in timings_ms],
        "timing_scope": "subprocess spawn through process exit and stdout/stderr capture; excludes Glide-runner post-validation and UI render",
    }
    if input_bytes is not None:
        result_data["stdin_sha256"] = hashlib.sha256(input_bytes).hexdigest()
    return result_data


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=Path("target/release/glide"))
    parser.add_argument("--warmups", type=int, default=100)
    parser.add_argument("--samples", type=int, default=1000)
    parser.add_argument(
        "--output",
        type=Path,
        default=Path("research_notes/Glide Predictive Typing Implementation Plan/phase-0-benchmark.json"),
    )
    parser.add_argument(
        "--case",
        action="append",
        choices=tuple(CASES),
        help="benchmark only the selected case; may be repeated",
    )
    args = parser.parse_args()
    if args.warmups < 0 or args.samples < 1:
        parser.error("--warmups must be non-negative and --samples must be positive")

    binary = args.binary.resolve(strict=True)
    if not binary.is_file():
        parser.error(f"not a regular binary: {binary}")

    selected_cases = args.case if args.case is not None else list(CASES)
    if len(set(selected_cases)) != len(selected_cases):
        parser.error("--case values must be unique")

    cases = {
        name: run_case(binary, name, args.warmups, args.samples)
        for name in selected_cases
    }
    limitations = [
        "No Claude Code/Mods host was installed; this is not a Mod-to-Glide or TUI measurement.",
        "No direct no-predictor text-entry path exists in the current CLI; process_startup is only a same-binary dispatch reference and clean_check still invokes spelling.",
        "Each invocation is a fresh process; OS and AppKit framework caches are not flushed and are warmed by discarded samples.",
        "All prompts are synthetic fixtures; results are not a population precision claim.",
        "native_correction_check exercises a non-map typo through the macOS spell-check path; it still includes process startup and has no separate provider-only timing.",
    ]
    if "predict_jsonl" in selected_cases:
        limitations.append(
            "predict_jsonl measures fresh-process spawn, JSONL protocol handling and the disabled feature gate only; it does not measure active candidate generation, UI rendering, Claude/Mods latency or prediction quality."
        )
    report = {
        "generated_at_utc": datetime.now(timezone.utc).isoformat(),
        "binary": str(binary),
        "binary_sha256": hashlib.sha256(binary.read_bytes()).hexdigest(),
        "python": sys.version.split()[0],
        "platform": platform.platform(),
        "warmups_per_condition": args.warmups,
        "measured_samples_per_condition": args.samples,
        "percentile_method": "nearest rank: sorted[ceil(p*n)-1]",
        "selected_cases": selected_cases,
        "conditions": cases,
        "limitations": limitations,
    }
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
