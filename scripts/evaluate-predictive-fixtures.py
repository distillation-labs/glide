#!/usr/bin/env python3
"""Validate and score Glide's synthetic predictive-typing fixtures offline."""

import argparse
import json
import math
import re
import sys
from pathlib import Path


KINDS = ("correction", "prefix", "next_word", "phrase")
KIND_ALIASES = {
    "correction": "correction",
    "prefix": "prefix",
    "prefix_completion": "prefix",
    "next_word": "next_word",
    "phrase": "phrase",
    "phrase_completion": "phrase",
}
REVIEW_STATUSES = {"agent-reviewed", "authoring_not_adjudicated"}
EXPECTED_THRESHOLDS = {
    # Phase 0 requires 100 positive and 100 negative/protected fixtures per kind.
    # Correction coverage had no predeclared floor; 0.0 means report, but do not gate it.
    "correction": {
        "metric": "exact_replacement_precision",
        "min_precision": 0.995,
        "min_coverage": 0.0,
        "min_denominator": 200,
    },
    "prefix": {
        "metric": "acceptable_top1_acceptance",
        "min_precision": 0.90,
        "min_coverage": 0.80,
        "min_denominator": 200,
        "recall_k": 16,
        "min_recall": 0.95,
        "min_recall_denominator": 100,
    },
    "next_word": {
        "metric": "acceptable_continuation_precision_at_1",
        "min_precision": 0.85,
        "min_coverage": 0.50,
        "min_denominator": 200,
        "recall_k": 3,
        "min_recall": 0.90,
        "min_recall_denominator": 100,
    },
    "phrase": {
        "metric": "acceptable_continuation_precision_at_1",
        "min_precision": 0.85,
        "min_coverage": 0.25,
        "min_denominator": 200,
        "recall_k": 3,
        "min_recall": 0.90,
        "min_recall_denominator": 100,
    },
}
FIXTURE_REQUIRED_FIELDS = {
    "id",
    "kind",
    "request",
    "acceptable_replacements",
    "must_abstain",
    "protected_spans",
    "review_status",
}
FIXTURE_OPTIONAL_FIELDS = {
    "source",
    "provenance",
    "protected_span_notes",
    "review_status_description",
    "abstain_reason",
    "gated_example_only",
}
REQUEST_REQUIRED_FIELDS = {"snapshot", "cursor_byte", "anchor_bytes", "expected", "context"}
REQUEST_OPTIONAL_FIELDS = {
    "protocol",
    "version",
    "request_id",
    "generation",
    "kind",
    "configuration_revision",
}


class EvaluationError(Exception):
    """An invalid manifest or prediction file with a source location."""


def fail(path, line, where, message):
    raise EvaluationError("{}:{}: {}: {}".format(path, line, where, message))


