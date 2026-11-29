"""NFMD taxonomy v2 record schema, provenance and tier validator (stdlib only).

Usage: python -m netra_gold.schema_v2 FILE.jsonl [...]

v1 records (no `taxonomy_version`) stay valid under `netra_gold.schema`; this module
validates v2 records only. Vocabulary: `taxonomy_v2.json` (single source of truth,
also checked by a Rust test and embedded in the annotation UI).

Integrity rules (beyond types):
- `proposed_labels` (Claude drafts, migrated v1 suggestions, model output) are NEVER
  gold. Gold needs >= 1 human annotation, or `decided_by = inherited_from_parent`
  for a label-preserving `perturbation` of a gold parent (checked per file).
- Origins `public_dataset` and `real_redacted` are rejected until the owner records a
  real-data / licence decision (OD-24). `synthetic_only` must be true.
- `paraphrase`, `translation`, `perturbation` need `origin.parent_id`; a derived record
  must share its parent's `groups.lineage_id` and tier group (checked per file).
- Tiers: `human_train`, `validation`, `locked_test` need gold; `locked_test` needs a
  human author and double review/adjudication; `llm_generated`/`synthetic_template`
  text can never be `locked_test`; `adversarial_challenge` needs a parent;
  `synthetic_dev` must not claim human review.
- `insufficient_evidence` is exclusive among indicators.
"""

from __future__ import annotations

import json
import re
import sys
from pathlib import Path

TAX = json.loads((Path(__file__).with_name("taxonomy_v2.json")).read_text(encoding="utf-8"))


def _ids(key: str) -> tuple[str, ...]:
    return tuple(x["id"] for x in TAX[key])


INTENTS = _ids("intents")
INDICATORS = _ids("indicators")
CONTEXT_ANOMALIES = _ids("context_anomalies")
ANOMALY_VALUES = tuple(TAX["context_anomaly_values"])
CASE_ASSESSMENTS = _ids("case_assessments")
SCENARIOS = _ids("scenarios")
LANGUAGES = tuple(TAX["languages"])
CHANNELS = tuple(TAX["channels"])
TIERS = tuple(TAX["tiers"])
ORIGIN_KINDS = tuple(TAX["origin_kinds"])
GROUP_KEYS = ("template_id", "scenario_family", "lineage_id", "vendor_key", "sender_domain", "campaign_id")
AUTHOR_TYPES = ("human", "claude_draft", "synthetic_generator", "llm_other")
REVIEW_STATUSES = ("draft", "in_annotation", "single_reviewed", "double_reviewed", "adjudicated", "rejected")
DECIDED_BY = ("single", "agreement", "adjudication", "inherited_from_parent")
BLOCKED_ORIGINS = ("public_dataset", "real_redacted")
DERIVED_ORIGINS = ("paraphrase", "translation", "perturbation")
GOLD_TIERS = ("human_train", "validation", "locked_test")
LABEL_HEADS = ("intent", "indicators", "context_anomalies", "case_assessment", "scenario")
# Pseudonymous IDs only: short codes (A1) or role placeholders (REVIEWER_01, ADJUDICATOR_01). Never names/emails.
ANNOTATOR_ID = re.compile(r"^(?:[A-Z][0-9]{1,3}|(?:REVIEWER|ADJUDICATOR|ANNOTATOR)_[0-9]{2,3})$")


class SchemaV2Error(ValueError):
    pass


def _req(d: dict, key: str, kind, w: str):
    if key not in d:
        raise SchemaV2Error(f"{w}missing `{key}`")
    if kind is not None and not isinstance(d[key], kind):
        raise SchemaV2Error(f"{w}`{key}` must be {getattr(kind, '__name__', kind)}")
    return d[key]


def check_labels(lab: dict, w: str) -> None:
    if _req(lab, "intent", str, w) not in INTENTS:
        raise SchemaV2Error(f"{w}unknown intent {lab['intent']!r}")
    inds = _req(lab, "indicators", list, w)
    if any(i not in INDICATORS for i in inds) or len(set(inds)) != len(inds):
        raise SchemaV2Error(f"{w}invalid or duplicate indicators {inds}")
    if "insufficient_evidence" in inds and len(inds) > 1:
        raise SchemaV2Error(f"{w}insufficient_evidence is exclusive")
    ca = _req(lab, "context_anomalies", dict, w)
    if set(ca) != set(CONTEXT_ANOMALIES) or any(v not in ANOMALY_VALUES for v in ca.values()):
        raise SchemaV2Error(f"{w}context_anomalies must give every anomaly one of {ANOMALY_VALUES}")
    if _req(lab, "case_assessment", str, w) not in CASE_ASSESSMENTS:
        raise SchemaV2Error(f"{w}unknown case_assessment {lab['case_assessment']!r}")
    if _req(lab, "scenario", str, w) not in SCENARIOS:
        raise SchemaV2Error(f"{w}unknown scenario {lab['scenario']!r}")


