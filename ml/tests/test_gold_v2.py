"""Tests for taxonomy v2 tooling: schema/provenance, context checks, migration, split,
leakage audit, metrics, perturbations, annotation I/O. Fixtures are fictional."""

from __future__ import annotations

import csv
import tempfile
import unittest
from pathlib import Path

import numpy as np

from netra_gold import annotation_io as aio
from netra_gold import context_checks, metrics, perturb, split
from netra_gold.build_annotator import build
from netra_gold.schema_v2 import (CONTEXT_ANOMALIES, SchemaV2Error, validate_file_level, validate_record)

ML = Path(__file__).resolve().parents[1]


def labels(**kw):
    base = {"intent": "supplier_bank_detail_change", "indicators": ["suspicious_payment_redirection"],
            "context_anomalies": {a: "not_assessable" for a in CONTEXT_ANOMALIES},
            "case_assessment": "suspicious_needs_verification", "scenario": "payment_redirection"}
    return base | kw


def rec(i=1, **kw):
    r = {"id": f"t-{i}", "taxonomy_version": "v2", "dataset_version": "test", "tier": "unassigned", "language": "en",
         "channel": "email", "message": {"from_name": "Asha Rao", "from_address": "a@vendor.example", "reply_to": None,
                                         "subject": "Bank change", "body": f"Please use our new account {i}."},
         "context": {}, "groups": {"template_id": f"tpl-{i}", "scenario_family": "BANKCHG", "lineage_id": f"lin-{i}",
                                   "vendor_key": f"v{i}", "sender_domain": "vendor.example", "campaign_id": None},
         "origin": {"kind": "llm_generated", "parent_id": None, "source": "test", "licence": "internal",
                    "created_at": "2026-11-29T00:00:00Z"},
         "author": {"type": "claude_draft", "id": "claude"},
         "proposed_labels": labels() | {"source": "test", "verified": False},
         "annotations": [], "gold": None, "review_status": "draft", "synthetic_only": True}
    r.update(kw)
    return r


def ann(aid, **kw):
    return {"annotator_id": aid, **labels(**kw), "context_sufficient": True}


class SchemaV2(unittest.TestCase):
    def test_valid_draft(self):
        validate_record(rec())

    def test_proposed_labels_must_be_unverified(self):
        r = rec()
        r["proposed_labels"]["verified"] = True
        with self.assertRaises(SchemaV2Error):
            validate_record(r)

    def test_gold_requires_human_annotation(self):
        with self.assertRaisesRegex(SchemaV2Error, "human annotation"):
            validate_record(rec(gold=labels() | {"decided_by": "single"}, review_status="single_reviewed"))

    def test_blocked_origins(self):
        for kind in ("public_dataset", "real_redacted"):
            r = rec()
            r["origin"]["kind"] = kind
            with self.assertRaisesRegex(SchemaV2Error, "OD-24"):
                validate_record(r)

    def test_synthetic_only(self):
        with self.assertRaises(SchemaV2Error):
            validate_record(rec(synthetic_only=False))

    def test_derived_needs_parent(self):
        r = rec()
        r["origin"]["kind"] = "translation"
        with self.assertRaisesRegex(SchemaV2Error, "parent_id"):
            validate_record(r)

    def test_insufficient_evidence_exclusive(self):
        r = rec()
        r["proposed_labels"]["indicators"] = ["insufficient_evidence", "artificial_urgency"]
        with self.assertRaisesRegex(SchemaV2Error, "exclusive"):
            validate_record(r)

    def test_gold_tiers_and_locked_test(self):
        with self.assertRaisesRegex(SchemaV2Error, "requires human gold"):
            validate_record(rec(tier="validation"))
        two = dict(annotations=[ann("A1"), ann("A2")], gold=labels() | {"decided_by": "agreement"},
                   review_status="double_reviewed")
        validate_record(rec(tier="validation", **two))
        with self.assertRaisesRegex(SchemaV2Error, "human-written"):
            validate_record(rec(tier="locked_test", **two))  # Claude draft can never be locked test
        r = rec(tier="locked_test", author={"type": "human", "id": "H1"}, **two)
        r["origin"]["kind"] = "human_written"
        validate_record(r)

    def test_agreement_must_be_real(self):
        with self.assertRaisesRegex(SchemaV2Error, "do not agree"):
            validate_record(rec(annotations=[ann("A1"), ann("A2", intent="other_unknown")],
                                gold=labels() | {"decided_by": "agreement"}, review_status="double_reviewed"))

    def test_synthetic_dev_cannot_claim_review(self):
        with self.assertRaises(SchemaV2Error):
            validate_record(rec(tier="synthetic_dev", annotations=[ann("A1")], gold=labels() | {"decided_by": "single"},
                                review_status="single_reviewed"))

    def test_lineage_must_follow_parent(self):
        p = rec(1)
        c = rec(2)
        c["origin"] |= {"kind": "paraphrase", "parent_id": "t-1"}
        validate_record(c)
        with self.assertRaisesRegex(SchemaV2Error, "lineage"):
            validate_file_level([p, c])
        c["groups"]["lineage_id"] = "lin-1"
        validate_file_level([p, c])

    def test_migrated_drafts_valid_and_unreviewed(self):
        from netra_gold.schema_v2 import load
        rows = load(ML / "gold/drafts/nfmd-v2-drafts.jsonl")
        self.assertEqual(len(rows), 318)
        self.assertTrue(all(r["gold"] is None and not r["annotations"] and r["proposed_labels"]["verified"] is False
                            for r in rows))


