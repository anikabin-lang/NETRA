"""Calibration workflow tests. All submissions here are TEST fixtures written by the test, in temp dirs."""

from __future__ import annotations

import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

from netra_gold import calibration as cal
from netra_gold.schema_v2 import CONTEXT_ANOMALIES, INTENTS, SchemaV2Error, load, validate_record

ML = Path(__file__).resolve().parents[1]
DRAFTS = ML / "gold/drafts/nfmd-v2-drafts.jsonl"


def run(*args):
    return subprocess.run([sys.executable, "-m", "netra_gold.calibration", *args], cwd=ML, capture_output=True, text=True, check=True)


def lab(k: int, flip=False) -> dict:
    return {"intent": INTENTS[(k + flip) % len(INTENTS)], "indicators": [],
            "context_anomalies": {a: "not_assessable" for a in CONTEXT_ANOMALIES},
            "case_assessment": "insufficient_context", "scenario": "insufficient_context", "context_sufficient": False,
            "notes": "TEST", "unclear_flag": False, "unclear_note": ""}


class Calibration(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.tmp = tempfile.TemporaryDirectory()
        cls.base = Path(cls.tmp.name)

    @classmethod
    def tearDownClass(cls):
        cls.tmp.cleanup()

    def batch(self, name: str) -> Path:
        b = self.base / name
        run("select", "--drafts", str(DRAFTS), "--batch-dir", str(b))
        run("packets", "--batch-dir", str(b))
        return b

    def submission(self, b: Path, who: str, flip_every=0, drop=0, extra=None) -> Path:
        m = cal.manifest(b)
        tasks = [json.loads(l) for l in (b / "packets" / (who if who in m["reviewers"] else m["adjudicator"]) / "tasks.jsonl").read_text().splitlines()]
        pid = m["packets"][who]["packet_id"] if who in m["packets"] else m["adjudication_packet"]["packet_id"]
        rank = {i: k for k, i in enumerate(sorted(t["id"] for t in tasks))}  # label by record, not by position
        rows = [{"id": t["id"], "annotator_id": who, "packet_id": pid,
                 **lab(rank[t["id"]], bool(flip_every) and rank[t["id"]] % flip_every == 0)} for t in tasks][: len(tasks) - drop]
        if extra:
            rows.append(extra)
        p = self.base / f"{b.name}-{who}.jsonl"
        p.write_text("".join(json.dumps(r) + "\n" for r in rows))
        return p

    def test_selection_is_diverse_and_deterministic(self):
        rows = load(DRAFTS)
        a, b = cal.select(rows), cal.select(rows)
        self.assertEqual([r["id"] for r in a], [r["id"] for r in b])
        self.assertEqual(len(a), 30)
        cov = cal.coverage(a)
        self.assertEqual(len(cov["scenario_family"]), 16)
        self.assertEqual(set(cov["language"]), {"en", "hi-Latn", "hi"})
        self.assertLessEqual(max(cov["scenario_family"].values()), 2)

    def test_packets_hide_labels_and_ids(self):
        b = self.batch("p")
        m = cal.manifest(b)
        orders = []
        for rv in m["reviewers"]:
            d = b / "packets" / rv
            for f in d.iterdir():
                t = f.read_text()
                for bad in ("proposed_labels", "suggested_labels", "scenario_family", "BANKCHG", "nfmd-v2-0", '"gold"'):
                    self.assertNotIn(bad, t, f"{bad} in {f}")
            orders.append([json.loads(l)["id"] for l in (d / "tasks.jsonl").read_text().splitlines()])
        self.assertEqual(set(orders[0]), set(orders[1]))
        self.assertNotEqual(orders[0], orders[1])  # independent orders
        with self.assertRaises(SystemExit):
            cal.build_packets(b)  # built once

    def test_import_is_strict(self):
        b = self.batch("i")
        for kw, msg in ((dict(drop=3), "incomplete"),
                        (dict(extra={"id": "CALIB-01-ffffffff", "annotator_id": "REVIEWER_01", **lab(0)}), "not in this packet")):
            with self.assertRaises(SystemExit) as e:
                cal.import_submission(b, "REVIEWER_01", self.submission(b, "REVIEWER_01", **kw))
            self.assertIn(msg, str(e.exception))
        p = self.submission(b, "REVIEWER_01")
        lines = p.read_text().splitlines()
        p.write_text("\n".join(lines + [lines[0]]) + "\n")
        with self.assertRaisesRegex(SystemExit, "duplicate records"):
            cal.import_submission(b, "REVIEWER_01", p)
        bad = json.loads(lines[0]) | {"unclear_flag": True, "unclear_note": ""}
        p.write_text("\n".join([json.dumps(bad)] + lines[1:]) + "\n")
        with self.assertRaisesRegex(SystemExit, "unclear_note"):
            cal.import_submission(b, "REVIEWER_01", p)
        with self.assertRaisesRegex(SystemExit, "not REVIEWER_02"):
            cal.import_submission(b, "REVIEWER_02", self.submission(b, "REVIEWER_01"))
        with self.assertRaisesRegex(SystemExit, "not a registered reviewer"):
            cal.import_submission(b, "REVIEWER_09", self.submission(b, "REVIEWER_01"))
        self.assertTrue(all(not r["annotations"] for r in load(b / "pool.jsonl")))  # nothing half-imported

    def test_full_cycle_preserves_annotations(self):
        b = self.batch("f")
        self.assertIn("NOT COMPUTED", json.dumps(cal.quality_report(b)))
        cal.import_submission(b, "REVIEWER_01", self.submission(b, "REVIEWER_01"))
        with self.assertRaisesRegex(SystemExit, "both independent reviews"):
            cal.build_adjudication_packet(b)
        with self.assertRaisesRegex(SystemExit, "already submitted"):
            cal.import_submission(b, "REVIEWER_01", self.submission(b, "REVIEWER_01"))
        self.assertIn("NOT COMPUTED", json.dumps(cal.quality_report(b)))
        cal.import_submission(b, "REVIEWER_02", self.submission(b, "REVIEWER_02", flip_every=3))
        before = {r["id"]: r["annotations"] for r in load(b / "pool.jsonl")}
        res = cal.build_adjudication_packet(b)
        self.assertEqual(res["disagreements"], 10)
        self.assertEqual(res["gold_by_agreement"], 20)
        adj_tasks = [json.loads(l) for l in (b / "packets/ADJUDICATOR_01/tasks.jsonl").read_text().splitlines()]
        self.assertTrue(all([x["label"] for x in t["reviews"]] == ["Review A", "Review B"] for t in adj_tasks))
        self.assertNotIn("REVIEWER_0", json.dumps(adj_tasks))
        cal.adjudicate(b, "ADJUDICATOR_01", self.submission(b, "ADJUDICATOR_01"))
        rows = load(b / "pool.jsonl")
        self.assertEqual({r["id"]: r["annotations"] for r in rows}, before)
        self.assertEqual(sum(r["gold"]["decided_by"] == "adjudication" for r in rows), 10)
        self.assertTrue(all(r["adjudication_detail"]["disagreed_heads"] == ["intent"] for r in rows if "adjudication_detail" in r))
        rep = cal.quality_report(b)
        self.assertEqual(rep["single_label_heads"]["intent"]["disagreements"], 10)
        self.assertIsNone(rep["single_label_heads"]["case_assessment"]["cohen_kappa"])  # constant -> undefined, explained
        self.assertIn("kappa_note", rep["single_label_heads"]["case_assessment"])
        self.assertEqual(rep["adjudication"]["adjudicated"], 10)
        ops = [json.loads(l)["op"] for l in (b / "AUDIT_LOG.jsonl").read_text().splitlines()]
        self.assertEqual(ops, ["select", "packets", "import_review", "import_review", "adjudication_packet", "import_adjudication"])

    def test_schema_ids_and_adjudicator_independence(self):
        r = load(DRAFTS)[0]
        ann = {"annotator_id": "REVIEWER_01", **lab(0)}
        validate_record(r | {"annotations": [ann], "review_status": "in_annotation"})
        with self.assertRaises(SchemaV2Error):
            validate_record(r | {"annotations": [ann | {"annotator_id": "Jane Doe"}], "review_status": "in_annotation"})
        two = [ann, ann | {"annotator_id": "REVIEWER_02", "intent": INTENTS[1]}]
        gold = {k: ann[k] for k in ("intent", "indicators", "context_anomalies", "case_assessment", "scenario")}
        with self.assertRaisesRegex(SchemaV2Error, "must not be one of the annotators"):
            validate_record(r | {"annotations": two, "review_status": "adjudicated",
                                 "gold": gold | {"decided_by": "adjudication", "adjudicator_id": "REVIEWER_01"}})


if __name__ == "__main__":
    unittest.main()
