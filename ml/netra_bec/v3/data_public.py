"""Ingest MeAJOR v2.0 (Zenodo 10.5281/zenodo.18471483, CC BY 4.0) for Task A.

  python -m netra_bec.v3.data_public --src data/public/meajor-2.0 --out data/netra-bec-v3/phishing

Outputs (git-ignored): train/validation/test_in_source/test_heldout_source JSONL with
provenance, plus manifest.json (checksums, counts, split design). No content is printed.

Split design (leakage-aware):
- `trec7` is held out entirely (source-held-out test).
- trec5 + trec6 are split 80/10/10 by connected GROUPS: rows sharing a normalised-text hash
  (exact duplicates) or a pseudonymised sender hash are kept in one split.
- Exact duplicates are collapsed to one representative per group *within* each split.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import random
from collections import Counter, defaultdict
from pathlib import Path

import pandas as pd

from .text import PREPROCESSING_VERSION, phishing_view

ZENODO = {"record": "https://zenodo.org/records/18471483", "doi": "10.5281/zenodo.18471483", "version": "2.0",
          "licence": "CC-BY-4.0", "file": "meajor_cleaned_preprocessed.parquet.gzip",
          "md5": "78e397ad8447bcdba5a98097921ba8bd",
          "attribution": "Cardoso, F., Vitorino, J., Mendes, P., Maia, E., Praça, I. MeAJOR: Merged email Assets from Joint "
                         "Open-source Repositories (v2.0). Zenodo, 2026. doi:10.5281/zenodo.18471483. CC BY 4.0."}
HELDOUT = "trec7"


def find(p, x):
    while p[x] != x:
        p[x] = p[p[x]]
        x = p[x]
    return x


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--src", type=Path, required=True)
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--seed", type=int, default=20261129)
    a = ap.parse_args()
    f = a.src / ZENODO["file"]
    md5 = hashlib.md5(f.read_bytes()).hexdigest()
    if md5 != ZENODO["md5"]:
        raise SystemExit(f"checksum mismatch {md5}")
    df = pd.read_parquet(f)
    n_raw = len(df)
    df = df[df.label.notna() & df.source.notna() & df.body.notna()].reset_index(drop=True)
    dropped = n_raw - len(df)
    texts = [phishing_view(s if isinstance(s, str) else "", b) for s, b in zip(df.subject, df.body)]
    norm_hash = [hashlib.sha1(" ".join(t.lower().split()).encode()).hexdigest() for t in texts]
    empty = [i for i, t in enumerate(texts) if len(t) < 3]
    # union-find over exact text hash and pseudonymised sender
    parent = list(range(len(df)))
    first: dict = {}
    for i, (h, snd) in enumerate(zip(norm_hash, df.sender.fillna(""))):
        for key in (("h", h), ("s", snd) if snd and snd != "nan" else None):
            if key is None:
                continue
            if key in first:
                ra, rb = find(parent, first[key]), find(parent, i)
                if ra != rb:
                    parent[max(ra, rb)] = min(ra, rb)
            else:
                first[key] = i
    comp = [find(parent, i) for i in range(len(df))]
    comps = defaultdict(list)
    for i, c in enumerate(comp):
        comps[c].append(i)
    rng = random.Random(a.seed)
    split: dict[int, str] = {}
    cross_dropped = 0
    insrc = []
    for c, m in comps.items():
        if any(df.source[i] == HELDOUT for i in m):
            # A group touching the held-out source goes to the held-out test; its non-held-out members are
            # dropped so that no group spans the source boundary.
            for i in m:
                if df.source[i] == HELDOUT:
                    split[i] = "test_heldout_source"
                else:
                    split[i] = "dropped"
                    cross_dropped += 1
        else:
            insrc.append(c)
    # Stratified greedy fill by each group's majority label: train 80%, validation 10%, test 10%.
    for lab in (0.0, 1.0):
        cs = [c for c in insrc if (sum(df.label[i] for i in comps[c]) / len(comps[c]) >= 0.5) == (lab == 1.0)]
        total = sum(len(comps[c]) for c in cs)
        targets = {"train": 0.8 * total, "validation": 0.1 * total, "test_in_source": 0.1 * total}
        fill = Counter()
        for c in sorted(cs, key=lambda c: (-len(comps[c]), rng.random())):
            s = max(targets, key=lambda k: targets[k] - fill[k])
            fill[s] += len(comps[c])
            for i in comps[c]:
                split[i] = s
    a.out.mkdir(parents=True, exist_ok=True)
    seen = defaultdict(set)
    rows = defaultdict(list)
    collapsed = 0
    for i in range(len(df)):
        if i in empty:
            continue
        s = split[i]
        if s == "dropped":
            continue
        if norm_hash[i] in seen[s]:
            collapsed += 1
            continue
        seen[s].add(norm_hash[i])
        rows[s].append({"id": f"meajor-{i}", "text": texts[i], "label": "phishing" if df.label[i] == 1 else "benign",
                        "source": df.source[i], "language": df.language[i], "group": f"g{comp[i]}",
                        "provenance": {"dataset": "MeAJOR", "version": ZENODO["version"], "row": int(i), "licence": "CC-BY-4.0"}})
    for s, r in rows.items():
        (a.out / f"{s}.jsonl").write_text("".join(json.dumps(x, ensure_ascii=False) + "\n" for x in r), encoding="utf-8")
    # leakage check: no group or text hash in two splits
    g_splits = defaultdict(set)
    h_splits = defaultdict(set)
    for s, r in rows.items():
        for x in r:
            g_splits[x["group"]].add(s)
            h_splits[hashlib.sha1(" ".join(x["text"].lower().split()).encode()).hexdigest()].add(s)
    sizes = sorted((len(m) for m in comps.values()), reverse=True)
    manifest = {
        "dataset": ZENODO, "sha256": hashlib.sha256(f.read_bytes()).hexdigest(), "md5_verified": True,
        "preprocessing": PREPROCESSING_VERSION, "input_view": "subject + body (headers excluded: sender_domain leaks source/label)",
        "rows_raw": n_raw, "rows_dropped_missing_label_or_body": dropped, "rows_dropped_empty_text": len(empty),
        "duplicates_collapsed_within_split": collapsed,
        "rows_dropped_in_groups_spanning_heldout_source": cross_dropped,
        "groups": len(comps), "largest_groups": sizes[:5],
        "split_design": "trec7 = source-held-out test (groups touching trec7 go there; their trec5/6 members are dropped); trec5+trec6 split 80/10/10 by connected groups (text hash + sender hash), stratified by group majority label",
        "splits": {s: {"rows": len(r), "label": dict(Counter(x["label"] for x in r)), "source": dict(Counter(x["source"] for x in r))}
                   for s, r in sorted(rows.items())},
        "leakage": {"groups_in_multiple_splits": sum(len(v) > 1 for v in g_splits.values()),
                    "text_hashes_in_multiple_splits": sum(len(v) > 1 for v in h_splits.values())},
        "label_semantics": "MeAJOR label 1 ('phishing') is dominated by TREC spam; it is a spam/phishing signal, not BEC detection",
    }
    (a.out / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")
    print(json.dumps({k: manifest[k] for k in ("rows_raw", "rows_dropped_missing_label_or_body", "rows_dropped_empty_text",
                                                "duplicates_collapsed_within_split", "rows_dropped_in_groups_spanning_heldout_source", "groups", "largest_groups", "splits", "leakage")}, indent=2))


if __name__ == "__main__":
    main()