class ContextChecks(unittest.TestCase):
    def test_lookalike_and_verified(self):
        ctx = {"vendor": {"verified_domains": ["v.example"], "known_contact": "Asha Rao, +91-00000-00000"},
               "beneficiary_on_record": {"account_last4": "1111", "ifsc": "TEST0000001"},
               "proposed_beneficiary": {"account_last4": "2222", "ifsc": "TEST0000002"},
               "verification": {"callback_done": False}}
        out = context_checks.check({"from_name": "Asha Rao", "from_address": "a@v-india.example"}, ctx)
        self.assertEqual(out["unusual_sender_domain"], "present")
        self.assertEqual(out["unknown_beneficiary"], "present")
        self.assertEqual(out["unverified_payment_method_change"], "present")
        self.assertEqual(out["vendor_record_mismatch"], "absent")
        self.assertEqual(out["payment_behaviour_deviation"], "not_assessable")
        ctx["verification"]["callback_done"] = True
        out = context_checks.check({"from_name": "Asha Rao", "from_address": "a@v.example"}, ctx)
        self.assertEqual((out["unusual_sender_domain"], out["unverified_payment_method_change"]), ("absent", "absent"))

    def test_nothing_known_is_not_assessable(self):
        self.assertTrue(all(v == "not_assessable" for v in context_checks.check({"from_address": "x@y.example"}, {}).values()))


class Split(unittest.TestCase):
    def rows(self):
        rows = []
        for fam in range(6):
            for k in range(5):
                r = rec(fam * 10 + k)
                r["groups"]["template_id"] = f"tpl-{fam}"
                r["groups"]["vendor_key"] = f"vendor-{fam}"
                r["message"]["body"] = f"Family {fam} distinct text {'xyz' * fam} item {k} " + "abc" * (fam + k)
                rows.append(r)
        return rows

    def test_groups_never_cross(self):
        rows = self.rows()
        rep = split.assign(rows, ("template_id", "lineage_id", "vendor_key"), {"train": 0.67, "validation": 0.33}, None)
        self.assertEqual(rep["components"], 6)
        aud = split.audit(rows, rep["assignment"], ("template_id", "vendor_key"), None)
        self.assertFalse(aud["leakage_found"])

    def test_audit_detects_leak(self):
        rows = self.rows()
        fold = {r["id"]: "train" for r in rows}
        fold[rows[0]["id"]] = "validation"  # same template as rows[1..4]
        self.assertTrue(split.audit(rows, fold, ("template_id",), None)["leakage_found"])

    def test_near_duplicate_linking(self):
        a, b = rec(1), rec(2)
        a["message"]["body"] = b["message"]["body"] = "Kindly remit invoice 123 to our new bank account today."
        comps = split.components([a, b], ("lineage_id",), near_dup=0.8)
        self.assertEqual(len(comps), 1)


