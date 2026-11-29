"""Tests for NFMD Gold v1 tooling. Run from ml/: .venv/bin/python -m unittest discover -s tests -v"""

import json
import os
import tempfile
import unittest
from pathlib import Path

from netra_gold import agreement, blind
from netra_gold.schema import GoldSchemaError, validate_record

LAB = {"intent": "payment_detail_change", "indicators": [], "case_assessment": "suspicious_needs_verification",
       "scenario_category": "payment_redirection"}


def record(**over):
    r = {"id": "t-1", "split": "train", "scenario_family": "F", "author": {"type": "human", "id": "A9"}, "language": "en",
         "channel": "email", "message": {"from_name": "x", "from_address": "a@b.example", "reply_to": None, "subject": None,
                                         "body": "Our bank account changed."},
         "context": {"business": "B"}, "suggested_labels": None, "annotations": [], "gold": None, "review_status": "draft",
         "provenance": {"created_by": "test"}, "synthetic_only": True}
    r.update(over)
    return r


def ann(aid, **over):
    a = {"annotator_id": aid, "context_sufficient": True, **LAB}
    a.update(over)
    return a


class SchemaTests(unittest.TestCase):
    def test_valid_draft(self):
        validate_record(record())

    def test_claude_draft_cannot_be_blind_test(self):
        r = record(split="blind_test", author={"type": "claude_draft", "id": "claude"})
        with self.assertRaisesRegex(GoldSchemaError, "human-authored"):
            validate_record(r)

    def test_blind_test_requires_double_review(self):
        r = record(split="blind_test", annotations=[ann("A1")], gold={**LAB, "decided_by": "single"}, review_status="single_reviewed")
        with self.assertRaisesRegex(GoldSchemaError, "double review"):
            validate_record(r)
        r["single_reviewer_limitation"] = True
        validate_record(r)  # explicitly recorded limitation is accepted

    def test_gold_requires_human_annotation(self):
        with self.assertRaisesRegex(GoldSchemaError, "at least one human annotation"):
            validate_record(record(gold={**LAB, "decided_by": "single"}, review_status="draft"))

    def test_agreement_must_really_agree(self):
        r = record(annotations=[ann("A1"), ann("A2", case_assessment="fraudulent")], gold={**LAB, "decided_by": "agreement"},
                   review_status="double_reviewed")
        with self.assertRaisesRegex(GoldSchemaError, "do not agree"):
            validate_record(r)

    def test_annotator_ids_are_pseudonymous(self):
        with self.assertRaisesRegex(GoldSchemaError, "pseudonymous"):
            validate_record(record(annotations=[ann("Priya")], review_status="in_annotation"))

    def test_real_data_flag_rejected(self):
        with self.assertRaisesRegex(GoldSchemaError, "synthetic_only"):
            validate_record(record(synthetic_only=False))

    def test_unknown_labels_rejected(self):
        with self.assertRaises(GoldSchemaError):
            validate_record(record(suggested_labels={**LAB, "intent": "approve_payment"}))


class AgreementTests(unittest.TestCase):
    def test_kappa(self):
        self.assertEqual(agreement.cohen_kappa(["a", "b", "a", "b"], ["a", "b", "a", "b"]), 1.0)
        self.assertAlmostEqual(agreement.cohen_kappa(["a", "a", "b", "b"], ["a", "b", "a", "b"]), 0.0)

    def test_finalise_only_full_agreement(self):
        rows = [record(id="r1", annotations=[ann("A1"), ann("A2")], review_status="in_annotation"),
                record(id="r2", annotations=[ann("A1"), ann("A2", indicators=["urgency"])], review_status="in_annotation")]
        with tempfile.TemporaryDirectory() as d:
            p = Path(d) / "f.jsonl"
            p.write_text("\n".join(json.dumps(r) for r in rows) + "\n")
            agreement.save(p, rows)
            for r, x, y in agreement.pairs(rows):
                if agreement.same_labels(x, y):
                    r["gold"], r["review_status"] = agreement.gold_from(x, "agreement"), "double_reviewed"
            agreement.save(p, rows)
            self.assertEqual(rows[0]["gold"]["decided_by"], "agreement")
            self.assertIsNone(rows[1]["gold"])
            rep = agreement.report(rows)
            self.assertEqual(len(rep["disagreements"]), 1)


class BlindTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        d = Path(self.tmp.name)
        self._orig = (blind.MANIFEST, blind.ACCESS_LOG)
        blind.MANIFEST, blind.ACCESS_LOG = d / "MANIFEST.json", d / "ACCESS_LOG.jsonl"
        r = record(id="b1", split="blind_test", annotations=[ann("A1"), ann("A2")], gold={**LAB, "decided_by": "agreement"},
                   review_status="double_reviewed")
        self.file = d / "blind.jsonl"
        self.file.write_text(json.dumps(r) + "\n")

    def tearDown(self):
        blind.MANIFEST, blind.ACCESS_LOG = self._orig
        os.environ.pop(blind.CONFIRM_ENV, None)
        self.tmp.cleanup()

    def test_requires_confirmation_and_logs_access(self):
        blind.seal(self.file)
        with self.assertRaises(blind.BlindAccessError):
            blind.load_blind_for_final_evaluation(self.file, "test", ["x"])
        os.environ[blind.CONFIRM_ENV] = blind.CONFIRM_VALUE
        rows = blind.load_blind_for_final_evaluation(self.file, "test", ["x"])
        self.assertEqual(len(rows), 1)
        self.assertEqual(len(blind.ACCESS_LOG.read_text().splitlines()), 1)

    def test_tampering_detected(self):
        blind.seal(self.file)
        self.file.write_text(self.file.read_text().replace("Our bank", "Our new bank"))
        os.environ[blind.CONFIRM_ENV] = blind.CONFIRM_VALUE
        with self.assertRaisesRegex(blind.BlindAccessError, "does not match"):
            blind.load_blind_for_final_evaluation(self.file, "test", ["x"])

    def test_training_loaders_refuse_blind_records(self):
        with self.assertRaises(blind.BlindAccessError):
            blind.assert_not_blind([{"id": "b1", "split": "blind_test"}], "training")


if __name__ == "__main__":
    unittest.main()
