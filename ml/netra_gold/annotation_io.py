"""Annotation export/import, agreement and adjudication for taxonomy v2 (CSV or JSONL).

  export      task file for ONE annotator: message + context; proposed labels hidden
              unless --show-proposals (then the anchoring is recorded in the import)
  import      add one annotator's labels (from CSV, JSONL or the HTML tool's download)
  agree       Cohen's kappa per head; gold by agreement where two annotators agree fully;
              writes a disagreement sheet for adjudication
  adjudicate  import a third person's decisions for the disagreements
  single      explicitly accept single-review gold (recorded as decided_by=single)

Every command validates with schema_v2 and refuses to overwrite its --out file, unless
--in-place is given. Annotator IDs are pseudonymous (A1, A2 ...). Nothing here ever
copies proposed labels into annotations or gold.
"""

from __future__ import annotations

import argparse
import csv
import io
import json
from collections import Counter
from datetime import datetime, timezone
from pathlib import Path

from .schema_v2 import (ANNOTATOR_ID, CONTEXT_ANOMALIES, INDICATORS, LABEL_HEADS, SchemaV2Error, check_labels,
                        load, same_labels, validate_file_level, validate_record)

CSV_FIXED = ["id", "language", "channel", "from_name", "from_address", "reply_to", "subject", "body", "context_json"]
CSV_LABELS = (["intent", "indicators", *[f"ctx:{a}" for a in CONTEXT_ANOMALIES], "case_assessment", "scenario",
               "context_sufficient", "notes", "unclear_flag", "unclear_note"])
OPTIONAL = ("notes", "unclear_flag", "unclear_note")


def now() -> str:
    return datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def _write(rows: list[dict], out: Path, in_place_ok: bool) -> None:
    for r in rows:
        validate_record(r)
    validate_file_level(rows)
    if out.exists() and not in_place_ok:
        raise SystemExit(f"refusing to overwrite {out} (use --in-place)")
    out.write_text("".join(json.dumps(r, ensure_ascii=False) + "\n" for r in rows), encoding="utf-8")


def export(rows: list[dict], out: Path, fmt: str, show_proposals: bool, only_without: str | None) -> int:
    items = [r for r in rows if r["review_status"] != "rejected"
             and not (only_without and any(a["annotator_id"] == only_without for a in r["annotations"]))]
    if fmt == "jsonl":
        lines = []
        for r in items:
            t = {"id": r["id"], "language": r["language"], "channel": r["channel"], "message": r["message"], "context": r["context"]}
            if show_proposals and r.get("proposed_labels"):
                t["proposed_labels"] = r["proposed_labels"]
            lines.append(json.dumps(t, ensure_ascii=False))
        out.write_text("\n".join(lines) + "\n", encoding="utf-8")
    else:
        with out.open("w", newline="", encoding="utf-8") as f:
            w = csv.writer(f)
            w.writerow(CSV_FIXED + CSV_LABELS)
            for r in items:
                m = r["message"]
                w.writerow([r["id"], r["language"], r["channel"], m.get("from_name") or "", m.get("from_address") or "",
                            m.get("reply_to") or "", m.get("subject") or "", m["body"],
                            json.dumps(r["context"], ensure_ascii=False)] + [""] * len(CSV_LABELS))
    return len(items)


def _parse_bool(v) -> bool:
    if isinstance(v, bool):
        return v
    s = str(v).strip().lower()
    if s in ("true", "yes", "y", "1"):
        return True
    if s in ("false", "no", "n", "0"):
        return False
    raise SchemaV2Error(f"context_sufficient must be yes/no, got {v!r}")