class Metrics(unittest.TestCase):
    def test_multiclass_known_values(self):
        y = ["a", "a", "b", "b"]
        p = ["a", "b", "b", "b"]
        rep = metrics.multiclass_report(y, p, ["a", "b", "c"])
        self.assertAlmostEqual(rep["macro_f1"], round((2 / 3 + 0.8) / 2, 4))
        self.assertIsNone(rep["macro_f1_ci95"])  # n < MIN_N
        self.assertEqual(rep["confusion_matrix"]["rows_true_cols_pred"][0], [1, 1, 0])

    def test_threshold_and_risk(self):
        y = np.array([0] * 50 + [1] * 50, bool)
        s = np.r_[np.linspace(0, 0.6, 50), np.linspace(0.4, 1, 50)]
        th = metrics.choose_threshold(y, s, max_legit_fpr=0.1)
        self.assertEqual(th["chosen_on"], "validation")
        self.assertLessEqual(th["validation_legit_fpr"], 0.1)
        rep = metrics.risk_report(y, s, th["threshold"], groups=np.arange(100) // 5)
        self.assertLessEqual(rep["legit_fpr"], 0.1)
        self.assertIsNotNone(rep["legit_fpr_ci95"])
        self.assertGreater(rep["auprc"], 0.8)

    def test_ece_perfect_calibration(self):
        self.assertAlmostEqual(metrics.ece(np.ones(10), np.ones(10)), 0.0)

    def test_group_bootstrap_requires_groups(self):
        self.assertIsNone(metrics.group_bootstrap_ci(lambda i: 1.0, 100, np.zeros(100)))


class Perturb(unittest.TestCase):
    def test_inherits_only_human_gold(self):
        p = rec(1)
        kid = perturb.derive(p, "homoglyph", 1)
        self.assertIsNone(kid["gold"])
        self.assertNotEqual(kid["message"]["body"], p["message"]["body"])
        validate_record(kid)
        g = rec(2, annotations=[ann("A1"), ann("A2")], gold=labels() | {"decided_by": "agreement"},
                review_status="double_reviewed")
        kid = perturb.derive(g, "zero_width", 1)
        self.assertEqual(kid["gold"]["decided_by"], "inherited_from_parent")
        validate_record(kid)
        validate_file_level([g, kid])
        self.assertEqual(kid["groups"]["lineage_id"], g["groups"]["lineage_id"])


class AnnotationIO(unittest.TestCase):
    def test_round_trip_agreement_adjudication(self):
        rows = [rec(i) for i in range(3)]
        with tempfile.TemporaryDirectory() as d:
            d = Path(d)
            n = aio.export(rows, d / "tasks.csv", "csv", False, None)
            self.assertEqual(n, 3)
            text = (d / "tasks.csv").read_text()
            self.assertNotIn("proposed", text)

            def fill(aid, intents):
                rd = list(csv.DictReader((d / "tasks.csv").read_text().splitlines()))
                for row, it in zip(rd, intents):
                    row |= {"intent": it, "indicators": "suspicious_payment_redirection", "case_assessment": "fraudulent",
                            "scenario": "payment_redirection", "context_sufficient": "yes"}
                    row |= {f"ctx:{a}": "not_assessable" for a in CONTEXT_ANOMALIES}
                out = d / f"{aid}.csv"
                with out.open("w", newline="") as f:
                    w = csv.DictWriter(f, fieldnames=rd[0].keys())
                    w.writeheader()
                    w.writerows(rd)
                return out

            same = ["supplier_bank_detail_change"] * 3
            aio.import_annotations(rows, aio.read_labels(fill("A1", same)), "A1", False)
            with self.assertRaises(SystemExit):
                aio.import_annotations(rows, aio.read_labels(fill("A1", same)), "A1", False)
            aio.import_annotations(rows, aio.read_labels(fill("A2", same[:2] + ["other_unknown"])), "A2", False)
            rep = aio.agree(rows, d / "dis.csv")
            self.assertEqual((rep["gold_by_agreement_now"], rep["disagreements"]), (2, 1))
            for r in rows:
                validate_record(r)
            with self.assertRaises(SystemExit):  # an original annotator may not adjudicate
                aio.adjudicate(rows, {"t-2": labels() | {"notes": ""}}, "A1")
            aio.adjudicate(rows, {"t-2": labels() | {"notes": ""}}, "A3")
            self.assertEqual(rows[2]["review_status"], "adjudicated")
            validate_file_level(rows)

    def test_kappa(self):
        self.assertEqual(aio.kappa(["a", "b", "a", "b"], ["a", "b", "a", "b"]), 1.0)
        self.assertEqual(aio.kappa(["a", "a", "b", "b"], ["a", "b", "a", "b"]), 0.0)

    def test_ui_embeds_taxonomy_and_never_uses_innerhtml(self):
        html = build()
        self.assertIn("executive_payment_instruction", html)
        self.assertNotIn("innerHTML", html)
        self.assertIn("connect-src 'none'", html)


if __name__ == "__main__":
    unittest.main()
