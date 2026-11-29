"""Field-level reliability for NETRA-Vision (base vs adapter) with Wilson 95% intervals.

Usage (from ml/): .venv/bin/python vision/reliability.py reports/netra-vision-v0.1/test60_comparison.json \
                     --out reports/netra-vision-v0.1/field_reliability.json

Reads compare_vision.py output (60 held-out synthetic images). Invoice number and
amount are NOT part of this task's prompt, so they are reported as not evaluated.
"""

from __future__ import annotations

import argparse
import json
import math
from pathlib import Path

POLICY = {
    "document_type": "informational only",
    "ifsc": "use only after deterministic normalisation and checks against verified vendor records",
    "requests_bank_change": "a hint for routing; never suppresses rule-based or human checks",
    "bank_account": "NEVER trusted: independent OCR or manual verification required; compared by fingerprint with verified records",
}


def wilson(k: int, n: int, z: float = 1.96) -> tuple[float, float]:
    if n == 0:
        return (float("nan"), float("nan"))
    p = k / n
    d = 1 + z * z / n
    c = (p + z * z / (2 * n)) / d
    h = z * math.sqrt(p * (1 - p) / n + z * z / (4 * n * n)) / d
    return (round(c - h, 3), round(c + h, 3))


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("comparison", type=Path)
    ap.add_argument("--out", type=Path, required=True)
    a = ap.parse_args()
    c = json.loads(a.comparison.read_text())
    n = c["n_images"]
    fields = {}
    for f, policy in POLICY.items():
        row = {"policy": policy, "paired": c["fields"][f]}
        for sys in ("base", "adapter"):
            acc = c[sys]["field_exact_match"][f]
            k = round(acc * n)
            row[sys] = {"accuracy": acc, "wilson95": wilson(k, n), "errors": c[sys]["errors"][f]}
        fields[f] = row
    out = {"n_images": n, "status": "Trained + Evaluated on synthetic rendered images; not human-reviewed, not validated",
           "fields": fields,
           "not_evaluated": {"invoice_number": "not in the v0.1 extraction prompt", "invoice_amount": "not in the v0.1 extraction prompt"},
           "conclusion": "Adapter improves document type, IFSC formatting and bank-change detection but degrades account-number "
                         "reading; it is not generally superior and is not adopted for beneficiary extraction (D-033)."}
    a.out.write_text(json.dumps(out, indent=2) + "\n")
    for f, r in fields.items():
        print(f"{f:22s} base {r['base']['accuracy']:.3f} {r['base']['wilson95']}  adapter {r['adapter']['accuracy']:.3f} {r['adapter']['wilson95']}  p={r['paired']['mcnemar_p']}")


if __name__ == "__main__":
    main()
