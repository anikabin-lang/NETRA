"""Convert NFMD v1 drafts into taxonomy v2 records (proposed labels only).

Usage: python -m netra_gold.migrate_v2 --in gold/drafts/nfmd-gold-v1-drafts.jsonl \
           --out gold/drafts/nfmd-v2-drafts.jsonl --report reports/audit/migration-v2.json

The input file is never modified. Every label in the output is `proposed_labels`
(verified=false). v1 suggestions are mapped by documented rules; indicators are
re-derived from the TEXT so that identical texts get identical indicators (v1
suggestions leaked business context into indicators, see ml/ML_AUDIT.md).
Refuses to overwrite an existing output file.
"""

from __future__ import annotations

import argparse
import json
import re
from collections import Counter
from datetime import datetime, timezone
from pathlib import Path

from . import context_checks
from .schema_v2 import validate_file_level, validate_record

INTENT_MAP = {
    "invoice_submission": "invoice_submission", "payment_reminder": "payment_reminder",
    "payment_detail_change": "supplier_bank_detail_change", "contact_detail_change": "general_business_communication",
    "vendor_onboarding": "new_supplier_registration", "credential_request": "credential_request",
    "urgent_payment_instruction": "executive_payment_instruction", "general_business": "general_business_communication",
}
FREEMAIL = re.compile(r"@(freemail|gmail|yahoo|outlook|hotmail|rediffmail)\.", re.I)
CHANNEL_WORDS = re.compile(r"\b(upi|gift ?cards?|paytm|phonepe|gpay|crypto|bitcoin|usdt|cash deposit)\b", re.I)


def text_indicators(r: dict) -> list[str]:
    v1 = set(r["suggested_labels"]["indicators"])
    scen = r["suggested_labels"]["scenario_category"]
    m = r["message"]
    out = set()
    if "urgency" in v1:
        out.add("artificial_urgency")
    if "secrecy" in v1 or "process_bypass" in v1:
        out.add("secrecy_or_approval_bypass")
    if "credential_collection" in v1:
        out.add("credential_harvesting")
    if "authority_impersonation" in v1:
        out.add("authority_pressure")
        if scen == "executive_impersonation":
            out.add("executive_impersonation")
    if "impersonation_language" in v1:
        out.add("supplier_impersonation")
    # Text-level rule: any message asking to pay new/different details carries the cue, whatever the verdict.
    if r["suggested_labels"]["intent"] == "payment_detail_change" or "suspicious_payment_instruction" in v1:
        out.add("suspicious_payment_redirection")
    frm, rt = (m.get("from_address") or ""), (m.get("reply_to") or "")
    if (rt and rt.split("@")[-1].lower() != frm.split("@")[-1].lower()) or FREEMAIL.search(frm):
        out.add("suspicious_domain_or_sender_identity")
    if CHANNEL_WORDS.search(m.get("body") or ""):
        out.add("unusual_payment_channel")
    return sorted(out)


def convert(r: dict, migrated_at: str) -> dict:
    s = r["suggested_labels"]
    num = r["id"].rsplit("-", 1)[1]
    vendor = (r["context"].get("vendor") or {}).get("name")
    sender = (r["message"].get("from_address") or "").rsplit("@", 1)[-1].lower() or None
    return {
        "id": f"nfmd-v2-{num}", "taxonomy_version": "v2", "dataset_version": "nfmd-v2-draft", "tier": "unassigned",
        "language": r["language"], "channel": r["channel"], "message": r["message"], "context": r["context"],
        "groups": {"template_id": r["template_origin"], "scenario_family": r["scenario_family"],
                   "lineage_id": f"lin-{r['id']}", "vendor_key": re.sub(r"\W+", "-", vendor.lower()).strip("-") if vendor else None,
                   "sender_domain": sender, "campaign_id": None},
        "origin": {"kind": "llm_generated", "parent_id": None, "v1_id": r["id"],
                   "source": f"netra_gold.drafts ({r['provenance']['generator']}, seed {r['provenance']['seed']}); migrated by netra_gold.migrate_v2",
                   "licence": "NETRA project-internal synthetic data (publication licence pending OD-12)",
                   "licence_verified": None, "created_at": r["provenance"]["created_at"], "migrated_at": migrated_at},
        "author": r["author"],
        "proposed_labels": {"source": "migrated_v1_suggestion+text_rules+context_checks", "verified": False,
                            "intent": INTENT_MAP[s["intent"]], "indicators": text_indicators(r),
                            "context_anomalies": context_checks.check(r["message"], r["context"]),
                            "case_assessment": s["case_assessment"],
                            "scenario": "insufficient_context" if s["scenario_category"] == "insufficient_context" else s["scenario_category"]},
        "annotations": [], "gold": None, "review_status": "draft", "synthetic_only": True,
    }


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--in", dest="inp", type=Path, required=True)
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--report", type=Path)
    a = ap.parse_args()
    if a.out.exists():
        raise SystemExit(f"refusing to overwrite {a.out}")
    src = [json.loads(l) for l in a.inp.read_text(encoding="utf-8").splitlines() if l.strip()]
    if any(x["annotations"] or x["gold"] for x in src):
        raise SystemExit("input contains human annotations; migrate them with an explicit reviewed procedure, not this script")
    now = datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
    out = [convert(r, now) for r in src]
    for r in out:
        validate_record(r)
    validate_file_level(out)
    a.out.write_text("".join(json.dumps(r, ensure_ascii=False) + "\n" for r in out), encoding="utf-8")
    # The four BANKCHG-* families share one message template with different contexts: indicators
    # (text-only cues) must therefore be identical across them. v1 suggestions failed this.
    def bank_profile(rows, get):
        prof: dict[str, Counter] = {}
        for x in rows:
            fam = x["scenario_family"] if "scenario_family" in x else x["groups"]["scenario_family"]
            if fam.startswith("BANKCHG"):
                prof.setdefault(fam, Counter())[",".join(sorted(i for i in get(x) if i not in (
                    "suspicious_domain_or_sender_identity",)))] += 1
        return {k: dict(v) for k, v in sorted(prof.items())}
    report = {"input": str(a.inp), "output": str(a.out), "records": len(out),
              "intent": dict(Counter(r["proposed_labels"]["intent"] for r in out)),
              "indicators": dict(Counter(i for r in out for i in r["proposed_labels"]["indicators"])),
              "context_anomalies_present": dict(Counter(k for r in out for k, v in r["proposed_labels"]["context_anomalies"].items() if v == "present")),
              "context_anomalies_not_assessable": dict(Counter(k for r in out for k, v in r["proposed_labels"]["context_anomalies"].items() if v == "not_assessable")),
              "bankchg_text_indicators_v1": bank_profile(src, lambda x: x["suggested_labels"]["indicators"]),
              "bankchg_text_indicators_v2_excluding_header_cue": bank_profile(out, lambda x: x["proposed_labels"]["indicators"]),
              "labels_status": "proposed only (verified=false); 0 human annotations"}
    if a.report:
        a.report.write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
