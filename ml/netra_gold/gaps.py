"""Coverage and gap analysis of a v2 pool against proposed minimums for a FIRST experiment.

Usage: python -m netra_gold.gaps --pool gold/drafts/nfmd-v2-drafts.jsonl --out reports/audit/coverage-gaps-v2.json

Counts use human gold when it exists, otherwise Claude-proposed labels (estimates only;
humans will change some). Minimums are planning heuristics for an initial train+validation
pool (the locked test is extra), not statistical guarantees of a strong model.
"""

from __future__ import annotations

import argparse
import json
from collections import Counter
from pathlib import Path

from .schema_v2 import CHANNELS, CONTEXT_ANOMALIES, INDICATORS, INTENTS, LANGUAGES, SCENARIOS, load

MIN_POOL = {"intent": 40, "indicator_positive": 30, "scenario": 25, "language": 80, "channel": 40,
            "anomaly_present": 20, "anomaly_not_assessable": 10, "distinct_vendors": 30, "max_share_per_vendor": 0.05}


def labels_of(r: dict) -> tuple[dict, str]:
    if r.get("gold"):
        return r["gold"], "human_gold"
    return r["proposed_labels"], "proposed"


def analyse(rows: list[dict]) -> dict:
    L = [labels_of(r) for r in rows]
    basis = dict(Counter(b for _, b in L))
    lab = [l for l, _ in L]

    def gap(counts: dict, keys, minimum) -> dict:
        return {k: {"have": counts.get(k, 0), "need_additional": max(0, minimum - counts.get(k, 0))} for k in keys}

    vendors = Counter(r["groups"]["vendor_key"] or "(no vendor record)" for r in rows)
    out = {
        "records": len(rows), "label_basis": basis, "minimums": MIN_POOL,
        "intent": gap(Counter(l["intent"] for l in lab), INTENTS, MIN_POOL["intent"]),
        "indicators": gap(Counter(i for l in lab for i in l["indicators"]), INDICATORS, MIN_POOL["indicator_positive"]),
        "scenario": gap(Counter(l["scenario"] for l in lab), SCENARIOS, MIN_POOL["scenario"]),
        "language": gap(Counter(r["language"] for r in rows), LANGUAGES, MIN_POOL["language"]),
        "channel": gap(Counter(r["channel"] for r in rows), CHANNELS, MIN_POOL["channel"]),
        "case_assessment": dict(Counter(l["case_assessment"] for l in lab)),
        "context_anomalies": {a: {"present": sum(l["context_anomalies"][a] == "present" for l in lab),
                                  "absent": sum(l["context_anomalies"][a] == "absent" for l in lab),
                                  "not_assessable": sum(l["context_anomalies"][a] == "not_assessable" for l in lab)}
                              for a in CONTEXT_ANOMALIES},
        "vendors": {"distinct": len([v for v in vendors if v != "(no vendor record)"]), "largest_named_share": round(max([v for k, v in vendors.items() if k != "(no vendor record)"] or [0]) / len(rows), 3),
                    "counts": dict(vendors.most_common())},
        "sender_domains_distinct": len({r["groups"]["sender_domain"] for r in rows}),
        "templates_distinct": len({r["groups"]["template_id"] for r in rows}),
        "needs_more_context": {
            "no_vendor_record": sum(not (r["context"].get("vendor") or {}).get("verified_domains") for r in rows),
            "no_invoice_record": sum("invoice" not in r["context"] for r in rows),
            "no_payment_history": sum("payment_history" not in r["context"] for r in rows),
            "bank_change_without_verification_log": sum("proposed_beneficiary" in r["context"] and "verification" not in r["context"]
                                                        for r in rows)},
    }
    out["missing_entirely"] = {k: [x for x, v in out[k].items() if v["have"] == 0]
                               for k in ("intent", "indicators", "scenario", "language", "channel")}
    out["below_minimum"] = {k: [x for x, v in out[k].items() if v["need_additional"] > 0]
                            for k in ("intent", "indicators", "scenario", "language", "channel")}
    out["sufficient_for_first_experiment"] = not any(out["below_minimum"].values()) and len(vendors) >= MIN_POOL["distinct_vendors"]
    return out


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--pool", type=Path, required=True)
    ap.add_argument("--out", type=Path)
    a = ap.parse_args()
    rep = analyse(load(a.pool))
    text = json.dumps(rep, indent=2)
    if a.out:
        a.out.write_text(text + "\n")
    print(text)


if __name__ == "__main__":
    main()
