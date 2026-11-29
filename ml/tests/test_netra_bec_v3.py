"""Tests for the NETRA-BEC 0.3 data pipeline, preprocessing, masked multi-task loss and inference."""

from __future__ import annotations

import json
import unittest
from collections import Counter, defaultdict
from pathlib import Path

import torch

from netra_bec.v3 import augment
from netra_bec.v3.model import HEAD_SIZES, NetraBec
from netra_bec.v3.text import mask_address, message_view, normalise, phishing_view
from netra_bec.v3.train import loss_fn
from netra_gold.schema_v2 import INDICATORS, INTENTS

ML = Path(__file__).resolve().parents[1]
DATA = ML / "data/netra-bec-v3"
BUNDLE = ML / "artifacts/netra-bec-0.3.2"


def read(p: Path):
    return [json.loads(l) for l in p.read_text(encoding="utf-8").split("\n") if l.strip()]


class Preprocessing(unittest.TestCase):
    def test_masks_identifiers_like_the_public_corpus(self):
        t = normalise("Pay Rs. 2,45,000 to A/c 123456789012 IFSC TEST0123456 via https://x.example/a or mail a@b.example")
        for raw in ("2,45,000", "123456789012", "TEST0123456", "https://", "a@b.example"):
            self.assertNotIn(raw, t)
        self.assertIn("[FINANCIAL_INFO]", t)
        self.assertIn("[URL]", t)
        self.assertIn("[EMAIL_ADDRESS]", t)

    def test_zero_width_and_width_normalisation(self):
        self.assertEqual(normalise("pa​y‍ now"), "pay now")
        self.assertEqual(normalise("ＰＡＹ"), "PAY")

    def test_views(self):
        self.assertEqual(mask_address("Rohit@Vendor.Example"), "[USERNAME]@vendor.example")
        v = message_view("Rohit", "r@v.example", "x@free.example", "S", "B")
        self.assertTrue(v.startswith("From: Rohit <[USERNAME]@v.example> | Reply-To: <[USERNAME]@free.example>"))
        self.assertNotIn("From:", phishing_view("S", "B"))  # Task A never sees headers


class Augmentation(unittest.TestCase):
    def test_deterministic_and_family_split(self):
        a, b = augment.generate(), augment.generate()
        self.assertEqual(a, b)
        fam_split = defaultdict(set)
        for r in a:
            fam_split[r["family"]].add(r["split"])
            self.assertEqual(r["origin"]["label_source"], "generator_spec")
            self.assertFalse(r["origin"]["human_reviewed"])
            self.assertFalse(r["origin"]["authentic"])
            self.assertIn(r["intent"], INTENTS)
            self.assertTrue(set(r["indicators"]) <= set(INDICATORS))
            if "insufficient_evidence" in r["indicators"]:
                self.assertEqual(r["indicators"], ["insufficient_evidence"])
        self.assertTrue(all(len(s) == 1 for s in fam_split.values()), "a family must stay in one split")
        train_intents = {r["intent"] for r in a if r["split"] == "train"}
        for intent in ("payment_approval_request", "urgent_payment_request", "link_attachment_interaction", "other_unknown"):
            self.assertIn(intent, train_intents)
        self.assertLess(len(a), 400, "only enough data to close demonstrated gaps")

    def test_vendor_pool_disjoint_from_drafts(self):
        drafts = (ML / "gold/drafts/nfmd-v2-drafts.jsonl").read_text(encoding="utf-8")
        for v in augment.VENDORS:
            self.assertNotIn(v, drafts)


@unittest.skipUnless((DATA / "phishing/manifest.json").exists(), "MeAJOR not prepared locally")
class PublicSplits(unittest.TestCase):
    def test_no_group_or_text_crosses_splits_and_trec7_is_held_out(self):
        m = json.loads((DATA / "phishing/manifest.json").read_text())
        self.assertEqual(m["leakage"], {"groups_in_multiple_splits": 0, "text_hashes_in_multiple_splits": 0})
        self.assertEqual(m["dataset"]["licence"], "CC-BY-4.0")
        self.assertEqual(set(m["splits"]["test_heldout_source"]["source"]), {"trec7"})
        for s in ("train", "validation", "test_in_source"):
            self.assertNotIn("trec7", m["splits"][s]["source"])
        groups = defaultdict(set)
        for s in ("train", "validation", "test_in_source"):
            for r in read(DATA / f"phishing/{s}.jsonl")[:5000]:
                groups[r["group"]].add(s)
        self.assertTrue(all(len(v) == 1 for v in groups.values()))


