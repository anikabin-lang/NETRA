"""Deterministic label-preserving perturbations for the adversarial_challenge tier.

Character-level attacks that real fraudsters use to evade filters: homoglyph
substitution (Latin -> Cyrillic/Greek look-alikes), zero-width characters, spacing
and line-break noise, case noise, and digit spacing in account numbers. They do NOT
change meaning, so a parent's HUMAN gold may be inherited (`decided_by =
inherited_from_parent`); without parent gold, only proposed labels are copied.

Paraphrases and translations change wording and therefore are NOT generated here: they
must be written by humans or an LLM with origin.kind = paraphrase / translation, a
parent_id, and their own human review.

Usage: python -m netra_gold.perturb --in POOL.jsonl --out CHALLENGE.jsonl [--kinds homoglyph,zero_width,...]
"""

from __future__ import annotations

import argparse
import copy
import json
import random
import re
from datetime import datetime, timezone
from pathlib import Path

from .schema_v2 import validate_file_level, validate_record

HOMOGLYPHS = {"a": "а", "e": "е", "o": "о", "p": "р", "c": "с", "x": "х", "i": "і", "y": "у",
              "A": "А", "B": "В", "E": "Е", "K": "К", "M": "М", "H": "Н", "O": "О", "P": "Р", "C": "С", "T": "Т"}
ZW = ("​", "‌", "‍", "⁠")


def homoglyph(t: str, rng: random.Random, rate: float = 0.15) -> str:
    return "".join(HOMOGLYPHS[ch] if ch in HOMOGLYPHS and rng.random() < rate else ch for ch in t)


def zero_width(t: str, rng: random.Random, rate: float = 0.1) -> str:
    return "".join(ch + (rng.choice(ZW) if ch.isalpha() and rng.random() < rate else "") for ch in t)


def spacing(t: str, rng: random.Random) -> str:
    return re.sub(r" ", lambda m: rng.choice(["  ", " ", "\n", " \t"]) if rng.random() < 0.2 else " ", t)


def case_noise(t: str, rng: random.Random) -> str:
    return "".join(ch.upper() if ch.islower() and rng.random() < 0.2 else ch for ch in t)


def digit_spacing(t: str, rng: random.Random) -> str:
    return re.sub(r"\d{6,}", lambda m: " ".join(m.group(0)[i:i + rng.choice([2, 3, 4])] for i in range(0, len(m.group(0)), 3)), t)


KINDS = {"homoglyph": homoglyph, "zero_width": zero_width, "spacing": spacing, "case_noise": case_noise,
         "digit_spacing": digit_spacing}


def derive(parent: dict, kind: str, seed: int) -> dict:
    rng = random.Random(f"{parent['id']}:{kind}:{seed}")
    r = copy.deepcopy(parent)
    r["id"] = f"{parent['id']}~{kind}"
    r["tier"] = "adversarial_challenge"
    for k in ("subject", "body"):
        if r["message"].get(k):
            r["message"][k] = KINDS[kind](r["message"][k], rng)
    r["origin"] = {"kind": "perturbation", "perturbation": kind, "parent_id": parent["id"], "seed": seed,
                   "source": "netra_gold.perturb", "licence": parent["origin"]["licence"], "licence_verified": None,
                   "created_at": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")}
    r["author"] = {"type": "synthetic_generator", "id": "netra_gold.perturb"}
    r["annotations"] = []
    pg = parent.get("gold")
    human_gold = pg is not None and pg["decided_by"] != "inherited_from_parent"
    r["gold"] = ({k: pg[k] for k in ("intent", "indicators", "context_anomalies", "case_assessment", "scenario")}
                 | {"decided_by": "inherited_from_parent"}) if human_gold else None
    r["review_status"] = "draft"
    if parent.get("proposed_labels"):
        r["proposed_labels"] = parent["proposed_labels"] | {"source": "inherited_from_parent_proposal"}
    return r


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--in", dest="inp", type=Path, required=True)
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--kinds", default=",".join(KINDS))
    ap.add_argument("--seed", type=int, default=29)
    ap.add_argument("--include-parents", action="store_true", help="write parents too (needed for file-level checks)")
    a = ap.parse_args()
    if "/blind/" in str(a.inp.resolve()):
        raise SystemExit("never derive from blind records")
    if a.out.exists():
        raise SystemExit(f"refusing to overwrite {a.out}")
    parents = [json.loads(l) for l in a.inp.read_text(encoding="utf-8").splitlines() if l.strip()]
    kids = [derive(p, k, a.seed) for p in parents for k in a.kinds.split(",")]
    rows = (parents if a.include_parents else []) + kids
    for r in rows:
        validate_record(r)
    validate_file_level(parents + kids)
    a.out.write_text("".join(json.dumps(r, ensure_ascii=False) + "\n" for r in rows), encoding="utf-8")
    print(json.dumps({"parents": len(parents), "variants": len(kids), "kinds": a.kinds.split(","),
                      "with_inherited_human_gold": sum(r["gold"] is not None for r in kids)}))


if __name__ == "__main__":
    main()
