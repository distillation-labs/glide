#!/usr/bin/env python3
"""Generate Glide's compact OASST2-derived completion n-gram tables.

Requires PyArrow only when regenerating the checked-in tables. Runtime Glide
uses the generated TSVs and offset indexes directly and never loads the dataset.
"""

from __future__ import annotations

import argparse
from collections import Counter
from pathlib import Path
import re
import struct
import sys

DATASET_REVISION = "179dd21fc55192153d94adb0e0ce8f69e222bf75"
KEYWORD_PATTERN = re.compile(
    r"\b(code|coding|program|function|bug|debug|python|javascript|typescript|rust|shell|command|terminal|api|sql|database|package|install|deploy|docker|react|git|query|server|script|library|framework|compiler|build|test)\b",
    re.IGNORECASE,
)
WORD_PATTERN = re.compile(r"[A-Za-z']+")
ALPHA = 0.5
MIN_NGRAM_COUNT = 5
EXPECTED_DEVELOPER_ROWS = 2_242
EXPECTED_DEVELOPER_TOKENS = 92_116
EXPECTED_DEVELOPER_UNIGRAMS = 9_299
EXPECTED_DEVELOPER_BIGRAMS = 2_177
EXPECTED_DEVELOPER_TRIGRAMS = 807
EXPECTED_GENERAL_ROWS = 22_053
EXPECTED_GENERAL_TOKENS = 508_536
EXPECTED_GENERAL_UNIGRAMS = 25_153
EXPECTED_GENERAL_BIGRAMS = 12_493
EXPECTED_GENERAL_TRIGRAMS = 6_016


def parse_args() -> argparse.Namespace:
    repo_root = Path(__file__).resolve().parents[1]
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--input",
        required=True,
        type=Path,
        help="OASST2 train split Parquet file at the pinned revision",
    )
    parser.add_argument(
        "--output-dir",
        type=Path,
        default=repo_root / "src" / "spell",
        help="directory for the completion n-gram tables and indexes",
    )
    return parser.parse_args()

def write_table(
    output_dir: Path,
    stem: str,
    unigram_counts: Counter[str],
    bigram_counts: Counter[tuple[str, str]],
    trigram_counts: Counter[tuple[str, str, str]],
    token_count: int,
    expected_bigrams: int,
    expected_trigrams: int,
) -> tuple[int, int, int, int, int]:
    retained_bigrams = {
        ngram: count for ngram, count in bigram_counts.items() if count >= MIN_NGRAM_COUNT
    }
    retained_trigrams = {
        ngram: count for ngram, count in trigram_counts.items() if count >= MIN_NGRAM_COUNT
    }
    if len(retained_bigrams) != expected_bigrams or len(retained_trigrams) != expected_trigrams:
        raise ValueError(
            f"{stem} n-gram threshold mismatch: "
            f"bigrams={len(retained_bigrams)}, trigrams={len(retained_trigrams)}"
        )

    bigram_context_totals: Counter[str] = Counter()
    for (first, _), count in retained_bigrams.items():
        bigram_context_totals[first] += count

    trigram_context_totals: Counter[tuple[str, str]] = Counter()
    for (first, second, _), count in retained_trigrams.items():
        trigram_context_totals[(first, second)] += count

    records: list[tuple[str, tuple[str, ...], int]] = []
    records.extend(("U", (word,), count) for word, count in unigram_counts.items())
    records.extend(("BC", (word,), count) for word, count in bigram_context_totals.items())
    records.extend(("B", ngram, count) for ngram, count in retained_bigrams.items())
    records.extend(("TC", ngram, count) for ngram, count in trigram_context_totals.items())
    records.extend(("T", ngram, count) for ngram, count in retained_trigrams.items())
    kind_order = {"U": 0, "BC": 1, "B": 2, "TC": 3, "T": 4}
    records.sort(key=lambda record: (kind_order[record[0]], record[1]))

    output = bytearray(
        f"M\t{token_count}\t{len(unigram_counts)}\t{ALPHA}\t{MIN_NGRAM_COUNT}\n".encode(
            "ascii"
        )
    )
    offsets: list[int] = []
    for kind, key_parts, count in records:
        offsets.append(len(output))
        output.extend("\t".join((kind, *key_parts, str(count))).encode("ascii"))
        output.extend(b"\n")

    if len(offsets) >= 1 << 32:
        raise ValueError("completion table offset index exceeds its 32-bit format")

    output_dir.mkdir(parents=True, exist_ok=True)
    table_path = output_dir / f"{stem}.tsv"
    index_path = output_dir / f"{stem}.idx"
    table_path.write_bytes(output)
    index_path.write_bytes(b"".join(struct.pack("<I", offset) for offset in offsets))
    return (
        len(retained_bigrams),
        len(retained_trigrams),
        len(records),
        table_path.stat().st_size,
        index_path.stat().st_size,
    )



