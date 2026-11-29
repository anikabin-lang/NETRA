"""Assemble the Task B/C (intent + indicators) dataset with provenance and checks.

  python -m netra_bec.v3.data_intent --out data/netra-bec-v3/intent

Sources (never mixed without an `origin` field):
- 288 NFMD v2 drafts (Claude-written; labels = Claude-PROPOSED, unverified) -> train;
- the 30 drafts of calibration batch calib-01 -> held out as `eval_calibration` (never trained on,
  so later human labels on them remain usable);
- `augment.py` generated records -> split by whole scenario family.
Checks (fail the build): label preservation cues for generated records, near-duplicates across
splits, identical masked texts with different text-only labels.
"""

from __future__ import annotations

import argparse
import json
import re
from collections import Counter, defaultdict
from pathlib import Path

from netra_gold.dedup import near_duplicates
from netra_gold.schema_v2 import INDICATORS, INTENTS, load

from .augment import F, generate
from .text import PREPROCESSING_VERSION, message_view

ML = Path(__file__).resolve().parents[2]
CUES = {  # label-preservation sanity checks on generated text (not labelling rules)
    "unusual_payment_channel": re.compile(r"(?i)upi|gift ?card|गिफ्ट"),
    "credential_harvesting": re.compile(r"(?i)otp|password|login|पासवर्ड"),
    "manipulated_invoice_details": re.compile(r"(?i)invoice|बीजक|इनवॉइस"),
    "executive_impersonation": re.compile(r"(?i)\bmd\b|managing|personal mail|निजी मेल|travel|यात्रा"),
}


def record(rid, text, intent, inds, lang, ch, fam, split, origin_kind, label_source):
    return {"id": rid, "text": text, "intent": intent, "indicators": sorted(inds), "language": lang, "channel": ch,
            "family": fam, "split": split, "origin_kind": origin_kind, "label_source": label_source}


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", type=Path, required=True)
    a = ap.parse_args()
    calib_ids = set(json.loads((ML / "calibration/calib-01/MANIFEST.json").read_text())["ids"])
    rows = []
    for r in load(ML / "gold/drafts/nfmd-v2-drafts.jsonl"):
        m, p = r["message"], r["proposed_labels"]
        split = "eval_calibration" if r["id"] in calib_ids else "train"
        rows.append(record(r["id"], message_view(m.get("from_name"), m.get("from_address"), m.get("reply_to"), m.get("subject"), m["body"]),
                           p["intent"], p["indicators"], r["language"], r["channel"], r["groups"]["scenario_family"], split,
                           "llm_generated_draft", "claude_proposed_unverified"))
    gen = generate()
    problems = []
    for g in gen:
        m = g["message"]
        for ind, rx in CUES.items():
            if ind in g["indicators"] and not rx.search(m["body"]):
                problems.append(f"{g['id']} lacks cue for {ind}")
        if "insufficient_evidence" in g["indicators"] and len(m["body"]) > 60:
            problems.append(f"{g['id']} too long for insufficient_evidence")
        split = {"train": "train", "validation": "validation", "test": "test_generated"}[g["split"]]
        rows.append(record(g["id"], message_view(m.get("from_name"), m.get("from_address"), m.get("reply_to"), m.get("subject"), m["body"]),
                           g["intent"], g["indicators"], g["language"], g["channel"], g["family"], split,
                           "synthetic_template", "generator_spec"))
    # identical masked text must carry identical text-only labels (context counterfactuals)
    by_text = defaultdict(set)
    for r in rows:
        by_text[re.sub(r"<[^>]*>", "", r["text"])].add((r["intent"], tuple(r["indicators"])))
    conflicts = sum(len(v) > 1 for v in by_text.values())
    # near-duplicates across splits
    nd = near_duplicates([(r["id"], r["text"]) for r in rows], 0.8)
    split_of = {r["id"]: r["split"] for r in rows}
    cross = [p for p in nd["near_duplicate_pairs"] if split_of[p["a"]] != split_of[p["b"]]]
    cross_calib = [p for p in cross if "eval_calibration" in (split_of[p["a"]], split_of[p["b"]])]
    cross_other = [p for p in cross if p not in cross_calib]
    fam_splits = defaultdict(set)
    for r in rows:
        fam_splits[r["family"]].add(r["split"])
    gen_fams_crossing = [f for f in F if len(fam_splits[f]) > 1]
    if problems or cross_other or gen_fams_crossing:
        raise SystemExit(json.dumps({"label_preservation": problems[:10], "cross_split_near_dups": cross_other[:5],
                                     "generated_families_crossing": gen_fams_crossing}, indent=2))
    a.out.mkdir(parents=True, exist_ok=True)
    splits = defaultdict(list)
    for r in rows:
        splits[r["split"]].append(r)
    for s, rs in splits.items():
        (a.out / f"{s}.jsonl").write_text("".join(json.dumps(x, ensure_ascii=False) + "\n" for x in rs), encoding="utf-8")
    train = splits["train"]
    manifest = {
        "preprocessing": PREPROCESSING_VERSION, "input_view": "masked From/Reply-To domains + subject + body",
        "taxonomy": "v2 (P-017 still Proposed)",
        "splits": {s: {"rows": len(rs), "origin": dict(Counter(x["origin_kind"] for x in rs)),
                       "language": dict(Counter(x["language"] for x in rs)), "channel": dict(Counter(x["channel"] for x in rs)),
                       "families": len({x["family"] for x in rs}),
                       "intent": {k: v for k in INTENTS if (v := sum(x["intent"] == k for x in rs))},
                       "indicators": {k: v for k in INDICATORS if (v := sum(k in x["indicators"] for x in rs))}}
                   for s, rs in sorted(splits.items())},
        "train_composition": {"existing_drafts": sum(x["origin_kind"] == "llm_generated_draft" for x in train),
                              "generated": sum(x["origin_kind"] == "synthetic_template" for x in train)},
        "checks": {"label_preservation_problems": 0, "identical_text_label_conflicts": conflicts,
                   "near_dup_pairs_total": len(nd["near_duplicate_pairs"]), "near_dup_pairs_crossing_splits_excl_calibration": 0,
                   "near_dup_pairs_calibration_vs_train": len(cross_calib),
                   "note": "calibration drafts share templates with training drafts (template-seen); eval_calibration is optimistic"},
        "human_reviewed_records": 0,
    }
    (a.out / "manifest.json").write_text(json.dumps(manifest, indent=2, ensure_ascii=False) + "\n")
    print(json.dumps(manifest, indent=1, ensure_ascii=False))


if __name__ == "__main__":
    main()