def same_labels(a: dict, b: dict) -> bool:
    return all((sorted(a[h]) if h == "indicators" else a[h]) == (sorted(b[h]) if h == "indicators" else b[h])
               for h in LABEL_HEADS)


def validate_record(rec: dict) -> None:
    rid = _req(rec, "id", str, "")
    w = f"{rid}: "
    if rec.get("taxonomy_version") != "v2":
        raise SchemaV2Error(f"{w}taxonomy_version must be 'v2'")
    tier = _req(rec, "tier", str, w)
    if tier not in TIERS:
        raise SchemaV2Error(f"{w}unknown tier {tier!r}")
    if _req(rec, "language", str, w) not in LANGUAGES:
        raise SchemaV2Error(f"{w}unknown language")
    if _req(rec, "channel", str, w) not in CHANNELS:
        raise SchemaV2Error(f"{w}unknown channel")
    if not _req(_req(rec, "message", dict, w), "body", str, w).strip():
        raise SchemaV2Error(f"{w}empty message.body")
    _req(rec, "context", dict, w)
    if rec.get("synthetic_only") is not True:
        raise SchemaV2Error(f"{w}synthetic_only must be true")

    groups = _req(rec, "groups", dict, w)
    for k in GROUP_KEYS:
        v = _req(groups, k, None, f"{w}groups: ")
        if v is not None and not (isinstance(v, str) and v):
            raise SchemaV2Error(f"{w}groups.{k} must be a non-empty string or null")
    if not groups["lineage_id"] or not groups["scenario_family"]:
        raise SchemaV2Error(f"{w}groups.lineage_id and groups.scenario_family are required")

    origin = _req(rec, "origin", dict, w)
    kind = _req(origin, "kind", str, f"{w}origin: ")
    if kind not in ORIGIN_KINDS:
        raise SchemaV2Error(f"{w}unknown origin.kind {kind!r}")
    if kind in BLOCKED_ORIGINS:
        raise SchemaV2Error(f"{w}origin.kind {kind!r} is blocked until the owner records a real-data/licence decision (OD-24)")
    for k in ("source", "licence", "created_at"):
        _req(origin, k, str, f"{w}origin: ")
    if kind in DERIVED_ORIGINS and not origin.get("parent_id"):
        raise SchemaV2Error(f"{w}origin.kind {kind!r} requires origin.parent_id")
    author = _req(rec, "author", dict, w)
    if _req(author, "type", str, w) not in AUTHOR_TYPES:
        raise SchemaV2Error(f"{w}unknown author.type")
    _req(author, "id", str, w)

    status = _req(rec, "review_status", str, w)
    if status not in REVIEW_STATUSES:
        raise SchemaV2Error(f"{w}unknown review_status")
    prop = rec.get("proposed_labels")
    if prop is not None:
        _req(prop, "source", str, f"{w}proposed_labels: ")
        if prop.get("verified") is not False:
            raise SchemaV2Error(f"{w}proposed_labels.verified must be false (proposed labels are never verified)")
        check_labels(prop, f"{w}proposed_labels: ")

    anns = _req(rec, "annotations", list, w)
    for i, a in enumerate(anns):
        aw = f"{w}annotations[{i}]: "
        if not ANNOTATOR_ID.match(_req(a, "annotator_id", str, aw)):
            raise SchemaV2Error(f"{aw}annotator_id must be pseudonymous like A1")
        check_labels(a, aw)
        if not isinstance(a.get("context_sufficient"), bool):
            raise SchemaV2Error(f"{aw}context_sufficient must be true/false")
        if "unclear_flag" in a and not isinstance(a["unclear_flag"], bool):
            raise SchemaV2Error(f"{aw}unclear_flag must be true/false")
        for k in ("notes", "unclear_note"):
            if k in a and not isinstance(a[k], str):
                raise SchemaV2Error(f"{aw}{k} must be a string")
    if len({a["annotator_id"] for a in anns}) != len(anns):
        raise SchemaV2Error(f"{w}an annotator may annotate a record only once")

    gold = rec.get("gold")
    if gold is not None:
        check_labels(gold, f"{w}gold: ")
        decided = _req(gold, "decided_by", str, f"{w}gold: ")
        if decided not in DECIDED_BY:
            raise SchemaV2Error(f"{w}unknown gold.decided_by")
        if decided == "inherited_from_parent":
            if kind != "perturbation" or anns:
                raise SchemaV2Error(f"{w}inherited gold only for label-preserving perturbations without annotations")
        elif not anns:
            raise SchemaV2Error(f"{w}gold labels require at least one human annotation")
        if decided == "single" and len(anns) != 1:
            raise SchemaV2Error(f"{w}decided_by=single requires exactly one annotation")
        if decided == "agreement" and not (len(anns) >= 2 and all(same_labels(anns[0], a) for a in anns[1:])
                                           and same_labels(anns[0], gold)):
            raise SchemaV2Error(f"{w}decided_by=agreement but annotations do not agree with gold")
        if decided == "adjudication" and (len(anns) < 2 or not ANNOTATOR_ID.match(str(gold.get("adjudicator_id", "")))):
            raise SchemaV2Error(f"{w}adjudication needs two annotations and a pseudonymous adjudicator_id")
        if decided == "adjudication" and gold["adjudicator_id"] in {a["annotator_id"] for a in anns}:
            raise SchemaV2Error(f"{w}the adjudicator must not be one of the annotators")
    reviewed = {"single_reviewed": "single", "double_reviewed": "agreement", "adjudicated": "adjudication"}
    if status in reviewed and (gold is None or gold["decided_by"] != reviewed[status]):
        raise SchemaV2Error(f"{w}review_status {status!r} needs gold decided_by={reviewed[status]!r}")
    if status in ("draft",) and (anns or (gold and gold["decided_by"] != "inherited_from_parent")):
        raise SchemaV2Error(f"{w}draft records cannot carry annotations or human gold")

    if tier in GOLD_TIERS and (gold is None or gold["decided_by"] == "inherited_from_parent"):
        raise SchemaV2Error(f"{w}tier {tier!r} requires human gold labels")
    if tier == "locked_test":
        if author["type"] != "human" or kind != "human_written":
            raise SchemaV2Error(f"{w}locked_test records must be human-written")
        if status not in ("double_reviewed", "adjudicated"):
            raise SchemaV2Error(f"{w}locked_test requires double review or adjudication")
    if tier == "adversarial_challenge" and not origin.get("parent_id"):
        raise SchemaV2Error(f"{w}adversarial_challenge records need origin.parent_id")
    if tier == "synthetic_dev" and status in reviewed:
        raise SchemaV2Error(f"{w}synthetic_dev records must not claim human review (move to human_train)")


