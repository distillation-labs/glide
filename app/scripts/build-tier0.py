#!/usr/bin/env python3
"""Build Glide's tier-0 completion table from the OASST2-derived general TSV.

Reads the checked-in `src/spell/completion_ranker_general.tsv` and writes the
Swift package resource `app/Sources/GlideCore/Resources/tier0.json`. Output is
deterministic: keys are sorted and the JSON is compact with a trailing newline.
Only unigrams and bigrams whose count is at least MIN_COUNT are kept.
"""

from __future__ import annotations

import argparse
import json
from pathlib import Path
import re
import sys

MIN_COUNT = 5
MAX_BYTES = 5 * 1024 * 1024
TOKEN_PATTERN = re.compile(r"^[a-z']+$")
SOURCE_NAME = "completion_ranker_general.tsv"


def parse_args() -> argparse.Namespace:
    app_root = Path(__file__).resolve().parents[1]
    repo_root = app_root.parent
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--input",
        type=Path,
        default=repo_root / "src" / "spell" / SOURCE_NAME,
        help="general OASST2-derived TSV (U, B, and M records)",
    )
    parser.add_argument(
        "--output",
        type=Path,
        default=app_root / "Sources" / "GlideCore" / "Resources" / "tier0.json",
        help="JSON resource to write",
    )
    return parser.parse_args()


def is_word(token: str) -> bool:
    return bool(TOKEN_PATTERN.match(token)) and any(c.isalpha() for c in token)


def build(input_path: Path) -> dict:
    unigrams: dict[str, int] = {}
    bigrams: dict[str, dict[str, int]] = {}
    with input_path.open("r", encoding="ascii") as handle:
        for line in handle:
            fields = line.rstrip("\n").split("\t")
            kind = fields[0]
            if kind == "U" and len(fields) == 3:
                word, count = fields[1], int(fields[2])
                if count >= MIN_COUNT and is_word(word):
                    unigrams[word] = count
            elif kind == "B" and len(fields) == 4:
                first, second, count = fields[1], fields[2], int(fields[3])
                if count >= MIN_COUNT and is_word(first) and is_word(second):
                    bigrams.setdefault(first, {})[second] = count
    return {
        "version": 1,
        "source": "OpenAssistant/oasst2 (Apache-2.0); see THIRD_PARTY.md",
        "minCount": MIN_COUNT,
        "unigrams": dict(sorted(unigrams.items())),
        "bigrams": {
            first: dict(sorted(followers.items()))
            for first, followers in sorted(bigrams.items())
        },
    }


def main() -> int:
    args = parse_args()
    table = build(args.input)
    payload = json.dumps(table, sort_keys=True, separators=(",", ":"), ensure_ascii=True) + "\n"
    encoded = payload.encode("ascii")
    if len(encoded) > MAX_BYTES:
        print(f"tier0 resource is {len(encoded)} bytes; limit is {MAX_BYTES}", file=sys.stderr)
        return 1
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_bytes(encoded)
    print(
        f"wrote {args.output} unigrams={len(table['unigrams'])} "
        f"bigram_contexts={len(table['bigrams'])} bytes={len(encoded)}"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
