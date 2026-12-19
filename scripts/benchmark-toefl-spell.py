#!/usr/bin/env python3
"""Evaluate Glide on the token-only Type M subset of TOEFL-Spell.

Dataset: EducationalTestingService/TOEFL-Spell, pinned to commit
252ee893b75dbf6186facf9ffda5fc4bc5dc9eca. The annotations are CC BY-SA 4.0.
The benchmark does not bundle or emit the data. Type M contains single-token
nonword errors; this score is not a contextual or terminal-prompt leaderboard.
"""

from __future__ import annotations

import argparse
import base64
import csv
import hashlib
import io
import json
from pathlib import Path
import re
import subprocess
import sys

DATASET_REVISION = "252ee893b75dbf6186facf9ffda5fc4bc5dc9eca"
DATASET_SHA256 = "5c10e36886fdba25e4c78ace49c0ade6a97fe87ac1f1d9f7d50efac784eccb05"
WORD_PATTERN = re.compile(r"[A-Za-z']+\Z")
MAX_WORDS_PER_CHECK = 1
INVALID_SUGGESTION_MARKER = b"spellchecker returned an invalid suggestion"

NATIVE_BASELINE_SWIFT = r'''import AppKit
import Foundation
let checker = NSSpellChecker.shared
while let word = readLine() {
    let tag = NSSpellChecker.uniqueSpellDocumentTag()
    let range = checker.checkSpelling(of: word, startingAt: 0)
    let suggestion = range.location == NSNotFound
        ? nil
        : checker.correction(forWordRange: range, in: word, language: "", inSpellDocumentWithTag: tag)
    print(suggestion ?? "")
    checker.closeSpellDocument(withTag: tag)
}'''


def parse_args() -> argparse.Namespace:
    repo_root = Path(__file__).resolve().parents[1]
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--annotations", type=Path, required=True, help="TOEFL-Spell Annotations.tsv")
    parser.add_argument(
        "--glide",
        type=Path,
        default=repo_root / "target" / "release" / "glide",
        help="Glide executable (default: target/release/glide)",
    )
    parser.add_argument(
        "--native-baseline",
        action="store_true",
        help="also compare to raw NSSpellChecker with a fresh document tag per token (requires swift)",
    )
    return parser.parse_args()


def load_examples(path: Path) -> tuple[list[tuple[str, str]], list[str], int, int]:
    pairs: dict[str, set[str]] = {}
    annotation_rows = 0
    with path.open(encoding="utf-8-sig", newline="") as source:
        for row in csv.DictReader(source, delimiter="\t"):
            annotation_rows += 1
            if row.get("Type") != "M":
                continue
            misspelling = (row.get("Misspelling") or "").strip().casefold()
            correction = (row.get("Correction") or "").strip().casefold()
            if WORD_PATTERN.fullmatch(misspelling) and WORD_PATTERN.fullmatch(correction):
                pairs.setdefault(misspelling, set()).add(correction)

    ambiguous = sum(len(targets) > 1 for targets in pairs.values())
    examples = [
        (misspelling, next(iter(targets)))
        for misspelling, targets in sorted(pairs.items())
        if len(targets) == 1
    ]
    clean_targets = sorted({target for targets in pairs.values() for target in targets})
    return examples, clean_targets, ambiguous, annotation_rows


def check_batch(binary: Path, words: list[str]) -> tuple[list[str], int]:
    """Correct a batch, isolating malformed native outputs without losing peers."""
    original_text = " ".join(words)
    completed = subprocess.run(
        [str(binary), "check", "--text", original_text],
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        check=False,
        timeout=10,
    )
    if completed.returncode != 0:
        if INVALID_SUGGESTION_MARKER not in completed.stderr:
            diagnostic = completed.stderr.decode("utf-8", "replace").strip()
            raise RuntimeError(f"glide check failed: {diagnostic}")
        if len(words) == 1:
            return words, 1
        midpoint = len(words) // 2
        left, left_errors = check_batch(binary, words[:midpoint])
        right, right_errors = check_batch(binary, words[midpoint:])
        return left + right, left_errors + right_errors

    if not completed.stdout:
        return words, 0

    lines = completed.stdout.decode("utf-8", "strict").splitlines()
    if len(lines) < 3 or not lines[-2].startswith("APPLY ") or not lines[-1].startswith("APPLY64 "):
        raise RuntimeError(f"malformed correction protocol: {lines!r}")
    try:
        decoded = base64.b64decode(lines[-1][8:], validate=True).decode("utf-8", "strict")
    except (ValueError, UnicodeDecodeError) as error:
        raise RuntimeError(f"invalid APPLY64 correction payload: {error}") from error
    if lines[-2][6:] != decoded:
        raise RuntimeError("APPLY and APPLY64 correction payloads disagree")
    predictions = decoded.split(" ")
    if len(predictions) != len(words):
        raise RuntimeError("correction changed the number of whitespace-separated words")
    return predictions, 0


