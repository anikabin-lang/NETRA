"""Leakage-free group splitting and leakage audit.

Records that share ANY value of the chosen group keys (template, scenario family,
lineage = parent/paraphrase/translation chain, vendor, sender domain, campaign), or
that are near-duplicates (MinHash/Jaccard, optional), are joined into one connected
component with union-find. Whole components are assigned to folds, so no template,
family, lineage, vendor, domain, campaign or near-duplicate text crosses folds.

The locked test is NOT produced here: it is written separately by humans (gold/blind/,
see EVALUATION_PROTOCOL.md). Its custodian runs `audit` against the pool at sealing time.

Usage:
  python -m netra_gold.split assign FILE.jsonl --keys template_id,lineage_id,vendor_key \
      --ratios train=0.8,validation=0.2 --near-dup 0.8 --out assignment.json
  python -m netra_gold.split audit FILE.jsonl [FILE2.jsonl] --fold-field tier --near-dup 0.8 --out audit.json
`assign` writes an id->fold assignment; it never edits records (tiers that require gold
can only be set once gold exists).
"""

from __future__ import annotations

import argparse
import json
import random
from collections import Counter, defaultdict
from pathlib import Path

from .dedup import near_duplicates, record_text

ALL_KEYS = ("template_id", "scenario_family", "lineage_id", "vendor_key", "sender_domain", "campaign_id")


class UnionFind:
    def __init__(self, items):
        self.p = {i: i for i in items}

    def find(self, x):
        while self.p[x] != x:
            self.p[x] = self.p[self.p[x]]
            x = self.p[x]
        return x

    def union(self, a, b):
        ra, rb = self.find(a), self.find(b)
        if ra != rb:
            self.p[max(ra, rb)] = min(ra, rb)


def group_value(r: dict, key: str):
    g = r.get("groups") or {}
    if key in g:
        return g[key]
    prov = r.get("provenance") or {}
    if key == "scenario_family":  # v1 gold drafts / legacy synthetic (netra_bec.synth)
        return r.get("scenario_family") or r.get("scenario_id") or prov.get("template_family")
    if key == "template_id":
        return r.get("template_origin") or r.get("template_id") or prov.get("template_family")
    return None


def components(records: list[dict], keys: tuple[str, ...], near_dup: float | None = None) -> dict[str, list[str]]:
    ids = [r["id"] for r in records]
    uf = UnionFind(ids)
    for key in keys:
        first: dict = {}
        for r in records:
            v = group_value(r, key)
            if v is None:
                continue
            if (key, v) in first:
                uf.union(first[(key, v)], r["id"])
            else:
                first[(key, v)] = r["id"]
    if near_dup:
        for p in near_duplicates([(r["id"], record_text(r)) for r in records], near_dup)["near_duplicate_pairs"]:
            uf.union(p["a"], p["b"])
    comps: dict[str, list[str]] = defaultdict(list)
    for i in ids:
        comps[uf.find(i)].append(i)
    return dict(comps)


def assign(records: list[dict], keys, ratios: dict[str, float], near_dup=None, seed=13) -> dict:
    comps = components(records, keys, near_dup)
    n = len(records)
    order = list(comps.values())
    random.Random(seed).shuffle(order)
    order.sort(key=len, reverse=True)
    sizes = {f: 0 for f in ratios}
    fold_of = {}
    for comp in order:
        f = max(ratios, key=lambda k: ratios[k] * n - sizes[k])  # largest remaining deficit
        sizes[f] += len(comp)
        for i in comp:
            fold_of[i] = f
    by_id = {r["id"]: r for r in records}
    largest = max(len(c) for c in comps.values())
    warnings = []
    if largest > 0.5 * n:
        warnings.append(f"largest component holds {largest}/{n} records: these keys cannot produce a group split")
    per_fold = {}
    for f in ratios:
        rs = [by_id[i] for i, g in fold_of.items() if g == f]
        scen = Counter(scenario_of(r) for r in rs)
        per_fold[f] = {"records": len(rs), "language": dict(Counter(r["language"] for r in rs)), "scenario": dict(scen)}
    all_scen = {scenario_of(r) for r in records}
    for f, info in per_fold.items():
        missing = sorted(all_scen - set(info["scenario"]))
        if missing:
            warnings.append(f"fold {f} has no examples of scenarios {missing}")
    return {"keys": list(keys), "near_dup_threshold": near_dup, "seed": seed, "ratios": ratios,
            "components": len(comps), "largest_component": largest, "per_fold": per_fold, "warnings": warnings,
            "assignment": fold_of}


