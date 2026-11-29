"""Blind-test isolation for NFMD Gold v1.

The blind test lives in ml/gold/blind/ (data files git-ignored). It is:
  - human-authored and double-reviewed (enforced by schema.py);
  - SEALED: `seal` writes MANIFEST.json (SHA-256, record count, label counts),
    which is committed, so any later edit is detectable;
  - READ ONLY through `load_blind_for_final_evaluation`, which requires an explicit
    confirmation, verifies the seal, and appends an entry to ACCESS_LOG.jsonl.

Training, validation, threshold tuning and prompt design must never read it.
`assert_not_blind` is called by every training/selection loader.

Usage:
    python -m netra_gold.blind seal   --file gold/blind/nfmd-gold-v1-blind.jsonl
    python -m netra_gold.blind verify --file gold/blind/nfmd-gold-v1-blind.jsonl
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import subprocess
from collections import Counter
from datetime import datetime, timezone
from pathlib import Path

from .schema import load

BLIND_DIR = Path(__file__).resolve().parents[1] / "gold" / "blind"
MANIFEST = BLIND_DIR / "MANIFEST.json"
ACCESS_LOG = BLIND_DIR / "ACCESS_LOG.jsonl"
CONFIRM_ENV = "NETRA_BLIND_EVAL_CONFIRM"
CONFIRM_VALUE = "FINAL_EVALUATION_ONLY"


class BlindAccessError(PermissionError):
    pass


def sha256(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def assert_not_blind(rows: list[dict], purpose: str) -> None:
    """Refuse to use blind-test records for training, selection or tuning."""
    bad = [r["id"] for r in rows if r.get("split") == "blind_test"]
    if bad:
        raise BlindAccessError(f"{purpose}: {len(bad)} blind_test record(s) must not be used here (e.g. {bad[0]})")


def seal(path: Path) -> dict:
    rows = load(path)
    if not rows or any(r["split"] != "blind_test" for r in rows):
        raise BlindAccessError("a blind file must contain only blind_test records")
    manifest = {
        "file": path.name, "sha256": sha256(path), "records": len(rows),
        "case_assessment": dict(Counter(r["gold"]["case_assessment"] for r in rows)),
        "languages": dict(Counter(r["language"] for r in rows)),
        "review_status": dict(Counter(r["review_status"] for r in rows)),
        "sealed_at": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
    }
    MANIFEST.write_text(json.dumps(manifest, indent=2) + "\n")
    return manifest


def verify(path: Path) -> dict:
    if not MANIFEST.exists():
        raise BlindAccessError("blind test is not sealed (no MANIFEST.json)")
    m = json.loads(MANIFEST.read_text())
    if m["file"] != path.name or m["sha256"] != sha256(path):
        raise BlindAccessError("blind test file does not match the sealed manifest (modified after sealing?)")
    return m


def load_blind_for_final_evaluation(path: Path, purpose: str, systems: list[str]) -> list[dict]:
    if os.environ.get(CONFIRM_ENV) != CONFIRM_VALUE:
        raise BlindAccessError(f"set {CONFIRM_ENV}={CONFIRM_VALUE} to confirm this is a final, pre-registered evaluation")
    verify(path)
    try:
        commit = subprocess.run(["git", "rev-parse", "--short", "HEAD"], capture_output=True, text=True, check=False).stdout.strip()
    except OSError:
        commit = None
    with ACCESS_LOG.open("a") as fh:
        fh.write(json.dumps({"at": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"), "purpose": purpose,
                             "systems": systems, "git_head": commit}) + "\n")
    return load(path)


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("command", choices=["seal", "verify"])
    ap.add_argument("--file", type=Path, required=True)
    a = ap.parse_args()
    print(json.dumps(seal(a.file) if a.command == "seal" else verify(a.file), indent=2))


if __name__ == "__main__":
    main()
