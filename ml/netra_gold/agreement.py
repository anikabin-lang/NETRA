"""Inter-annotator agreement, gold finalisation and adjudication for NFMD Gold v1.

Usage:
    python -m netra_gold.agreement report   --file F.jsonl [--out report.json]
    python -m netra_gold.agreement finalise --file F.jsonl          # gold where 2 annotators fully agree
    python -m netra_gold.agreement single   --file F.jsonl          # gold from a single annotation (records the limitation)
    python -m netra_gold.agreement adjudicate --file F.jsonl --adjudicator A3   # interactive, for disagreements

Procedure (ml/gold/ANNOTATION_GUIDELINES.md §6):
1. Two annotators label independently (suggestions hidden).
2. `report` computes Cohen's kappa per label head and lists disagreements.
3. `finalise` sets gold (decided_by=agreement) only where both annotators agree on every head.
4. A third person (adjudicator, not one of the two annotators) resolves the rest with `adjudicate`,
   seeing both annotations and notes; the decision is recorded with decided_by=adjudication.
5. `single` is allowed for train/validation when only one reviewer exists; it is recorded as
   decided_by=single (and for blind_test additionally requires single_reviewer_limitation=true).
"""

from __future__ import annotations

import argparse
import json
from collections import Counter
from pathlib import Path

from .labels import CASE_ASSESSMENTS, INDICATORS, INTENTS, SCENARIO_CATEGORIES
from .schema import ANNOTATOR_ID, load, same_labels, validate_record


def cohen_kappa(a: list[str], b: list[str]) -> float | None:
    n = len(a)
    if n == 0:
        return None
    po = sum(x == y for x, y in zip(a, b)) / n
    ca, cb = Counter(a), Counter(b)
    pe = sum(ca[k] * cb[k] for k in set(ca) | set(cb)) / (n * n)
    return round((po - pe) / (1 - pe), 4) if pe < 1 else 1.0


def pairs(rows: list[dict]) -> list[tuple[dict, dict, dict]]:
    return [(r, r["annotations"][0], r["annotations"][1]) for r in rows if len(r["annotations"]) >= 2]


def report(rows: list[dict]) -> dict:
    ps = pairs(rows)
    out = {"records": len(rows), "double_annotated": len(ps), "kappa": {}, "indicator_kappa": {}, "disagreements": []}
    for head in ("intent", "case_assessment", "scenario_category"):
        out["kappa"][head] = cohen_kappa([x[head] for _, x, _ in ps], [y[head] for _, _, y in ps])
    for ind in INDICATORS:
        out["indicator_kappa"][ind] = cohen_kappa([str(ind in x["indicators"]) for _, x, _ in ps],
                                                  [str(ind in y["indicators"]) for _, _, y in ps])
    for r, x, y in ps:
        if not same_labels(x, y):
            diff = {h: (x[h], y[h]) for h in ("intent", "case_assessment", "scenario_category") if x[h] != y[h]}
            if sorted(x["indicators"]) != sorted(y["indicators"]):
                diff["indicators"] = (x["indicators"], y["indicators"])
            out["disagreements"].append({"id": r["id"], "diff": diff})
    out["full_agreement_rate"] = round(1 - len(out["disagreements"]) / len(ps), 4) if ps else None
    return out


def save(path: Path, rows: list[dict]) -> None:
    for r in rows:
        validate_record(r)
    path.write_text("\n".join(json.dumps(r, ensure_ascii=False) for r in rows) + "\n", encoding="utf-8")


def gold_from(ann: dict, decided_by: str, adjudicator: str | None = None) -> dict:
    g = {k: ann[k] for k in ("intent", "indicators", "case_assessment", "scenario_category")}
    g["decided_by"] = decided_by
    if adjudicator:
        g["adjudicator_id"] = adjudicator
    return g


def pick(prompt, options):
    for i, o in enumerate(options, 1):
        print(f"   {i}. {o}")
    while True:
        raw = input(f"{prompt}: ").strip()
        if raw.isdigit() and 1 <= int(raw) <= len(options):
            return options[int(raw) - 1]


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("command", choices=["report", "finalise", "single", "adjudicate"])
    ap.add_argument("--file", type=Path, required=True)
    ap.add_argument("--out", type=Path)
    ap.add_argument("--adjudicator")
    a = ap.parse_args()
    rows = load(a.file)
    if a.command == "report":
        rep = report(rows)
        text = json.dumps(rep, indent=2, ensure_ascii=False)
        if a.out:
            a.out.write_text(text + "\n")
        print(text)
    elif a.command == "finalise":
        n = 0
        for r, x, y in pairs(rows):
            if r["gold"] is None and same_labels(x, y):
                r["gold"], r["review_status"] = gold_from(x, "agreement"), "double_reviewed"
                n += 1
        save(a.file, rows)
        print(f"finalised {n} record(s) by agreement")
    elif a.command == "single":
        n = 0
        for r in rows:
            if r["gold"] is None and len(r["annotations"]) == 1:
                r["gold"], r["review_status"] = gold_from(r["annotations"][0], "single"), "single_reviewed"
                n += 1
        save(a.file, rows)
        print(f"set gold from a single reviewer for {n} record(s) (limitation recorded as decided_by=single)")
    else:
        if not a.adjudicator or not ANNOTATOR_ID.match(a.adjudicator):
            raise SystemExit("--adjudicator must be a pseudonymous ID like A3")
        for r, x, y in pairs(rows):
            if r["gold"] is not None or same_labels(x, y):
                continue
            if a.adjudicator in (x["annotator_id"], y["annotator_id"]):
                raise SystemExit("the adjudicator must not be one of the annotators")
            print("\n" + "=" * 78 + f"\n{r['id']}\n{r['message']['body']}\nCONTEXT: {json.dumps(r['context'], ensure_ascii=False)}")
            for ann in (x, y):
                print(f"  {ann['annotator_id']}: {ann['intent']} | {ann['indicators']} | {ann['case_assessment']} | "
                      f"{ann['scenario_category']} | notes: {ann.get('notes')}")
            decision = {"intent": pick("intent", INTENTS),
                        "indicators": [i for i in INDICATORS if input(f"  indicator {i}? [y/N]: ").strip().lower() == "y"],
                        "case_assessment": pick("case_assessment", CASE_ASSESSMENTS),
                        "scenario_category": pick("scenario_category", SCENARIO_CATEGORIES)}
            r["gold"], r["review_status"] = gold_from(decision, "adjudication", a.adjudicator), "adjudicated"
            save(a.file, rows)
        print("adjudication complete")


if __name__ == "__main__":
    main()