def reject_duplicate_keys(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError("duplicate JSON object key {!r}".format(key))
        result[key] = value
    return result


def load_json(text, path, line_offset=0):
    try:
        return json.loads(text, object_pairs_hook=reject_duplicate_keys)
    except json.JSONDecodeError as error:
        raise EvaluationError(
            "{}:{}:{}: invalid JSON: {}".format(
                path, error.lineno + line_offset, error.colno, error.msg
            )
        ) from error
    except ValueError as error:
        key_match = re.search(r"duplicate JSON object key ['\"](.+?)['\"]", str(error))
        key = key_match.group(1) if key_match else ""
        source_lines = text.splitlines()
        line = next(
            (
                index + 1 + line_offset
                for index, source_line in enumerate(source_lines)
                if key and re.search(r'"{}"\s*:'.format(re.escape(key)), source_line)
            ),
            1 + line_offset,
        )
        raise EvaluationError("{}:{}: {}".format(path, line, error)) from error


def member_line(text, key, fallback=1):
    pattern = re.compile(r'"{}"\s*:'.format(re.escape(key)))
    for number, line in enumerate(text.splitlines(), 1):
        if pattern.search(line):
            return number
    return fallback


def fixture_line(text, fixture_id, fallback=1):
    encoded_values = {
        json.dumps(fixture_id, ensure_ascii=False),
        json.dumps(fixture_id, ensure_ascii=True),
    }
    for number, line in enumerate(text.splitlines(), 1):
        if any(
            re.search(r'"id"\s*:\s*{}'.format(re.escape(encoded)), line)
            for encoded in encoded_values
        ):
            return number
    return member_line(text, "fixtures", fallback)


def check_keys(value, expected, path, line, where):
    if not isinstance(value, dict):
        fail(path, line, where, "must be a JSON object")
    actual = set(value)
    missing = sorted(expected - actual)
    extra = sorted(actual - expected)
    if missing:
        fail(path, line, where, "missing field(s): {}".format(", ".join(missing)))
    if extra:
        fail(path, line, where, "unknown field(s): {}".format(", ".join(extra)))


def check_fields(value, required, optional, path, line, where):
    if not isinstance(value, dict):
        fail(path, line, where, "must be a JSON object")
    missing = sorted(required - set(value))
    extra = sorted(set(value) - required - optional)
    if missing:
        fail(path, line, where, "missing field(s): {}".format(", ".join(missing)))
    if extra:
        fail(path, line, where, "unknown field(s): {}".format(", ".join(extra)))


def canonical_kind(value):
    return KIND_ALIASES.get(value) if isinstance(value, str) else None


def is_integer(value):
    return isinstance(value, int) and not isinstance(value, bool)


def valid_unicode(value):
    try:
        value.encode("utf-8")
    except UnicodeEncodeError:
        return False
    return True


def byte_range(value, path, line, where, allow_empty):
    if isinstance(value, list) and len(value) == 2:
        start, end = value
    elif isinstance(value, dict) and set(value) == {"start", "end"}:
        start, end = value["start"], value["end"]
    else:
        fail(path, line, where, "must be [start, end] or {\"start\": ..., \"end\": ...}")
    if not is_integer(start) or not is_integer(end):
        fail(path, line, where, "range offsets must be integers")
    if start < 0 or end < start or (not allow_empty and end == start):
        fail(path, line, where, "range bounds are invalid")
    return start, end


def utf8_boundary(data, offset):
    return offset == len(data) or data[offset] & 0xC0 != 0x80


def metric_key(value):
    return re.sub(r"[^a-z0-9]", "", value.casefold())


def expected_metric(kind):
    if kind == "correction":
        return {"exactreplacementprecision"}
    if kind == "prefix":
        return {
            "acceptabletop1",
            "acceptabletop1acceptance",
            "acceptabletop1precision",
            "reviewedtop1acceptance",
        }
    return {"acceptablecontinuationprecisionat1", "acceptabletop1", "top1acceptance"}


def provenance_strings(value):
    if isinstance(value, str):
        return [value]
    if isinstance(value, dict):
        return [part for key, item in value.items() for part in (key, *provenance_strings(item))]
    if isinstance(value, list):
        return [part for item in value for part in provenance_strings(item)]
    return []


def validate_provenance(value, path, line):
    if not isinstance(value, (dict, list, str)) or not value:
        fail(path, line, "provenance", "must be a non-empty object, array, or string")
    if not any("synthetic" in item.casefold() for item in provenance_strings(value)):
        fail(path, line, "provenance", "must identify the fixtures as synthetic")

    def reject_claims(item, key=""):
        key_text = key.casefold().replace("-", "_")
        if "population" in key_text or "human" in key_text:
            if item is False or (
                isinstance(item, str)
                and item.casefold() in {"false", "no", "none", "not applicable"}
            ):
                return
            fail(path, line, "provenance", "human/population metadata must explicitly be negative")
        if isinstance(item, dict):
            for child_key, child in item.items():
                reject_claims(child, child_key)
        elif isinstance(item, list):
            for child in item:
                reject_claims(child, key)
        elif isinstance(item, str):
            text = item.casefold().replace("_", "-")
            claims = (
                r"\bhuman[- ](?:adjudicated|adjudication|reviewed)\b",
                r"\bpopulation[- ](?:samples?|sampled|studies|data|datasets?)\b",
                r"\brepresentative[- ](?:population[- ])?samples?\b",
            )
            for pattern in claims:
                for match in re.finditer(pattern, text):
                    prefix = text[:match.start()].rsplit(".", 1)[-1].rsplit(";", 1)[-1]
                    if not re.search(r"\b(?:not|no|never|non)\b", prefix):
                        fail(path, line, "provenance", "must not claim human adjudication or population sampling")

    reject_claims(value)


def validate_thresholds(value, path, text):
    line = member_line(text, "thresholds")
    if not isinstance(value, dict):
        fail(path, line, "thresholds", "must be a JSON object keyed by fixture kind")
    if set(value) != set(KINDS):
        if "per_kind" in value:
            fail(
                path,
                line,
                "thresholds",
                "schema mismatch: expected direct correction/prefix/next_word/phrase entries with min_* fields and explicit recall_k, min_recall, and min_recall_denominator for predictive kinds; nested per_kind uses prefix_completion/phrase_completion, minimum_* and additional_metrics, which does not declare the required recall denominator",
            )
        fail(path, line, "thresholds", "must define exactly: {}".format(", ".join(KINDS)))
    for kind in KINDS:
        threshold = value[kind]
        kind_line = member_line(text, kind, line)
        fields = set(EXPECTED_THRESHOLDS[kind])
        check_keys(threshold, fields, path, kind_line, "thresholds.{}".format(kind))
        expected = EXPECTED_THRESHOLDS[kind]
        if not isinstance(threshold["metric"], str) or metric_key(threshold["metric"]) not in expected_metric(kind):
            fail(path, kind_line, "thresholds.{}.metric".format(kind), "does not match the predeclared {} metric".format(expected["metric"]))
        for field in ("min_precision", "min_coverage") + (("min_recall",) if "min_recall" in expected else ()):
            number = threshold[field]
            if isinstance(number, bool) or not isinstance(number, (int, float)) or not math.isfinite(number) or not 0 <= number <= 1:
                fail(path, kind_line, "thresholds.{}.{}".format(kind, field), "must be a finite number from 0 to 1")
        for field in ("min_precision", "min_coverage"):
            if threshold[field] != expected[field]:
                fail(path, kind_line, "thresholds.{}.{}".format(kind, field), "must equal the predeclared {}".format(expected[field]))
        if not is_integer(threshold["min_denominator"]) or threshold["min_denominator"] != expected["min_denominator"]:
            fail(path, kind_line, "thresholds.{}.min_denominator".format(kind), "must equal the predeclared {}".format(expected["min_denominator"]))
        if "recall_k" in expected:
            if not is_integer(threshold["recall_k"]) or threshold["recall_k"] != expected["recall_k"]:
                fail(path, kind_line, "thresholds.{}.recall_k".format(kind), "must equal the predeclared {}".format(expected["recall_k"]))
            if threshold["min_recall"] != expected["min_recall"]:
                fail(path, kind_line, "thresholds.{}.min_recall".format(kind), "must equal the predeclared {}".format(expected["min_recall"]))
            minimum_recall_denominator = threshold["min_recall_denominator"]
            if not is_integer(minimum_recall_denominator) or minimum_recall_denominator < 100:
                fail(path, kind_line, "thresholds.{}.min_recall_denominator".format(kind), "must be an integer of at least 100 reference items")


def validate_manifest(document, path, text):
    check_keys(document, {"schema_version", "provenance", "thresholds", "fixtures"}, path, 1, "manifest")
    if not is_integer(document["schema_version"]) or document["schema_version"] != 1:
        fail(path, member_line(text, "schema_version"), "schema_version", "must be integer 1")
    validate_provenance(document["provenance"], path, member_line(text, "provenance"))
    validate_thresholds(document["thresholds"], path, text)
    if not isinstance(document["fixtures"], list):
        fail(path, member_line(text, "fixtures"), "fixtures", "must be an array")

    fixtures = {}
    for index, fixture in enumerate(document["fixtures"]):
        fallback = member_line(text, "fixtures")
        if not isinstance(fixture, dict):
            fail(path, fallback, "fixtures[{}]".format(index), "must be a JSON object")
        fixture_id = fixture.get("id")
        line = fixture_line(text, fixture_id, fallback) if isinstance(fixture_id, str) else fallback
        check_fields(
            fixture,
            FIXTURE_REQUIRED_FIELDS,
            FIXTURE_OPTIONAL_FIELDS,
            path,
            line,
            "fixtures[{}]".format(index),
        )
        where = "fixture {!r}".format(fixture_id)
        if not isinstance(fixture_id, str) or not fixture_id.strip():
            fail(path, line, where, "id must be a non-empty string")
        if not valid_unicode(fixture_id):
            fail(path, line, where, "id must contain valid Unicode scalar values")
        if fixture_id in fixtures:
            fail(path, line, where, "duplicate fixture id")
        kind = canonical_kind(fixture["kind"])
        if kind is None:
            fail(path, line, where, "kind must identify one of {}".format(", ".join(KINDS)))
        if not isinstance(fixture["review_status"], str) or fixture["review_status"] not in REVIEW_STATUSES:
            fail(path, line, where, "review_status must be one of {}".format(", ".join(sorted(REVIEW_STATUSES))))
        if not isinstance(fixture["must_abstain"], bool):
            fail(path, line, where, "must_abstain must be a boolean")
        accepted = fixture["acceptable_replacements"]
        if not isinstance(accepted, list) or any(not isinstance(item, str) for item in accepted):
            fail(path, line, where, "acceptable_replacements must be an array of strings")
        if len(set(accepted)) != len(accepted):
            fail(path, line, where, "acceptable_replacements must not contain duplicates")
        if fixture["must_abstain"] and accepted:
            fail(path, line, where, "must_abstain fixtures must have no acceptable replacements")
        if not fixture["must_abstain"] and not accepted:
            fail(path, line, where, "non-abstaining fixtures need at least one acceptable replacement")

        request = fixture["request"]
        check_fields(
            request,
            REQUEST_REQUIRED_FIELDS,
            REQUEST_OPTIONAL_FIELDS,
            path,
            line,
            where + ".request",
        )
        if "kind" in request and canonical_kind(request["kind"]) != kind:
            fail(path, line, where + ".request.kind", "must match the fixture kind")
        for field in ("protocol", "request_id", "configuration_revision"):
            if field in request and (not isinstance(request[field], str) or not request[field]):
                fail(path, line, where + ".request." + field, "must be a non-empty string")
        if "version" in request and (not is_integer(request["version"]) or request["version"] < 1):
            fail(path, line, where + ".request.version", "must be a positive integer")
        if "generation" in request and (not is_integer(request["generation"]) or request["generation"] < 0):
            fail(path, line, where + ".request.generation", "must be a non-negative integer")
        snapshot, expected = request["snapshot"], request["expected"]
        if not isinstance(snapshot, str):
            fail(path, line, where + ".request.snapshot", "must be a string")
        if not isinstance(expected, str):
            fail(path, line, where + ".request.expected", "must be a string")
        if not isinstance(request["context"], str):
            fail(path, line, where + ".request.context", "must be a string")
        if not valid_unicode(expected) or not valid_unicode(request["context"]):
            fail(path, line, where + ".request", "expected and context must contain valid Unicode scalar values")
        if any(not valid_unicode(item) for item in accepted):
            fail(path, line, where + ".acceptable_replacements", "values must contain valid Unicode scalar values")
        if "source" in fixture and (not isinstance(fixture["source"], str) or not fixture["source"]):
            fail(path, line, where + ".source", "must be a non-empty string")
        if "provenance" in fixture:
            validate_provenance(fixture["provenance"], path, line)
        if "protected_span_notes" in fixture and (
            not isinstance(fixture["protected_span_notes"], list)
            or any(not isinstance(note, str) for note in fixture["protected_span_notes"])
        ):
            fail(path, line, where + ".protected_span_notes", "must be an array of strings")
        if "review_status_description" in fixture and not isinstance(fixture["review_status_description"], str):
            fail(path, line, where + ".review_status_description", "must be a string")
        if "abstain_reason" in fixture and fixture["abstain_reason"] is not None and not isinstance(fixture["abstain_reason"], str):
            fail(path, line, where + ".abstain_reason", "must be a string or null")
        if "gated_example_only" in fixture and not isinstance(fixture["gated_example_only"], bool):
            fail(path, line, where + ".gated_example_only", "must be a boolean")
        try:
            snapshot_bytes = snapshot.encode("utf-8")
        except UnicodeEncodeError:
            fail(path, line, where + ".request.snapshot", "must contain valid Unicode scalar values")
        cursor = request["cursor_byte"]
        if not is_integer(cursor) or cursor < 0 or cursor > len(snapshot_bytes):
            fail(path, line, where + ".request.cursor_byte", "must be an in-bounds UTF-8 byte offset")
        if not utf8_boundary(snapshot_bytes, cursor):
            fail(path, line, where + ".request.cursor_byte", "must be on a UTF-8 character boundary")
        start, end = byte_range(request["anchor_bytes"], path, line, where + ".request.anchor_bytes", True)
        if end > len(snapshot_bytes):
            fail(path, line, where + ".request.anchor_bytes", "range exceeds request.snapshot UTF-8 byte length")
        if not utf8_boundary(snapshot_bytes, start) or not utf8_boundary(snapshot_bytes, end):
            fail(path, line, where + ".request.anchor_bytes", "range must use UTF-8 character boundaries")
        actual_expected = snapshot_bytes[start:end].decode("utf-8")
        if expected != actual_expected:
            fail(path, line, where + ".request.expected", "must exactly equal the source slice selected by anchor_bytes")

        protected = fixture["protected_spans"]
        if not isinstance(protected, list):
            fail(path, line, where + ".protected_spans", "must be an array of byte ranges")
        protected_ranges = []
        for span_index, span in enumerate(protected):
            span_start, span_end = byte_range(
                span, path, line, where + ".protected_spans[{}]".format(span_index), False
            )
            if span_end > len(snapshot_bytes):
                fail(path, line, where + ".protected_spans[{}]".format(span_index), "range exceeds snapshot byte length")
            if not utf8_boundary(snapshot_bytes, span_start) or not utf8_boundary(snapshot_bytes, span_end):
                fail(path, line, where + ".protected_spans[{}]".format(span_index), "range must use UTF-8 character boundaries")
            protected_ranges.append((span_start, span_end))
        overlaps_protected = any(
            (start == end and span_start <= start <= span_end)
            or (start < span_end and span_start < end)
            for span_start, span_end in protected_ranges
        )
        if overlaps_protected and not fixture["must_abstain"]:
            fail(path, line, where, "an anchor intersecting a protected span must require abstention")

        fixture["_line"] = line
        fixture["_canonical_kind"] = kind
        fixture["_anchor"] = (start, end)
        fixture["_protected_ranges"] = protected_ranges
        fixtures[fixture_id] = fixture
    return fixtures


def load_predictions(path, text, fixtures):
    predictions = {}
    lines = text.splitlines()
    for line_number, raw_line in enumerate(lines, 1):
        if not raw_line.strip():
            fail(path, line_number, "predictions", "blank lines are not valid JSONL records")
        row = load_json(raw_line, path, line_number - 1)
        if not isinstance(row, dict):
            fail(path, line_number, "predictions", "each line must contain one JSON object")
        required = {"fixture_id", "kind"}
        if not required <= set(row):
            fail(path, line_number, "predictions", "each record needs fixture_id and kind")
        replacement_fields = {field for field in ("replacements", "candidates") if field in row}
        if len(replacement_fields) != 1:
            fail(path, line_number, "predictions", "provide exactly one of replacements or candidates")
        allowed = required | replacement_fields | {"abstain_reason"}
        unknown = set(row) - allowed
        if unknown:
            fail(path, line_number, "predictions", "unknown field(s): {}".format(", ".join(sorted(unknown))))
        fixture_id = row["fixture_id"]
        if not isinstance(fixture_id, str) or not fixture_id:
            fail(path, line_number, "predictions.fixture_id", "must be a non-empty string")
        if fixture_id not in fixtures:
            fail(path, line_number, "predictions.fixture_id", "unknown fixture id {!r}".format(fixture_id))
        if fixture_id in predictions:
            fail(path, line_number, "predictions.fixture_id", "duplicate fixture id {!r}".format(fixture_id))
        fixture = fixtures[fixture_id]
        prediction_kind = canonical_kind(row["kind"])
        if prediction_kind is None:
            fail(path, line_number, "predictions.kind", "must be one of {}".format(", ".join(KINDS)))
        if prediction_kind != fixture["_canonical_kind"]:
            fail(path, line_number, "predictions.kind", "does not match fixture kind {!r}".format(fixture["kind"]))
        replacements = row[next(iter(replacement_fields))]
        if not isinstance(replacements, list) or any(not isinstance(item, str) for item in replacements):
            fail(path, line_number, "predictions.replacements", "must be an array of strings")
        if any(not valid_unicode(item) for item in replacements):
            fail(path, line_number, "predictions.replacements", "values must contain valid Unicode scalar values")
        if len(set(replacements)) != len(replacements):
            fail(path, line_number, "predictions.replacements", "must not contain duplicates")
        reason = row.get("abstain_reason")
        if "abstain_reason" in row and (
            not isinstance(reason, str) or not reason.strip() or not valid_unicode(reason)
        ):
            fail(path, line_number, "predictions.abstain_reason", "must be a non-empty string when present")
        if replacements and reason is not None:
            fail(path, line_number, "predictions", "abstain_reason cannot accompany emitted replacements")
        predictions[fixture_id] = {"replacements": replacements, "abstain_reason": reason, "line": line_number}

    missing = sorted(set(fixtures) - set(predictions))
    if missing:
        fail(path, len(lines) + 1, "predictions", "missing fixture id(s): {}".format(", ".join(missing)))
    return predictions


def evaluate(fixtures, predictions, thresholds):
    results = {}
    for kind in KINDS:
        rows = [fixture for fixture in fixtures.values() if fixture["_canonical_kind"] == kind]
        eligible = list(rows)
        positive = [row for row in eligible if not row["must_abstain"]]
        negative = [row for row in eligible if row["must_abstain"]]
        predicted_positive = 0
        precision_total = 0
        precision_correct = 0
        recall_numerator = 0
        recall_denominator = 0
        failures = []

        for fixture in eligible:
            output = predictions[fixture["id"]]
            replacements = output["replacements"]
            if fixture["must_abstain"]:
                if replacements or not output["abstain_reason"]:
                    failures.append("{}: must abstain with zero candidates and a reason".format(fixture["id"]))
            if replacements and not fixture["must_abstain"]:
                predicted_positive += 1
            if "recall_k" in thresholds[kind] and not fixture["must_abstain"]:
                references = set(fixture["acceptable_replacements"])
                recall_denominator += len(references)
                recall_numerator += len(set(replacements[:thresholds[kind]["recall_k"]]) & references)
            for index, replacement in enumerate(replacements):
                valid = (
                    not fixture["must_abstain"]
                    and replacement in fixture["acceptable_replacements"]
                )
                # Protected spans outside the active anchor do not affect this edit.
                start, end = fixture["_anchor"]
                touches_protected = any(
                    (start == end and span_start <= start <= span_end)
                    or (start < span_end and span_start < end)
                    for span_start, span_end in fixture["_protected_ranges"]
                )
                valid = valid and not touches_protected
                if replacement not in fixture["acceptable_replacements"]:
                    failures.append("{}: emitted replacement {!r} is not reviewed acceptable".format(fixture["id"], replacement))
                if fixture["must_abstain"]:
                    failures.append("{}: emitted a candidate for a must-abstain fixture".format(fixture["id"]))
                if touches_protected:
                    failures.append("{}: emitted a candidate intersecting a protected span".format(fixture["id"]))
                if kind == "correction" or index == 0:
                    precision_total += 1
                    precision_correct += int(valid)

        coverage_denominator = len(positive)
        precision = precision_correct / precision_total if precision_total else None
        coverage = predicted_positive / coverage_denominator if coverage_denominator else None
        threshold = thresholds[kind]
        recall = recall_numerator / recall_denominator if recall_denominator else None
        support = {
            "fixtures": len(eligible),
            "positive": len(positive),
            "must_abstain": len(negative),
        }
        support_shortfalls = []
        if support["fixtures"] < threshold["min_denominator"]:
            support_shortfalls.append("fixtures {}/{}".format(support["fixtures"], threshold["min_denominator"]))
        if support["positive"] < 100:
            support_shortfalls.append("positive {}/100".format(support["positive"]))
        if support["must_abstain"] < 100:
            support_shortfalls.append("must-abstain {}/100".format(support["must_abstain"]))
        adequate = not support_shortfalls
        recall_supported = (
            "min_recall_denominator" not in threshold
            or recall_denominator >= threshold["min_recall_denominator"]
        )
        gate_failures = list(failures)
        if not adequate:
            gate_failures.append("sample support shortfall: {}".format("; ".join(support_shortfalls)))
        if precision is None or precision < threshold["min_precision"]:
            gate_failures.append("precision below threshold or has no emitted-candidate denominator")
        if coverage is None or coverage < threshold["min_coverage"]:
            gate_failures.append("coverage below threshold or has no positive-fixture denominator")
        if not recall_supported:
            gate_failures.append(
                "recall reference shortfall: {}/{}".format(
                    recall_denominator, threshold["min_recall_denominator"]
                )
            )
        if "min_recall" in threshold and (recall is None or recall < threshold["min_recall"]):
            gate_failures.append("acceptable recall below threshold or has no reference denominator")
        results[kind] = {
            "eligible": len(eligible),
            "positive": len(positive),
            "negative": len(negative),
            "covered": predicted_positive,
            "precision_correct": precision_correct,
            "precision_total": precision_total,
            "precision": precision,
            "coverage": coverage,
            "recall_numerator": recall_numerator,
            "recall_denominator": recall_denominator,
            "recall": recall,
            "recall_supported": recall_supported,
            "adequate": adequate,
            "support": support,
            "support_shortfalls": support_shortfalls,
            "passed": not gate_failures,
            "failures": gate_failures,
        }
    return results


def pct(value):
    return "n/a" if value is None else "{:.2%}".format(value)


def print_structural_summary(fixtures, thresholds):
    print("Manifest structurally valid. Fixture text and acceptable sets are synthetic and fixture-authored.")
    print("No predictions supplied: every kind is NOT EVALUATED; denominator shortfalls do not invalidate the manifest or pass a gate.")
    total_shortfall = 0
    total_required = 0
    for kind in KINDS:
        rows = [fixture for fixture in fixtures.values() if fixture["_canonical_kind"] == kind]
        positive = [fixture for fixture in rows if not fixture["must_abstain"]]
        must_abstain = [fixture for fixture in rows if fixture["must_abstain"]]
        threshold = thresholds[kind]
        status = "NOT EVALUATED"
        positive_required = 100
        abstain_required = 100
        positive_shortfall = max(0, positive_required - len(positive))
        abstain_shortfall = max(0, abstain_required - len(must_abstain))
        kind_shortfall = positive_shortfall + abstain_shortfall
        total_shortfall += kind_shortfall
        total_required += positive_required + abstain_required
        details = "fixtures {}/{} (stratum shortfall {}); positive {}/100 (short {}); must-abstain {}/100 (short {})".format(
            len(rows),
            threshold["min_denominator"],
            kind_shortfall,
            len(positive),
            positive_shortfall,
            len(must_abstain),
            abstain_shortfall,
        )
        if "recall_k" in threshold:
            reference_items = sum(len(fixture["acceptable_replacements"]) for fixture in positive)
            recall_shortfall = max(0, threshold["min_recall_denominator"] - reference_items)
            details += "; recall references {}/{} (short {})".format(
                reference_items, threshold["min_recall_denominator"], recall_shortfall
            )
        print("  {}: {}; {}".format(kind, status, details))
    print(
        "Total positive/must-abstain fixture-slot shortfall: {}/{} required slots.".format(
            total_shortfall, total_required
        )
    )


def print_evaluation_summary(results, thresholds):
    print("Synthetic fixture-only evaluation over finite fixture-authored reference sets; no population or model-quality claim.")
    print("Precision denominator: emitted replacement decisions (top-1 only except correction uses every emitted replacement).")
    print("Coverage denominator: positive fixtures (must_abstain=false) with an accepted synthetic review status.")
    print("Recall: micro-average Σ|set(first-k predictions) ∩ acceptable_replacements| / Σ|acceptable_replacements| over positive fixtures only; references are fixture-authored and fixture-only.")
    print("Sample support: at least 200 fixtures per kind, including 100 positive and 100 must-abstain fixtures.")
    failed = False
    for kind in KINDS:
        result = results[kind]
        threshold = thresholds[kind]
        precision = "{}/{} ({})".format(
            result["precision_correct"], result["precision_total"], pct(result["precision"])
        )
        coverage = "{}/{} ({})".format(result["covered"], result["positive"], pct(result["coverage"]))
        if "recall_k" in threshold:
            recall = "@{} {}/{} ({}) (min {:.2%}; reference items min {})".format(
                threshold["recall_k"],
                result["recall_numerator"],
                result["recall_denominator"],
                pct(result["recall"]),
                threshold["min_recall"],
                threshold["min_recall_denominator"],
            )
        else:
            recall = "not gated"
        if result["passed"]:
            status = "GATE PASSED (fixture-only; product enablement not implied)"
        elif not result["adequate"] or not result["recall_supported"]:
            status = "INCOMPLETE / NOT PASSED (insufficient sample support)"
            failed = True
        else:
            status = "DISABLED / NOT PASSED"
            failed = True
        print(
            "  {}: {}; precision {} (min {:.2%}); coverage {} (min {:.2%}); recall {}; fixtures {}/{} / positive {}/100 / must-abstain {}/100".format(
                kind,
                status,
                precision,
                threshold["min_precision"],
                coverage,
                threshold["min_coverage"],
                recall,
                result["eligible"],
                threshold["min_denominator"],
                result["positive"],
                result["negative"],
            )
        )
        for reason in result["failures"]:
            print("    - {}".format(reason))
    return failed


def main(argv=None):
    parser = argparse.ArgumentParser(
        description=__doc__,
        epilog=(
            "Prediction JSONL records require fixture_id, kind, and exactly one of "
            "replacements or candidates (an array of strings); abstain_reason is optional."
        ),
    )
    default_manifest = Path(__file__).resolve().parent.parent / "tests/fixtures/predictive/manifest.json"
    parser.add_argument("--manifest", type=Path, default=default_manifest, help="fixture manifest (default: %(default)s)")
    parser.add_argument("--predictions", type=Path, help="optional JSONL predictions, one fixture_id record per line")
    args = parser.parse_args(argv)

    try:
        manifest_text = args.manifest.read_text(encoding="utf-8")
        document = load_json(manifest_text, args.manifest)
        fixtures = validate_manifest(document, args.manifest, manifest_text)
        if args.predictions is None:
            print_structural_summary(fixtures, document["thresholds"])
            return 0
        predictions_text = args.predictions.read_text(encoding="utf-8")
        predictions = load_predictions(args.predictions, predictions_text, fixtures)
        thresholds = document["thresholds"]
        failed = print_evaluation_summary(evaluate(fixtures, predictions, thresholds), thresholds)
        if failed:
            print("One or more evaluated gates failed or were incomplete; exit status 1.")
        return 1 if failed else 0
    except (OSError, UnicodeError) as error:
        print("ERROR: {}".format(error), file=sys.stderr)
        return 2
    except EvaluationError as error:
        print("ERROR: {}".format(error), file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