def read_labels(path: Path) -> dict[str, dict]:
    """Return id -> label dict from a filled CSV or JSONL (HTML tool download)."""
    text = path.read_text(encoding="utf-8-sig")
    out = {}
    if path.suffix == ".csv":
        for row in csv.DictReader(io.StringIO(text)):
            if not (row.get("intent") or "").strip():
                continue  # not yet labelled
            out[row["id"]] = {
                "intent": row["intent"].strip(),
                "indicators": [x.strip() for x in (row.get("indicators") or "").replace(",", ";").split(";") if x.strip()],
                "context_anomalies": {a: (row.get(f"ctx:{a}") or "").strip() for a in CONTEXT_ANOMALIES},
                "case_assessment": (row.get("case_assessment") or "").strip(), "scenario": (row.get("scenario") or "").strip(),
                "context_sufficient": _parse_bool(row.get("context_sufficient", "")), "notes": row.get("notes") or "",
                "unclear_flag": _parse_bool(row.get("unclear_flag") or "no"), "unclear_note": row.get("unclear_note") or ""}
    else:
        for line in text.splitlines():
            if line.strip():
                d = json.loads(line)
                out[d["id"]] = ({k: d[k] for k in (*LABEL_HEADS, "context_sufficient")}
                                | {"notes": d.get("notes", ""), "unclear_flag": bool(d.get("unclear_flag", False)),
                                   "unclear_note": d.get("unclear_note", "")})
    return out


def import_annotations(rows: list[dict], labels: dict[str, dict], annotator: str, saw_proposals: bool) -> dict:
    if not ANNOTATOR_ID.match(annotator):
        raise SystemExit("annotator must be pseudonymous like A1")
    by_id = {r["id"]: r for r in rows}
    unknown = sorted(set(labels) - set(by_id))
    if unknown:
        raise SystemExit(f"labels for unknown ids: {unknown[:5]}")
    added = same_as_proposal = 0
    for rid, lab in labels.items():
        r = by_id[rid]
        if any(a["annotator_id"] == annotator for a in r["annotations"]):
            raise SystemExit(f"{rid}: {annotator} already annotated this record")
        check_labels(lab, f"{rid} ({annotator}): ")
        r["annotations"].append({"annotator_id": annotator, **{h: lab[h] for h in LABEL_HEADS},
                                 "context_sufficient": lab["context_sufficient"], "notes": lab.get("notes", ""),
                                 "unclear_flag": bool(lab.get("unclear_flag", False)), "unclear_note": lab.get("unclear_note", ""),
                                 "annotated_at": now(), "saw_proposed_labels": saw_proposals})
        if r["review_status"] == "draft":
            r["review_status"] = "in_annotation"
        added += 1
        p = r.get("proposed_labels")
        same_as_proposal += bool(p and same_labels(p, lab))
    return {"added": added, "annotator": annotator, "identical_to_proposal": same_as_proposal,
            "saw_proposals": saw_proposals}


def kappa(a: list, b: list) -> float | None:
    n = len(a)
    if n == 0:
        return None
    po = sum(x == y for x, y in zip(a, b)) / n
    ca, cb = Counter(a), Counter(b)
    pe = sum(ca[k] * cb[k] for k in set(ca) | set(cb)) / (n * n)
    return None if pe == 1 else round((po - pe) / (1 - pe), 4)


def agree(rows: list[dict], disagreements_out: Path) -> dict:
    pairs = [(r, r["annotations"][0], r["annotations"][1]) for r in rows if len(r["annotations"]) >= 2]
    rep = {"records_with_two_annotations": len(pairs), "kappa": {}}
    for h in ("intent", "case_assessment", "scenario"):
        rep["kappa"][h] = kappa([x[h] for _, x, _ in pairs], [y[h] for _, _, y in pairs])
    rep["kappa"]["indicators"] = {i: kappa([i in x["indicators"] for _, x, _ in pairs], [i in y["indicators"] for _, _, y in pairs])
                                  for i in INDICATORS}
    rep["kappa"]["context_anomalies"] = {c: kappa([x["context_anomalies"][c] for _, x, _ in pairs],
                                                  [y["context_anomalies"][c] for _, _, y in pairs]) for c in CONTEXT_ANOMALIES}
    gold_now, dis = 0, []
    for r, x, y in pairs:
        if r.get("gold") is not None:
            continue
        if same_labels(x, y):
            r["gold"] = {h: x[h] for h in LABEL_HEADS} | {"decided_by": "agreement"}
            r["review_status"] = "double_reviewed"
            gold_now += 1
        else:
            dis.append(r)
    with disagreements_out.open("w", newline="", encoding="utf-8") as f:
        w = csv.writer(f)
        w.writerow(["id", "body", "context_json", "annotation_1", "annotation_2"] + CSV_LABELS)
        for r in dis:
            w.writerow([r["id"], r["message"]["body"], json.dumps(r["context"], ensure_ascii=False),
                        json.dumps({h: r["annotations"][0][h] for h in LABEL_HEADS}, ensure_ascii=False),
                        json.dumps({h: r["annotations"][1][h] for h in LABEL_HEADS}, ensure_ascii=False)] + [""] * len(CSV_LABELS))
    rep.update({"gold_by_agreement_now": gold_now, "disagreements": len(dis), "disagreement_sheet": str(disagreements_out),
                "kappa_note": "kappa on fewer than 50 double-annotated records is indicative only"})
    return rep


