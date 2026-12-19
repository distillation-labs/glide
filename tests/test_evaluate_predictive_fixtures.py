"""CLI regression tests for the synthetic predictive-fixture evaluator."""

import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
EVALUATOR = ROOT / "scripts" / "evaluate-predictive-fixtures.py"
KINDS = ("correction", "prefix", "next_word", "phrase")


def manifest_thresholds():
    return {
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


def make_manifest():
    fixtures = []
    for kind in KINDS:
        for index in range(200):
            positive = index < 100
            fixture_id = "{}-{:03d}".format(kind, index)
            if positive:
                request = {
                    "snapshot": "bad",
                    "cursor_byte": 3,
                    "anchor_bytes": [0, 3],
                    "expected": "bad",
                    "context": "synthetic ",
                }
                acceptable = ["good"]
                protected = []
            else:
                request = {
                    "snapshot": "cmd",
                    "cursor_byte": 0,
                    "anchor_bytes": [0, 0],
                    "expected": "",
                    "context": "",
                }
                acceptable = []
                protected = [[0, 3]]
            fixtures.append(
                {
                    "id": fixture_id,
                    "kind": kind,
                    "request": request,
                    "acceptable_replacements": acceptable,
                    "must_abstain": not positive,
                    "protected_spans": protected,
                    "review_status": "agent-reviewed",
                }
            )
    return {
        "schema_version": 1,
        "provenance": {"origin": "synthetic fixtures; agent-reviewed examples"},
        "thresholds": manifest_thresholds(),
        "fixtures": fixtures,
    }


def make_predictions(manifest):
    predictions = []
    for fixture in manifest["fixtures"]:
        row = {
            "fixture_id": fixture["id"],
            "kind": fixture["kind"],
            "replacements": (
                [fixture["acceptable_replacements"][0]]
                if not fixture["must_abstain"]
                else []
            ),
        }
        if fixture["must_abstain"]:
            row["abstain_reason"] = "protected synthetic case"
        predictions.append(row)
    return predictions


class PredictiveFixtureEvaluatorTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix="predictive-fixtures-")
        self.addCleanup(self.temp.cleanup)
        self.directory = Path(self.temp.name)
        self.manifest_path = self.directory / "manifest.json"
        self.predictions_path = self.directory / "predictions.jsonl"
        self.manifest = make_manifest()

    def write_manifest(self):
        self.manifest_path.write_text(json.dumps(self.manifest), encoding="utf-8")

    def write_predictions(self, rows):
        self.predictions_path.write_text(
            "\n".join(json.dumps(row) for row in rows) + "\n", encoding="utf-8"
        )

    def run_evaluator(self, predictions=True, manifest_path=None):
        command = [
            sys.executable,
            str(EVALUATOR),
            "--manifest",
            str(manifest_path or self.manifest_path),
        ]
        if predictions:
            command.extend(["--predictions", str(self.predictions_path)])
        return subprocess.run(command, capture_output=True, text=True, check=False)

    def test_no_predictions_reports_not_evaluated(self):
        self.write_manifest()
        result = self.run_evaluator(predictions=False)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stdout.count("NOT EVALUATED"), 5)
        self.assertNotIn("GATE PASSED", result.stdout)

    def test_current_18_fixture_manifest_reports_shortfalls_not_schema_error(self):
        path = ROOT / "tests" / "fixtures" / "predictive" / "manifest.json"
        current = json.loads(path.read_text(encoding="utf-8"))
        self.assertEqual(len(current["fixtures"]), 18)
        result = self.run_evaluator(predictions=False, manifest_path=path)
        self.assertEqual(result.returncode, 0, result.stderr + result.stdout)
        self.assertNotIn("ERROR", result.stderr)
        self.assertEqual(result.stdout.count("NOT EVALUATED"), 5)
        self.assertNotIn("GATE PASSED", result.stdout)
        self.assertIn(
            "correction: NOT EVALUATED; fixtures 9/200 (stratum shortfall 191); positive 2/100 (short 98); must-abstain 7/100 (short 93)",
            result.stdout,
        )
        for kind in ("prefix", "next_word", "phrase"):
            self.assertIn(
                "{}: NOT EVALUATED; fixtures 3/200 (stratum shortfall 197); positive 1/100 (short 99); must-abstain 2/100 (short 98); recall references 1/100 (short 99)".format(kind),
                result.stdout,
            )
        self.assertIn(
            "Total positive/must-abstain fixture-slot shortfall: 782/800 required slots.",
            result.stdout,
        )

    def test_current_underpowered_manifest_with_predictions_is_incomplete_exit_one(self):
        path = ROOT / "tests" / "fixtures" / "predictive" / "manifest.json"
        current = json.loads(path.read_text(encoding="utf-8"))
        self.write_predictions(make_predictions(current))
        result = self.run_evaluator(manifest_path=path)
        self.assertEqual(result.returncode, 1, result.stderr + result.stdout)
        self.assertNotIn("GATE PASSED", result.stdout)
        self.assertEqual(result.stdout.count("INCOMPLETE / NOT PASSED"), 4)
        self.assertIn("fixtures 9/200 / positive 2/100 / must-abstain 7/100", result.stdout)
        self.assertIn("One or more evaluated gates failed or were incomplete; exit status 1.", result.stdout)

    def test_recall_gate_passes_with_full_reference_coverage(self):
        self.write_manifest()
        self.write_predictions(make_predictions(self.manifest))
        result = self.run_evaluator()
        self.assertEqual(result.returncode, 0, result.stderr + result.stdout)
        self.assertEqual(result.stdout.count("GATE PASSED"), 4)
        self.assertIn("no population or model-quality claim", result.stdout)
        self.assertIn("recall @16 100/100 (100.00%)", result.stdout)
        self.assertIn("recall @3 100/100 (100.00%)", result.stdout)

    def test_recall_gate_fails_without_relaxing_precision_or_coverage(self):
        for fixture in self.manifest["fixtures"]:
            if fixture["kind"] == "prefix" and not fixture["must_abstain"]:
                fixture["acceptable_replacements"] = ["first", "second"]
        rows = make_predictions(self.manifest)
        for row in rows:
            if row["kind"] == "prefix" and row["replacements"]:
                row["replacements"] = ["first"]
        self.write_manifest()
        self.write_predictions(rows)
        result = self.run_evaluator()
        self.assertEqual(result.returncode, 1, result.stderr + result.stdout)
        self.assertIn("prefix: DISABLED / NOT PASSED", result.stdout)
        self.assertIn("recall @16 100/200 (50.00%) (min 95.00%; reference items min 100)", result.stdout)
        self.assertIn("coverage 100/100 (100.00%) (min 80.00%)", result.stdout)

    def test_recall_uses_only_the_first_k_candidates(self):
        for fixture in self.manifest["fixtures"]:
            if fixture["kind"] == "prefix" and fixture["id"] == "prefix-000":
                fixture["acceptable_replacements"] = ["p{:02d}".format(i) for i in range(17)]
            elif fixture["kind"] in ("next_word", "phrase") and fixture["id"].endswith("-000"):
                fixture["acceptable_replacements"] = ["w{:02d}".format(i) for i in range(4)]
        rows = make_predictions(self.manifest)
        by_id = {row["fixture_id"]: row for row in rows}
        by_id["prefix-000"]["replacements"] = ["p{:02d}".format(i) for i in range(17)]
        for kind in ("next_word", "phrase"):
            by_id[kind + "-000"]["replacements"] = ["w{:02d}".format(i) for i in range(4)]
        self.write_manifest()
        self.write_predictions(rows)
        result = self.run_evaluator()
        self.assertEqual(result.returncode, 0, result.stderr + result.stdout)
        self.assertIn("recall @16 115/116 (99.14%)", result.stdout)
        self.assertIn("recall @3 102/103 (99.03%)", result.stdout)

    def test_empty_positive_reference_set_is_manifest_error(self):
        self.manifest["fixtures"][0]["acceptable_replacements"] = []
        self.write_manifest()
        result = self.run_evaluator(predictions=False)
        self.assertEqual(result.returncode, 2)
        self.assertIn("non-abstaining fixtures need at least one acceptable replacement", result.stderr)
        self.assertRegex(result.stderr, r"manifest\.json:\d+:")

    def test_missing_acceptable_replacements_is_manifest_error(self):
        del self.manifest["fixtures"][0]["acceptable_replacements"]
        self.write_manifest()
        result = self.run_evaluator(predictions=False)
        self.assertEqual(result.returncode, 2)
        self.assertIn("missing field(s): acceptable_replacements", result.stderr)

    def test_unknown_fixture_field_is_rejected(self):
        self.manifest["fixtures"][0]["unexpected"] = "not part of the schema"
        self.write_manifest()
        result = self.run_evaluator(predictions=False)
        self.assertEqual(result.returncode, 2)
        self.assertIn("unknown field(s): unexpected", result.stderr)

    def test_recall_threshold_fields_are_required_and_strict(self):
        del self.manifest["thresholds"]["prefix"]["recall_k"]
        self.write_manifest()
        result = self.run_evaluator(predictions=False)
        self.assertEqual(result.returncode, 2)
        self.assertIn("thresholds.prefix: missing field(s): recall_k", result.stderr)

    def test_recall_reference_denominator_cannot_be_vacuous(self):
        self.manifest["thresholds"]["prefix"]["min_recall_denominator"] = 120
        self.write_manifest()
        self.write_predictions(make_predictions(self.manifest))
        result = self.run_evaluator()
        self.assertEqual(result.returncode, 1, result.stderr + result.stdout)
        self.assertIn("recall reference shortfall: 100/120", result.stdout)
        self.assertIn("recall @16 100/100 (100.00%) (min 95.00%; reference items min 120)", result.stdout)

    def test_recall_reference_minimum_cannot_be_lowered_below_100(self):
        self.manifest["thresholds"]["prefix"]["min_recall_denominator"] = 99
        self.write_manifest()
        result = self.run_evaluator(predictions=False)
        self.assertEqual(result.returncode, 2)
        self.assertIn("must be an integer of at least 100 reference items", result.stderr)

    def test_correction_has_no_recall_threshold_fields(self):
        self.manifest["thresholds"]["correction"]["recall_k"] = 16
        self.write_manifest()
        result = self.run_evaluator(predictions=False)
        self.assertEqual(result.returncode, 2)
        self.assertIn("thresholds.correction: unknown field(s): recall_k", result.stderr)

    def test_unknown_prediction_field_is_rejected(self):
        self.write_manifest()
        rows = make_predictions(self.manifest)
        rows[0]["confidence"] = 0.99
        self.write_predictions(rows)
        result = self.run_evaluator()
        self.assertEqual(result.returncode, 2)
        self.assertIn("unknown field(s): confidence", result.stderr)
        self.assertRegex(result.stderr, r"predictions\.jsonl:1:")

    def test_required_abstention_without_reason_fails_gate(self):
        self.write_manifest()
        rows = make_predictions(self.manifest)
        abstention = next(row for row in rows if row["fixture_id"] == "correction-100")
        del abstention["abstain_reason"]
        self.write_predictions(rows)
        result = self.run_evaluator()
        self.assertEqual(result.returncode, 1)
        self.assertIn("must abstain with zero candidates and a reason", result.stdout)
        self.assertIn("correction: DISABLED / NOT PASSED", result.stdout)

    def test_candidate_on_required_abstention_fails_gate(self):
        self.write_manifest()
        rows = make_predictions(self.manifest)
        abstention = next(row for row in rows if row["fixture_id"] == "correction-100")
        abstention["replacements"] = ["unsafe"]
        abstention.pop("abstain_reason")
        self.write_predictions(rows)
        result = self.run_evaluator()
        self.assertEqual(result.returncode, 1)
        self.assertIn("emitted a candidate for a must-abstain fixture", result.stdout)

    def test_unacceptable_emitted_replacement_fails_gate(self):
        self.write_manifest()
        rows = make_predictions(self.manifest)
        rows[0]["replacements"] = ["not-reviewed"]
        self.write_predictions(rows)
        result = self.run_evaluator()
        self.assertEqual(result.returncode, 1)
        self.assertIn("is not reviewed acceptable", result.stdout)

    def test_expected_source_slice_must_match_anchor(self):
        self.manifest["fixtures"][0]["request"]["expected"] = "wrong"
        self.write_manifest()
        result = self.run_evaluator(predictions=False)
        self.assertEqual(result.returncode, 2)
        self.assertIn("must exactly equal the source slice selected by anchor_bytes", result.stderr)

    def test_utf8_byte_boundary_is_validated(self):
        fixture = self.manifest["fixtures"][0]
        fixture["request"].update(
            snapshot="éx", cursor_byte=2, anchor_bytes=[0, 2], expected="é"
        )
        self.write_manifest()
        valid = self.run_evaluator(predictions=False)
        self.assertEqual(valid.returncode, 0, valid.stderr)
        fixture["request"]["anchor_bytes"] = [1, 2]
        self.write_manifest()
        invalid = self.run_evaluator(predictions=False)
        self.assertEqual(invalid.returncode, 2)
        self.assertIn("range must use UTF-8 character boundaries", invalid.stderr)

    def test_malformed_predictions_report_line_number(self):
        self.write_manifest()
        self.predictions_path.write_text('{bad json}\n', encoding="utf-8")
        result = self.run_evaluator()
        self.assertEqual(result.returncode, 2)
        self.assertRegex(result.stderr, r"predictions\.jsonl:1:\d+: invalid JSON")


if __name__ == "__main__":
    unittest.main()