def scenario_of(r: dict) -> str:
    for k in ("gold", "proposed_labels", "suggested_labels"):
        v = r.get(k)
        if v:
            return v.get("scenario") or v.get("scenario_category")
    return r.get("label", "unknown")


def audit(records: list[dict], fold_of: dict[str, str], keys=ALL_KEYS, near_dup: float | None = 0.8) -> dict:
    """Every group-key value and near-duplicate pair that crosses folds is leakage."""
    shared = {}
    for key in keys:
        folds_by_value: dict = defaultdict(set)
        for r in records:
            v = group_value(r, key)
            if v is not None:
                folds_by_value[v].add(fold_of[r["id"]])
        cross = {v: sorted(f) for v, f in folds_by_value.items() if len(f) > 1}
        shared[key] = {"values": len(folds_by_value), "values_crossing_folds": len(cross),
                       "examples": dict(list(cross.items())[:5])}
    nd = None
    if near_dup:
        res = near_duplicates([(r["id"], record_text(r)) for r in records], near_dup)
        cross = [p for p in res["near_duplicate_pairs"] if fold_of[p["a"]] != fold_of[p["b"]]]
        exact = [g for g in res["exact_duplicate_groups"] if len({fold_of[i] for i in g}) > 1]
        nd = {"threshold": near_dup, "pairs_total": len(res["near_duplicate_pairs"]), "pairs_crossing_folds": len(cross),
              "exact_groups_crossing_folds": len(exact), "examples": cross[:5]}
    leak = any(v["values_crossing_folds"] for v in shared.values()) or bool(nd and (nd["pairs_crossing_folds"] or nd["exact_groups_crossing_folds"]))
    return {"records": len(records), "folds": dict(Counter(fold_of.values())), "group_keys": shared,
            "near_duplicates": nd, "leakage_found": leak}


def _read(paths):
    rows = []
    for p in paths:
        rows += [json.loads(l) for l in Path(p).read_text(encoding="utf-8").splitlines() if l.strip()]
    return rows


def main() -> None:
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    s1 = sub.add_parser("assign")
    s1.add_argument("files", nargs="+")
    s1.add_argument("--keys", default="template_id,lineage_id,vendor_key,sender_domain,campaign_id")
    s1.add_argument("--ratios", default="train=0.8,validation=0.2")
    s1.add_argument("--near-dup", type=float, default=0.8)
    s1.add_argument("--seed", type=int, default=13)
    s1.add_argument("--out", type=Path, required=True)
    s2 = sub.add_parser("audit")
    s2.add_argument("files", nargs="+")
    s2.add_argument("--fold-field", default="tier", help="record field holding the fold (tier, split)")
    s2.add_argument("--assignment", type=Path, help="use an id->fold assignment JSON instead of a field")
    s2.add_argument("--keys", default=",".join(ALL_KEYS))
    s2.add_argument("--near-dup", type=float, default=0.8)
    s2.add_argument("--out", type=Path)
    a = ap.parse_args()
    for f in a.files:
        if "/blind/" in str(Path(f).resolve()) and a.cmd == "assign":
            raise SystemExit("blind files are never split; the locked test is authored separately")
    rows = _read(a.files)
    if a.cmd == "assign":
        ratios = {k: float(v) for k, v in (x.split("=") for x in a.ratios.split(","))}
        rep = assign(rows, tuple(a.keys.split(",")), ratios, a.near_dup or None, a.seed)
        a.out.write_text(json.dumps(rep, indent=2, ensure_ascii=False) + "\n")
        print(json.dumps({k: v for k, v in rep.items() if k != "assignment"}, indent=2, ensure_ascii=False))
    else:
        fold_of = (json.loads(a.assignment.read_text())["assignment"] if a.assignment
                   else {r["id"]: r.get(a.fold_field) for r in rows})
        rep = audit(rows, fold_of, tuple(a.keys.split(",")), a.near_dup or None)
        text = json.dumps(rep, indent=2, ensure_ascii=False)
        if a.out:
            a.out.write_text(text + "\n")
        print(text)


if __name__ == "__main__":
    main()
