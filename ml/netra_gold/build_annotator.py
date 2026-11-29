"""Build the offline annotation page with the v2 taxonomy inlined.

Usage: python -m netra_gold.build_annotator --out gold/annotator/annotator.html
The page has a CSP with connect-src 'none' (no network), never shows proposed labels,
renders record content with textContent only, and downloads labels as JSONL for
`python -m netra_gold.annotation_io import` or `python -m netra_gold.calibration import`.
`build(packet)` embeds one reviewer's (or the adjudicator's) tasks and locks the ID.
"""

from __future__ import annotations

import argparse
import json
from pathlib import Path

HERE = Path(__file__).parent
FORBIDDEN_TASK_KEYS = ("proposed_labels", "suggested_labels", "gold", "annotations", "groups", "origin", "scenario_family")


def _js(obj) -> str:
    return json.dumps(obj, ensure_ascii=False).replace("</", "<\\/")


def build(packet: dict | None = None) -> str:
    if packet is not None:
        for t in packet["tasks"]:
            leaked = [k for k in FORBIDDEN_TASK_KEYS if k in t]
            if leaked:
                raise ValueError(f"task {t.get('id')} carries {leaked}: never embed labels or family names in a packet")
    tax = json.loads((HERE / "taxonomy_v2.json").read_text(encoding="utf-8"))
    html = (HERE / "annotator_template.html").read_text(encoding="utf-8")
    return html.replace("__TAXONOMY__", _js(tax)).replace("__PACKET__", _js(packet) if packet else "null")


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", type=Path, required=True)
    a = ap.parse_args()
    a.out.parent.mkdir(parents=True, exist_ok=True)
    a.out.write_text(build(), encoding="utf-8")
    print(f"wrote {a.out}")


if __name__ == "__main__":
    main()
