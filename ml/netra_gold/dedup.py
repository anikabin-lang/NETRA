"""Exact and near-duplicate detection (MinHash + LSH, verified with exact Jaccard).

Normalisation: lowercase, digits masked to 0, whitespace collapsed, so records that
differ only in amounts, IDs or dates are still caught. Pure Python + numpy.

Usage:
    python -m netra_gold.dedup FILE.jsonl [FILE2.jsonl ...] --threshold 0.8 --out report.json
Records may be NFMD Gold records (message.body) or legacy synthetic records (text).
"""

from __future__ import annotations

import argparse
import hashlib
import json
import re
from collections import defaultdict
from pathlib import Path

import numpy as np

_PRIME = (1 << 61) - 1


def normalise(text: str) -> str:
    return re.sub(r"\s+", " ", re.sub(r"\d", "0", text.lower())).strip()


def shingles(text: str, k: int = 5) -> set[str]:
    t = normalise(text)
    return {t[i:i + k] for i in range(max(1, len(t) - k + 1))}


def jaccard(a: set[str], b: set[str]) -> float:
    return len(a & b) / len(a | b) if a or b else 1.0


def record_text(r: dict) -> str:
    if "message" in r:
        m = r["message"]
        return "\n".join(x for x in (m.get("subject"), m.get("body")) if x)
    return r["text"]


class MinHasher:
    def __init__(self, num_perm: int = 64, seed: int = 1):
        rng = np.random.default_rng(seed)
        self.a = rng.integers(1, _PRIME, num_perm, dtype=np.uint64)
        self.b = rng.integers(0, _PRIME, num_perm, dtype=np.uint64)

    def signature(self, sh: set[str]) -> np.ndarray:
        hv = np.array([int.from_bytes(hashlib.blake2b(s.encode(), digest_size=8).digest(), "little") % _PRIME for s in sh],
                      dtype=np.uint64)
        # (a*h + b) mod p, computed in Python ints per permutation to avoid uint64 overflow.
        sig = np.empty(len(self.a), dtype=np.uint64)
        for i, (a, b) in enumerate(zip(self.a.tolist(), self.b.tolist())):
            sig[i] = min((a * int(h) + b) % _PRIME for h in hv.tolist())
        return sig


def near_duplicates(items: list[tuple[str, str]], threshold: float = 0.8, num_perm: int = 64, bands: int = 16) -> dict:
    """items: [(id, text)]. Returns exact duplicate groups and verified near-duplicate pairs."""
    exact: dict[str, list[str]] = defaultdict(list)
    for rid, text in items:
        exact[hashlib.sha256(normalise(text).encode()).hexdigest()].append(rid)
    mh = MinHasher(num_perm)
    rows = num_perm // bands
    sh = {rid: shingles(text) for rid, text in items}
    buckets: dict[tuple, list[str]] = defaultdict(list)
    for rid, _ in items:
        sig = mh.signature(sh[rid])
        for b in range(bands):
            buckets[(b, tuple(sig[b * rows:(b + 1) * rows].tolist()))].append(rid)
    candidates = set()
    for ids in buckets.values():
        if 1 < len(ids) < 500:
            for i in range(len(ids)):
                for j in range(i + 1, len(ids)):
                    candidates.add(tuple(sorted((ids[i], ids[j]))))
    pairs = []
    for a, b in candidates:
        s = jaccard(sh[a], sh[b])
        if s >= threshold:
            pairs.append({"a": a, "b": b, "jaccard": round(s, 3)})
    return {"exact_duplicate_groups": [g for g in exact.values() if len(g) > 1],
            "near_duplicate_pairs": sorted(pairs, key=lambda p: -p["jaccard"]), "threshold": threshold,
            "candidates_checked": len(candidates)}


def cross_split_report(records: list[dict], threshold: float = 0.8) -> dict:
    """Near-duplicates whose members fall in DIFFERENT splits (leakage)."""
    split_of = {r["id"]: r.get("split") for r in records}
    res = near_duplicates([(r["id"], record_text(r)) for r in records], threshold)
    cross = [p for p in res["near_duplicate_pairs"] if split_of[p["a"]] != split_of[p["b"]]]
    exact_cross = [g for g in res["exact_duplicate_groups"] if len({split_of[i] for i in g}) > 1]
    return {"records": len(records), "threshold": threshold,
            "near_duplicate_pairs_total": len(res["near_duplicate_pairs"]),
            "near_duplicate_pairs_cross_split": len(cross), "cross_split_examples": cross[:10],
            "exact_duplicate_groups_total": len(res["exact_duplicate_groups"]),
            "exact_duplicate_groups_cross_split": len(exact_cross)}


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("files", nargs="+", type=Path)
    ap.add_argument("--threshold", type=float, default=0.8)
    ap.add_argument("--out", type=Path)
    a = ap.parse_args()
    records = []
    for f in a.files:
        for line in f.read_text(encoding="utf-8").splitlines():
            if line.strip():
                records.append(json.loads(line))
    rep = cross_split_report(records, a.threshold)
    text = json.dumps(rep, indent=2, ensure_ascii=False)
    if a.out:
        a.out.parent.mkdir(parents=True, exist_ok=True)
        a.out.write_text(text + "\n")
    print(text)


if __name__ == "__main__":
    main()
