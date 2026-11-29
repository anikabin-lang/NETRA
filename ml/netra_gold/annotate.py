"""Interactive terminal annotation for NFMD Gold v1 (one annotator at a time).

Usage:
    python -m netra_gold.annotate --file gold/work/batch-01.jsonl --annotator A1
        [--show-suggestions]   # off by default to avoid anchoring on machine labels

Writes the annotation into the record (annotations[]) after every item, so work
can be resumed. Records this annotator already labelled are skipped. Annotators
judge from the message AND the business context shown; if the context is not
enough to decide, choose case_assessment=insufficient_context and answer
context_sufficient=no. The annotator also confirms each record is synthetic.
"""

from __future__ import annotations

import argparse
import json
import textwrap
from datetime import datetime, timezone
from pathlib import Path

from .labels import CASE_ASSESSMENTS, INDICATORS, INTENTS, SCENARIO_CATEGORIES
from .schema import ANNOTATOR_ID, validate_record


def ask_choice(prompt: str, options: tuple[str, ...]) -> str | None:
    for i, o in enumerate(options, 1):
        print(f"   {i}. {o}")
    while True:
        raw = input(f"{prompt} [1-{len(options)}, s=skip, q=quit]: ").strip().lower()
        if raw in ("s", "q"):
            return raw
        if raw.isdigit() and 1 <= int(raw) <= len(options):
            return options[int(raw) - 1]


def ask_multi(prompt: str, options: tuple[str, ...]) -> list[str]:
    for i, o in enumerate(options, 1):
        print(f"   {i}. {o}")
    while True:
        raw = input(f"{prompt} (comma-separated numbers, empty = none): ").strip()
        if not raw:
            return []
        try:
            picks = sorted({int(x) for x in raw.split(",")})
            if all(1 <= p <= len(options) for p in picks):
                return [options[p - 1] for p in picks]
        except ValueError:
            pass


def show(rec: dict, show_suggestions: bool) -> None:
    m = rec["message"]
    print("\n" + "=" * 78)
    print(f"{rec['id']}  [{rec['language']} / {rec['channel']}]  family={rec['scenario_family']}")
    print(f"From: {m.get('from_name')} <{m.get('from_address')}>" + (f"   Reply-To: {m['reply_to']}" if m.get("reply_to") else ""))
    if m.get("subject"):
        print(f"Subject: {m['subject']}")
    print("-" * 78)
    print(m["body"])
    print("-" * 78 + "\nBUSINESS CONTEXT (from NETRA records):")
    print(textwrap.indent(json.dumps(rec["context"], indent=2, ensure_ascii=False), "  "))
    if show_suggestions and rec.get("suggested_labels"):
        print(f"(machine suggestion, NOT gold: {rec['suggested_labels']})")


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--file", type=Path, required=True)
    ap.add_argument("--annotator", required=True, help="pseudonymous ID such as A1 (never a name)")
    ap.add_argument("--show-suggestions", action="store_true")
    a = ap.parse_args()
    if not ANNOTATOR_ID.match(a.annotator):
        raise SystemExit("annotator must be a pseudonymous ID like A1")
    rows = [json.loads(l) for l in a.file.read_text(encoding="utf-8").splitlines() if l.strip()]

    def save() -> None:
        a.file.write_text("\n".join(json.dumps(r, ensure_ascii=False) for r in rows) + "\n", encoding="utf-8")

    done = 0
    for rec in rows:
        if rec["review_status"] == "rejected" or any(x["annotator_id"] == a.annotator for x in rec["annotations"]):
            continue
        if rec["split"] == "blind_test" and rec["author"]["id"] == a.annotator:
            print(f"skip {rec['id']}: you authored this blind-test item")
            continue
        show(rec, a.show_suggestions)
        intent = ask_choice("intent", INTENTS)
        if intent in ("s", "q"):
            if intent == "q":
                break
            continue
        indicators = ask_multi("indicators", INDICATORS)
        case = ask_choice("case_assessment (uses the business context)", CASE_ASSESSMENTS)
        if case in ("s", "q"):
            if case == "q":
                break
            continue
        scen = ask_choice("scenario_category", SCENARIO_CATEGORIES)
        if scen in ("s", "q"):
            if scen == "q":
                break
            continue
        sufficient = input("Was the context sufficient to decide? [y/n]: ").strip().lower().startswith("y")
        conf = input("Your confidence 1 (low) - 3 (high): ").strip()
        notes = input("Notes (rationale, label-quality issues; no personal data): ").strip()
        rec["annotations"].append({
            "annotator_id": a.annotator, "annotated_at": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
            "intent": intent, "indicators": indicators, "case_assessment": case, "scenario_category": scen,
            "context_sufficient": sufficient, "confidence": int(conf) if conf in ("1", "2", "3") else None, "notes": notes or None,
        })
        if rec["review_status"] == "draft":
            rec["review_status"] = "in_annotation"
        validate_record(rec)
        save()
        done += 1
    print(f"\nannotated {done} record(s); saved to {a.file}")


if __name__ == "__main__":
    main()