def adjudicate(rows: list[dict], labels: dict[str, dict], adjudicator: str) -> dict:
    if not ANNOTATOR_ID.match(adjudicator):
        raise SystemExit("adjudicator must be pseudonymous like A3")
    by_id = {r["id"]: r for r in rows}
    n = 0
    for rid, lab in labels.items():
        r = by_id[rid]
        if len(r["annotations"]) < 2 or r.get("gold") is not None:
            raise SystemExit(f"{rid}: adjudication only for double-annotated records without gold")
        if any(a["annotator_id"] == adjudicator for a in r["annotations"]):
            raise SystemExit(f"{rid}: the adjudicator must not be one of the two annotators")
        check_labels(lab, f"{rid} (adjudication): ")
        r["gold"] = {h: lab[h] for h in LABEL_HEADS} | {"decided_by": "adjudication", "adjudicator_id": adjudicator,
                                                        "adjudicated_at": now(), "notes": lab.get("notes", "")}
        r["review_status"] = "adjudicated"
        n += 1
    return {"adjudicated": n, "adjudicator": adjudicator}


def single(rows: list[dict], ids: set[str] | None) -> dict:
    n = 0
    for r in rows:
        if len(r["annotations"]) == 1 and r.get("gold") is None and (ids is None or r["id"] in ids):
            a = r["annotations"][0]
            r["gold"] = {h: a[h] for h in LABEL_HEADS} | {"decided_by": "single"}
            r["review_status"] = "single_reviewed"
            n += 1
    return {"single_review_gold": n, "note": "single-review gold is weaker evidence; never valid for locked_test"}


def main() -> None:
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    for name in ("export", "import", "agree", "adjudicate", "single"):
        s = sub.add_parser(name)
        s.add_argument("--file", type=Path, required=True, help="v2 pool JSONL")
        s.add_argument("--out", type=Path, required=True)
        s.add_argument("--in-place", action="store_true")
        if name == "export":
            s.add_argument("--format", choices=("csv", "jsonl"), default="csv")
            s.add_argument("--show-proposals", action="store_true")
            s.add_argument("--only-without", help="skip records this annotator already labelled")
        if name in ("import", "adjudicate"):
            s.add_argument("--labels", type=Path, required=True)
            s.add_argument("--annotator", required=True)
        if name == "import":
            s.add_argument("--saw-proposals", action="store_true", help="the annotator saw proposed labels")
        if name == "agree":
            s.add_argument("--disagreements", type=Path, required=True)
        if name == "single":
            s.add_argument("--ids", help="comma-separated ids (default: all single-annotated)")
    a = ap.parse_args()
    if "/blind/" in str(a.file.resolve()) and a.cmd == "export" and a.show_proposals:
        raise SystemExit("blind records have no proposals")
    rows = load(a.file)
    if a.cmd == "export":
        print(json.dumps({"exported": export(rows, a.out, a.format, a.show_proposals, a.only_without),
                          "proposals_visible": a.show_proposals, "out": str(a.out)}))
        return
    if a.cmd == "import":
        rep = import_annotations(rows, read_labels(a.labels), a.annotator, a.saw_proposals)
    elif a.cmd == "agree":
        rep = agree(rows, a.disagreements)
    elif a.cmd == "adjudicate":
        rep = adjudicate(rows, read_labels(a.labels), a.annotator)
    else:
        rep = single(rows, set(a.ids.split(",")) if a.ids else None)
    _write(rows, a.out, a.in_place)
    print(json.dumps(rep, indent=2))


if __name__ == "__main__":
    main()
