"""NFMD Gold v1 record schema and validator (no third-party dependencies).

Usage: python -m netra_gold.schema FILE.jsonl [FILE.jsonl ...]

Integrity rules beyond field types:
- `blind_test` records must be human-authored (never Claude drafts or generator output);
- `blind_test` records must be double-reviewed or adjudicated, unless explicitly
  marked with `single_reviewer_limitation: true`;
- `gold` labels may only exist when at least one human annotation exists, and
  `decided_by` must match the annotations (agreement needs two equal annotations);
- suggested (machine) labels are never gold;
- annotator IDs are pseudonymous (e.g. `A1`), never names or emails;
- every record must be marked `synthetic_only: true` (no real customer data).
"""

from __future__ import annotations

import json
import re
import sys
from pathlib import Path

from .labels import (AUTHOR_TYPES, CASE_ASSESSMENTS, CHANNELS, DECIDED_BY, INDICATORS, INTENTS, LANGUAGES,
                     REVIEW_STATUSES, SCENARIO_CATEGORIES, SPLITS)

ANNOTATOR_ID = re.compile(r"^[A-Z][0-9]{1,3}$")
LABEL_FIELDS = ("intent", "indicators", "case_assessment", "scenario_category")


class GoldSchemaError(ValueError):
    pass


def _req(rec: dict, key: str, kind, where: str = ""):
    if key not in rec:
        raise GoldSchemaError(f"{where}missing `{key}`")
    if kind is not None and not isinstance(rec[key], kind):
        raise GoldSchemaError(f"{where}`{key}` must be {kind}")
    return rec[key]


def _check_labels(lab: dict, where: str) -> None:
    if _req(lab, "intent", str, where) not in INTENTS:
        raise GoldSchemaError(f"{where}unknown intent {lab['intent']!r}")
    inds = _req(lab, "indicators", list, where)
    if any(i not in INDICATORS for i in inds) or len(set(inds)) != len(inds):
        raise GoldSchemaError(f"{where}invalid or duplicate indicators {inds}")
    if _req(lab, "case_assessment", str, where) not in CASE_ASSESSMENTS:
        raise GoldSchemaError(f"{where}unknown case_assessment {lab['case_assessment']!r}")
    if _req(lab, "scenario_category", str, where) not in SCENARIO_CATEGORIES:
        raise GoldSchemaError(f"{where}unknown scenario_category {lab['scenario_category']!r}")


def same_labels(a: dict, b: dict) -> bool:
    return (a["intent"] == b["intent"] and sorted(a["indicators"]) == sorted(b["indicators"])
            and a["case_assessment"] == b["case_assessment"] and a["scenario_category"] == b["scenario_category"])


def validate_record(rec: dict) -> None:
    rid = _req(rec, "id", str)
    w = f"{rid}: "
    if _req(rec, "split", str, w) not in SPLITS:
        raise GoldSchemaError(f"{w}unknown split")
    author = _req(rec, "author", dict, w)
    if _req(author, "type", str, w) not in AUTHOR_TYPES:
        raise GoldSchemaError(f"{w}unknown author.type")
    _req(author, "id", str, w)
    if _req(rec, "language", str, w) not in LANGUAGES:
        raise GoldSchemaError(f"{w}unknown language")
    if _req(rec, "channel", str, w) not in CHANNELS:
        raise GoldSchemaError(f"{w}unknown channel")
    _req(rec, "scenario_family", str, w)
    msg = _req(rec, "message", dict, w)
    if not _req(msg, "body", str, w).strip():
        raise GoldSchemaError(f"{w}empty message.body")
    _req(rec, "context", dict, w)
    if rec.get("synthetic_only") is not True:
        raise GoldSchemaError(f"{w}synthetic_only must be true (no real customer data)")
    _req(rec, "provenance", dict, w)
    status = _req(rec, "review_status", str, w)
    if status not in REVIEW_STATUSES:
        raise GoldSchemaError(f"{w}unknown review_status")

    if rec.get("suggested_labels") is not None:
        _check_labels(rec["suggested_labels"], f"{w}suggested_labels: ")

    anns = _req(rec, "annotations", list, w)
    for i, ann in enumerate(anns):
        aw = f"{w}annotations[{i}]: "
        if not ANNOTATOR_ID.match(_req(ann, "annotator_id", str, aw)):
            raise GoldSchemaError(f"{aw}annotator_id must be pseudonymous like A1")
        _check_labels(ann, aw)
        if not isinstance(ann.get("context_sufficient"), bool):
            raise GoldSchemaError(f"{aw}context_sufficient must be true/false")
    if len({a["annotator_id"] for a in anns}) != len(anns):
        raise GoldSchemaError(f"{w}an annotator may annotate a record only once")

    gold = rec.get("gold")
    if gold is not None:
        _check_labels(gold, f"{w}gold: ")
        if not anns:
            raise GoldSchemaError(f"{w}gold labels require at least one human annotation")
        decided = _req(gold, "decided_by", str, f"{w}gold: ")
        if decided not in DECIDED_BY:
            raise GoldSchemaError(f"{w}unknown gold.decided_by")
        if decided == "agreement" and not (len(anns) >= 2 and all(same_labels(anns[0], a) for a in anns[1:])
                                           and same_labels(anns[0], gold)):
            raise GoldSchemaError(f"{w}decided_by=agreement but annotations do not agree with gold")
        if decided == "adjudication" and not ANNOTATOR_ID.match(str(gold.get("adjudicator_id", ""))):
            raise GoldSchemaError(f"{w}adjudication requires a pseudonymous adjudicator_id")
        if decided == "single" and len(anns) != 1:
            raise GoldSchemaError(f"{w}decided_by=single requires exactly one annotation")
    expected = {0: {"draft", "in_annotation", "rejected"}, 1: {"in_annotation", "single_reviewed", "rejected"}}
    if len(anns) in expected and status not in expected[len(anns)]:
        raise GoldSchemaError(f"{w}review_status {status!r} inconsistent with {len(anns)} annotation(s)")
    if status in ("single_reviewed", "double_reviewed", "adjudicated") and gold is None:
        raise GoldSchemaError(f"{w}{status} requires gold labels")

    if rec["split"] == "blind_test":
        if author["type"] != "human":
            raise GoldSchemaError(f"{w}blind_test records must be human-authored")
        if status not in ("double_reviewed", "adjudicated") and not (
                status == "single_reviewed" and rec.get("single_reviewer_limitation") is True):
            raise GoldSchemaError(f"{w}blind_test requires double review/adjudication "
                                  "(or explicit single_reviewer_limitation)")


def load(path: Path) -> list[dict]:
    rows = []
    for n, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        if line.strip():
            try:
                rec = json.loads(line)
            except json.JSONDecodeError as e:
                raise GoldSchemaError(f"{path}:{n}: invalid JSON ({e})") from e
            validate_record(rec)
            rows.append(rec)
    ids = [r["id"] for r in rows]
    if len(ids) != len(set(ids)):
        raise GoldSchemaError(f"{path}: duplicate ids")
    return rows


def main() -> None:
    from collections import Counter
    for p in sys.argv[1:]:
        rows = load(Path(p))
        print(json.dumps({"file": p, "records": len(rows), "valid": True,
                          "review_status": dict(Counter(r["review_status"] for r in rows)),
                          "split": dict(Counter(r["split"] for r in rows)),
                          "author_type": dict(Counter(r["author"]["type"] for r in rows))}))


if __name__ == "__main__":
    main()