def validate_file_level(rows: list[dict]) -> None:
    ids = [r["id"] for r in rows]
    if len(ids) != len(set(ids)):
        raise SchemaV2Error("duplicate ids")
    by_id = {r["id"]: r for r in rows}
    for r in rows:
        pid = r["origin"].get("parent_id")
        if pid and pid in by_id:
            p = by_id[pid]
            if p["groups"]["lineage_id"] != r["groups"]["lineage_id"]:
                raise SchemaV2Error(f"{r['id']}: derived record must share parent's lineage_id")
            g = r.get("gold")
            if g and g["decided_by"] == "inherited_from_parent":
                pg = p.get("gold")
                if not pg or pg["decided_by"] == "inherited_from_parent" or not same_labels(pg, g):
                    raise SchemaV2Error(f"{r['id']}: inherited gold must equal the parent's human gold")


def load(path: Path) -> list[dict]:
    rows = []
    for n, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        if line.strip():
            try:
                rec = json.loads(line)
            except json.JSONDecodeError as e:
                raise SchemaV2Error(f"{path}:{n}: invalid JSON ({e})") from e
            validate_record(rec)
            rows.append(rec)
    validate_file_level(rows)
    return rows


def main() -> None:
    from collections import Counter
    for p in sys.argv[1:]:
        rows = load(Path(p))
        print(json.dumps({"file": p, "records": len(rows), "valid": True,
                          "tier": dict(Counter(r["tier"] for r in rows)),
                          "review_status": dict(Counter(r["review_status"] for r in rows)),
                          "origin": dict(Counter(r["origin"]["kind"] for r in rows)),
                          "with_gold": sum(r.get("gold") is not None for r in rows)}))


if __name__ == "__main__":
    main()