def main() -> int:
    args = parse_args()
    try:
        import pyarrow.parquet as parquet
    except ImportError:
        print("Install PyArrow to generate the model: python3 -m pip install pyarrow", file=sys.stderr)
        return 2

    unigram_counts: Counter[str] = Counter()
    bigram_counts: Counter[tuple[str, str]] = Counter()
    trigram_counts: Counter[tuple[str, str, str]] = Counter()
    general_unigram_counts: Counter[str] = Counter()
    general_bigram_counts: Counter[tuple[str, str]] = Counter()
    general_trigram_counts: Counter[tuple[str, str, str]] = Counter()
    selected_rows = 0
    token_count = 0
    general_rows = 0
    general_token_count = 0

    parquet_file = parquet.ParquetFile(args.input)
    for batch in parquet_file.iter_batches(
        columns=["text", "role", "lang", "deleted"], batch_size=4_096
    ):
        for row in batch.to_pylist():
            text = row["text"] or ""
            if row["lang"] != "en" or row["role"] != "prompter" or row["deleted"]:
                continue

            words = [match.casefold() for match in WORD_PATTERN.findall(text)]
            general_rows += 1
            general_token_count += len(words)
            general_unigram_counts.update(words)
            general_bigram_counts.update(zip(words, words[1:]))
            general_trigram_counts.update(zip(words, words[1:], words[2:]))

            if not KEYWORD_PATTERN.search(text):
                continue

            selected_rows += 1
            token_count += len(words)
            unigram_counts.update(words)
            bigram_counts.update(zip(words, words[1:]))
            trigram_counts.update(zip(words, words[1:], words[2:]))

    if (
        general_rows != EXPECTED_GENERAL_ROWS
        or general_token_count != EXPECTED_GENERAL_TOKENS
        or len(general_unigram_counts) != EXPECTED_GENERAL_UNIGRAMS
    ):
        raise ValueError(
            "general training input mismatch: "
            f"selected={general_rows}, tokens={general_token_count}, "
            f"unigrams={len(general_unigram_counts)}"
        )

    if (
        selected_rows != EXPECTED_DEVELOPER_ROWS
        or token_count != EXPECTED_DEVELOPER_TOKENS
        or len(unigram_counts) != EXPECTED_DEVELOPER_UNIGRAMS
    ):
        raise ValueError(
            "developer training input mismatch: "
            f"selected={selected_rows}, tokens={token_count}, "
            f"unigrams={len(unigram_counts)}"
        )

    developer_stats = write_table(
        args.output_dir,
        "completion_ranker",
        unigram_counts,
        bigram_counts,
        trigram_counts,
        token_count,
        EXPECTED_DEVELOPER_BIGRAMS,
        EXPECTED_DEVELOPER_TRIGRAMS,
    )
    general_stats = write_table(
        args.output_dir,
        "completion_ranker_general",
        general_unigram_counts,
        general_bigram_counts,
        general_trigram_counts,
        general_token_count,
        EXPECTED_GENERAL_BIGRAMS,
        EXPECTED_GENERAL_TRIGRAMS,
    )

    print(
        f"source=OpenAssistant/oasst2@{DATASET_REVISION} model=developer "
        f"rows={selected_rows} tokens={token_count} unigrams={len(unigram_counts)} "
        f"bigrams={developer_stats[0]} trigrams={developer_stats[1]} "
        f"records={developer_stats[2]} table_bytes={developer_stats[3]} "
        f"index_bytes={developer_stats[4]}"
    )
    print(
        f"source=OpenAssistant/oasst2@{DATASET_REVISION} model=general "
        f"rows={general_rows} tokens={general_token_count} "
        f"unigrams={len(general_unigram_counts)} "
        f"bigrams={general_stats[0]} trigrams={general_stats[1]} "
        f"records={general_stats[2]} table_bytes={general_stats[3]} "
        f"index_bytes={general_stats[4]}"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