def check_words(binary: Path, words: list[str]) -> tuple[list[str], int]:
    predictions: list[str] = []
    errors = 0
    for start in range(0, len(words), MAX_WORDS_PER_CHECK):
        batch, batch_errors = check_batch(binary, words[start : start + MAX_WORDS_PER_CHECK])
        predictions.extend(batch)
        errors += batch_errors
    return predictions, errors



def native_suggestions(words: list[str]) -> list[str]:
    completed = subprocess.run(
        ["swift", "-e", NATIVE_BASELINE_SWIFT],
        input="\n".join(words) + "\n",
        text=True,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        check=False,
        timeout=120,
    )
    if completed.returncode != 0:
        diagnostic = completed.stderr.strip()
        raise RuntimeError(f"NSSpellChecker baseline failed: {diagnostic}")
    suggestions = completed.stdout.splitlines()
    if len(suggestions) != len(words):
        raise RuntimeError("NSSpellChecker returned the wrong number of baseline results")
    return [suggestion or word for word, suggestion in zip(words, suggestions)]


def percentage(numerator: int, denominator: int) -> float | None:
    return round(100.0 * numerator / denominator, 3) if denominator else None


def main() -> int:
    args = parse_args()
    if not args.annotations.is_file():
        raise SystemExit(f"annotations file not found: {args.annotations}")
    if not args.glide.is_file():
        raise SystemExit(f"Glide executable not found: {args.glide}")

    data_sha256 = hashlib.sha256(args.annotations.read_bytes()).hexdigest()
    if data_sha256 != DATASET_SHA256:
        raise SystemExit(f"unexpected annotation checksum: {data_sha256}")
    examples, clean_targets, ambiguous, annotation_rows = load_examples(args.annotations)
    predictions, correction_errors = check_words(args.glide, [source for source, _ in examples])
    exact = sum(prediction.casefold() == target for prediction, (_source, target) in zip(predictions, examples))
    changed = sum(prediction.casefold() != source for prediction, (source, _target) in zip(predictions, examples))
    wrong_changes = changed - exact

    clean_predictions, clean_errors = check_words(args.glide, clean_targets)
    clean_changes = sum(
        prediction.casefold() != word.casefold()
        for prediction, word in zip(clean_predictions, clean_targets)
    )

    native_metrics = None
    if args.native_baseline:
        all_words = [source for source, _target in examples] + clean_targets
        native_predictions = native_suggestions(all_words)
        native_errors = native_predictions[: len(examples)]
        native_clean = native_predictions[len(examples) :]
        native_exact = sum(
            prediction.casefold() == target
            for prediction, (_source, target) in zip(native_errors, examples)
        )
        native_changed = sum(
            prediction.casefold() != source
            for prediction, (source, _target) in zip(native_errors, examples)
        )
        native_wrong = native_changed - native_exact
        native_clean_changes = sum(
            prediction.casefold() != word.casefold()
            for prediction, word in zip(native_clean, clean_targets)
        )
        native_metrics = {
            "exact_corrections": native_exact,
            "exact_recall_pct": percentage(native_exact, len(examples)),
            "changed_errors": native_changed,
            "wrong_changes": native_wrong,
            "precision_when_changed_pct": percentage(native_exact, native_changed),
            "f0_5_pct": percentage(5 * native_exact, len(examples) + 4 * native_changed),
            "clean_targets_changed": native_clean_changes,
            "clean_target_change_pct": percentage(native_clean_changes, len(clean_targets)),
            "different_from_glide": sum(
                native_prediction.casefold() != glide_prediction.casefold()
                for native_prediction, glide_prediction in zip(
                    native_predictions,
                    predictions + clean_predictions,
                )
            ),
        }

    print(
        json.dumps(
            {
                "dataset": "TOEFL-Spell",
                "revision": DATASET_REVISION,
                "data_sha256": data_sha256,
                "license": "CC BY-SA 4.0 (annotations only; not bundled)",
                "scope": "Type M single-token ASCII errors; essay context unavailable",
                "annotation_rows": annotation_rows,
                "ambiguous_misspellings_excluded": ambiguous,
                "unique_unambiguous_errors": len(examples),
                "exact_corrections": exact,
                "exact_recall_pct": percentage(exact, len(examples)),
                "changed_errors": changed,
                "wrong_changes": wrong_changes,
                "precision_when_changed_pct": percentage(exact, changed),
                "f0_5_pct": percentage(5 * exact, len(examples) + 4 * changed),
                "wrong_change_rate_pct": percentage(wrong_changes, changed),
                "invalid_suggestion_errors": correction_errors,
                "unique_clean_targets": len(clean_targets),
                "clean_targets_changed": clean_changes,
                "clean_target_change_pct": percentage(clean_changes, len(clean_targets)),
                "clean_target_cli_errors": clean_errors,
                "native_baseline": native_metrics,
            },
            sort_keys=True,
        )
    )
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except (OSError, subprocess.TimeoutExpired, RuntimeError) as error:
        print(f"benchmark-toefl-spell: {error}", file=sys.stderr)
        raise SystemExit(1) from error
