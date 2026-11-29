"""Paired comparison of two evaluate_vision.py reports on the same images.

Usage: python compare_vision.py base.json adapter.json --out comparison.json

Per field: correct / missing (null or absent) / format_variant (right value after
normalising case, spaces and labels such as "IFSC") / wrong_value (misread or
hallucinated). Paired significance: exact two-sided McNemar test on all-fields
correctness and on each field.
"""

from __future__ import annotations

import argparse
import json
import re
from math import comb
from pathlib import Path

FIELDS = ("document_type", "bank_account", "ifsc", "requests_bank_change")


def parse(raw: str) -> dict | None:
    m = re.search(r"\{.*\}", raw, re.S)
    if not m:
        return None
    try:
        v = json.loads(m.group(0))
        return v if isinstance(v, dict) else None
    except json.JSONDecodeError:
        return None


def norm(v) -> str:
    s = str(v).strip().lower()
    s = re.sub(r"^(ifsc|a/c|ac|account)\s*[:#-]?\s*", "", s)
    return re.sub(r"[\s\-/]", "", s)


def classify(pred: dict | None, field: str, gold) -> str:
    if pred is None or field not in pred or pred[field] in (None, "", "null"):
        return "missing"
    p = pred[field]
    if str(p).strip().lower() == str(gold).strip().lower():
        return "correct"
    if norm(p) == norm(gold):
        return "format_variant"
    return "wrong_value"


def mcnemar(b: int, c: int) -> float:
    """Exact two-sided McNemar p-value for b (A right, B wrong) vs c (A wrong, B right)."""
    n = b + c
    if n == 0:
        return 1.0
    k = min(b, c)
    p = sum(comb(n, i) for i in range(k + 1)) / 2**n
    return round(min(1.0, 2 * p), 4)


def outcomes(report: dict) -> list[dict]:
    rows = []
    for o in report["outputs"]:
        pred = parse(o["raw"])
        rows.append({"image": o["image"], "valid_json": pred is not None,
                     **{f: classify(pred, f, o["gold"][f]) for f in FIELDS}})
    return rows


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("base", type=Path)
    ap.add_argument("adapter", type=Path)
    ap.add_argument("--out", type=Path, required=True)
    a = ap.parse_args()
    A, B = json.loads(a.base.read_text()), json.loads(a.adapter.read_text())
    ra, rb = outcomes(A), outcomes(B)
    assert [r["image"] for r in ra] == [r["image"] for r in rb], "reports must cover the same images in order"
    n = len(ra)
    summary = {"n_images": n, "fields": {}, "all_fields": {}}
    for label, rows in (("base", ra), ("adapter", rb)):
        summary[label] = {
            "json_valid_rate": round(sum(r["valid_json"] for r in rows) / n, 3),
            "all_fields_correct_rate": round(sum(all(r[f] == "correct" for f in FIELDS) for r in rows) / n, 3),
            "errors": {f: {k: sum(r[f] == k for r in rows) for k in ("missing", "format_variant", "wrong_value")} for f in FIELDS},
            "field_exact_match": {f: round(sum(r[f] == "correct" for r in rows) / n, 3) for f in FIELDS},
        }
    for f in list(FIELDS) + ["all_fields"]:
        ok_a = [all(r[x] == "correct" for x in FIELDS) if f == "all_fields" else r[f] == "correct" for r in ra]
        ok_b = [all(r[x] == "correct" for x in FIELDS) if f == "all_fields" else r[f] == "correct" for r in rb]
        b = sum(x and not y for x, y in zip(ok_a, ok_b))
        c = sum(y and not x for x, y in zip(ok_a, ok_b))
        summary["fields" if f != "all_fields" else "all_fields"][f] = {"base_only_correct": b, "adapter_only_correct": c, "mcnemar_p": mcnemar(b, c)}
    summary["wrong_value_examples"] = {
        label: [{"image": o["image"], "field": f, "gold": o["gold"][f], "pred": (parse(o["raw"]) or {}).get(f)}
                for o, r in zip(rep["outputs"], rows) for f in FIELDS if r[f] == "wrong_value"][:12]
        for label, rep, rows in (("base", A, ra), ("adapter", B, rb))
    }
    summary["peak_memory_gb"] = {"base": A.get("peak_memory_gb"), "adapter": B.get("peak_memory_gb")}
    summary["seconds_for_all_images"] = {"base": A.get("seconds"), "adapter": B.get("seconds")}
    a.out.parent.mkdir(parents=True, exist_ok=True)
    a.out.write_text(json.dumps(summary, indent=2) + "\n")
    print(json.dumps({k: v for k, v in summary.items() if k != "wrong_value_examples"}, indent=2))


if __name__ == "__main__":
    main()