@unittest.skipUnless((DATA / "intent/manifest.json").exists(), "intent data not prepared locally")
class IntentData(unittest.TestCase):
    def test_composition_and_isolation(self):
        m = json.loads((DATA / "intent/manifest.json").read_text())
        self.assertEqual(m["human_reviewed_records"], 0)
        self.assertEqual(m["checks"]["label_preservation_problems"], 0)
        self.assertEqual(m["checks"]["identical_text_label_conflicts"], 0)
        calib = set(json.loads((ML / "calibration/calib-01/MANIFEST.json").read_text())["ids"])
        train_ids = {r["id"] for r in read(DATA / "intent/train.jsonl")}
        self.assertFalse(calib & train_ids, "calibration drafts must never be trained on")
        fams = {s: {r["family"] for r in read(DATA / f"intent/{s}.jsonl")} for s in ("train", "validation", "test_generated")}
        self.assertFalse(fams["train"] & fams["test_generated"])
        self.assertFalse(fams["validation"] & fams["test_generated"])
        self.assertEqual(set(Counter(r["intent"] for r in read(DATA / "intent/train.jsonl"))), set(INTENTS))


class MaskedLoss(unittest.TestCase):
    def test_tasks_without_labels_do_not_contribute(self):
        from transformers import BertConfig, BertModel
        torch.manual_seed(0)
        enc = BertModel(BertConfig(vocab_size=50, hidden_size=16, num_hidden_layers=1, num_attention_heads=2, intermediate_size=32),
                        add_pooling_layer=False)
        model = NetraBec(enc, 16, ["phishing", "intent", "indicators"])
        ids = torch.randint(0, 50, (2, 6))
        out = model(input_ids=ids, attention_mask=torch.ones_like(ids))
        self.assertEqual({k: v.shape[-1] for k, v in out.items()}, HEAD_SIZES)
        cfg = {"loss_weights": {}}
        lab = {"phishing": (torch.tensor([True, False]), torch.tensor([1, 0])),
               "intent": (torch.tensor([False, True]), torch.tensor([0, 3])),
               "indicators": (torch.tensor([False, True]), torch.zeros(2, len(INDICATORS)))}
        total, parts = loss_fn(out, lab, cfg, None)
        self.assertEqual(set(parts), {"phishing", "intent", "indicators"})
        # changing the (masked-out) intent target of example 0 must not change the loss
        lab["intent"] = (torch.tensor([False, True]), torch.tensor([7, 3]))
        total2, _ = loss_fn(out, lab, cfg, None)
        self.assertAlmostEqual(float(total), float(total2), places=6)
        only_phish = {"phishing": lab["phishing"], "intent": (torch.tensor([False, False]), torch.tensor([0, 0])),
                      "indicators": (torch.tensor([False, False]), torch.zeros(2, len(INDICATORS)))}
        _, parts = loss_fn(out, only_phish, cfg, None)
        self.assertEqual(set(parts), {"phishing"})


@unittest.skipUnless((BUNDLE / "manifest.json").exists(), "model bundle not exported locally")
class BundleInference(unittest.TestCase):
    def test_bundle_integrity_and_real_inference(self):
        import hashlib
        for line in (BUNDLE / "SHA256SUMS").read_text().splitlines():
            digest, name = line.split("  ", 1)
            if name in ("manifest.json", "labels.json", "thresholds.json"):
                self.assertEqual(hashlib.sha256((BUNDLE / name).read_bytes()).hexdigest(), digest)
        from netra_bec.v3.infer import Predictor
        p = Predictor(BUNDLE)
        out = p.predict({"body": "Please transfer the pending amount to our new account today.", "subject": "Bank change"})
        self.assertFalse(out["authoritative"])
        self.assertIn(out["intent"]["label"], INTENTS)
        self.assertTrue(0.0 <= out["phishing"]["score"] <= 1.0)


if __name__ == "__main__":
    unittest.main()
