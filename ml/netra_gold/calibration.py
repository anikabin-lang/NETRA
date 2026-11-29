"""Calibration round workflow (taxonomy v2): select -> packets -> import x2 -> adjudication packet
-> adjudicate -> report. Every step appends to the batch AUDIT_LOG.jsonl.

  python -m netra_gold.calibration select   --drafts gold/drafts/nfmd-v2-drafts.jsonl --batch-dir calibration/calib-01
  python -m netra_gold.calibration packets  --batch-dir calibration/calib-01
  python -m netra_gold.calibration import   --batch-dir ... --reviewer REVIEWER_01 --submission submission-REVIEWER_01.jsonl
  python -m netra_gold.calibration status   --batch-dir ...
  python -m netra_gold.calibration adjudication-packet --batch-dir ...
  python -m netra_gold.calibration adjudicate --batch-dir ... --adjudicator ADJUDICATOR_01 --submission adjudication-ADJUDICATOR_01.jsonl
  python -m netra_gold.calibration report   --batch-dir ...

Guarantees (enforced, tested):
- packets contain message + context only: never proposed labels, family names, other reviews;
- a reviewer can submit once; submissions must be complete, belong to that reviewer's packet,
  contain no duplicate or foreign ids;
- the adjudication packet can only be built after BOTH reviewers submitted, and contains only
  disagreement records (reviews shown as Review A/B, order randomised per record);
- original annotations are never modified: every write verifies they are byte-identical;
  adjudication is stored in `gold` (decided_by=adjudication) plus `adjudication_detail`;
- the batch is a calibration set: it must never be used as the locked test.
The tooling never fabricates annotations; agreement figures exist only after real submissions.
"""

from __future__ import annotations

import argparse
import copy
import hashlib
import json
import random
import re
from collections import Counter
from datetime import datetime, timezone
from pathlib import Path

from . import annotation_io as aio
from .build_annotator import build
from .dedup import jaccard, record_text, shingles
from .schema_v2 import (ANNOTATOR_ID, CONTEXT_ANOMALIES, INDICATORS, INTENTS, LABEL_HEADS, SCENARIOS, check_labels, load, same_labels, validate_file_level, validate_record)

BATCH = "calib-01"
REVIEWERS = ("REVIEWER_01", "REVIEWER_02")
ADJUDICATOR = "ADJUDICATOR_01"
# Records per scenario family (generator metadata, not labels). Sums to 30.
ALLOCATION = {
    "BANKCHG-VERIFIED": 2, "BANKCHG-UNVERIFIED": 2, "BANKCHG-LOOKALIKE": 2, "BANKCHG-NOCONTEXT": 2,
    "CONTACT-FRAUD": 2, "CONTACT-LEGIT": 2, "EXEC-FRAUD": 2, "EXEC-LEGIT": 2,
    "INVOICE-LEGIT": 2, "INVOICE-DUPLICATE": 2, "INVOICE-REVISED": 2,
    "PHISH": 2, "ITNOTICE-LEGIT": 1, "ONBOARDING": 2, "GENERAL": 1, "REMINDER-LEGIT": 2,
}
LANG_TARGET = {"en": 12, "hi-Latn": 11, "hi": 7}
SEED = 20261129


def now() -> str:
    return datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def sha(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def write_jsonl(path: Path, rows: list[dict]) -> None:
    path.write_text("".join(json.dumps(r, ensure_ascii=False) + "\n" for r in rows), encoding="utf-8")


def log(batch_dir: Path, op: str, actor: str, **details) -> None:
    pool = batch_dir / "pool.jsonl"
    entry = {"at": now(), "op": op, "actor": actor, "pool_sha256": sha(pool) if pool.exists() else None, **details}
    with (batch_dir / "AUDIT_LOG.jsonl").open("a", encoding="utf-8") as f:
        f.write(json.dumps(entry, ensure_ascii=False) + "\n")


def manifest(batch_dir: Path) -> dict:
    return json.loads((batch_dir / "MANIFEST.json").read_text())


def save_manifest(batch_dir: Path, m: dict) -> None:
    (batch_dir / "MANIFEST.json").write_text(json.dumps(m, indent=2, ensure_ascii=False) + "\n")


# ---------------------------------------------------------------- selection
def select(drafts: list[dict], allocation=ALLOCATION, seed=SEED) -> list[dict]:
    rng = random.Random(seed)
    by_fam: dict[str, list[dict]] = {}
    for r in drafts:
        by_fam.setdefault(r["groups"]["scenario_family"], []).append(r)
    chosen: list[dict] = []
    langs, vendors, domains = Counter(), Counter(), Counter()
    sh = {r["id"]: shingles(record_text(r)) for r in drafts}
    for fam, k in allocation.items():
        pool = by_fam[fam][:]
        rng.shuffle(pool)
        picked: list[dict] = []
        for _ in range(k):
            def score(r):
                s = 3 * (vendors[r["groups"]["vendor_key"]] == 0) + (domains[r["groups"]["sender_domain"]] == 0)
                s += 2 * max(0, LANG_TARGET[r["language"]] - langs[r["language"]]) / LANG_TARGET[r["language"]]
                s -= 2 * (r["language"] in {p["language"] for p in picked})  # vary language inside a family
                s -= 5 * any(jaccard(sh[r["id"]], sh[p["id"]]) >= 0.8 for p in picked)
                return s
            best = max((r for r in pool if r not in picked), key=score)
            picked.append(best)
            langs[best["language"]] += 1
            vendors[best["groups"]["vendor_key"]] += 1
            domains[best["groups"]["sender_domain"]] += 1
        chosen += picked
    return chosen


def coverage(rows: list[dict]) -> dict:
    """Coverage by generator family and by PROPOSED (unverified) labels."""
    P = [r["proposed_labels"] for r in rows]
    anomalies = {a: dict(Counter(p["context_anomalies"][a] for p in P)) for a in CONTEXT_ANOMALIES}
    return {
        "records": len(rows), "basis": "generator metadata + Claude-proposed labels (verified=false); NOT human labels",
        "scenario_family": dict(Counter(r["groups"]["scenario_family"] for r in rows)),
        "language": dict(Counter(r["language"] for r in rows)), "channel": dict(Counter(r["channel"] for r in rows)),
        "distinct_named_vendors": len({r["groups"]["vendor_key"] for r in rows if r["groups"]["vendor_key"]}),
        "distinct_sender_domains": len({r["groups"]["sender_domain"] for r in rows}),
        "max_records_per_named_vendor": max(Counter(r["groups"]["vendor_key"] for r in rows if r["groups"]["vendor_key"]).values()),
        "records_without_vendor_record": sum(not r["groups"]["vendor_key"] for r in rows),
        "proposed_intent": {k: v for k in INTENTS if (v := sum(p["intent"] == k for p in P))},
        "proposed_intent_absent": [k for k in INTENTS if not any(p["intent"] == k for p in P)],
        "proposed_indicators": {k: v for k in INDICATORS if (v := sum(k in p["indicators"] for p in P))},
        "proposed_indicators_absent": [k for k in INDICATORS if not any(k in p["indicators"] for p in P)],
        "proposed_case_assessment": dict(Counter(p["case_assessment"] for p in P)),
        "proposed_scenario": dict(Counter(p["scenario"] for p in P)),
        "proposed_scenario_absent": [k for k in SCENARIOS if not any(p["scenario"] == k for p in P)],
        "proposed_context_anomalies": anomalies,
        "records_with_no_indicators": sum(not p["indicators"] for p in P),
    }


# ---------------------------------------------------------------- packets
def opaque_id(batch: str, rid: str) -> str:
    """Packet-facing id. Draft ids are ordered by family and the repo holds proposed labels for them,
    so reviewers only ever see an opaque id; the mapping lives in the coordinator's MANIFEST."""
    return f"{batch.upper()}-" + hashlib.sha256(f"{batch}:{rid}".encode()).hexdigest()[:8]


def task_of(r: dict, batch: str) -> dict:
    return {"id": opaque_id(batch, r["id"]), "language": r["language"], "channel": r["channel"], "message": r["message"], "context": r["context"]}


def packet_dir(batch_dir: Path, who: str) -> Path:
    return batch_dir / "packets" / who


def build_packets(batch_dir: Path) -> dict:
    rows = load(batch_dir / "pool.jsonl")
    m = manifest(batch_dir)
    out = {}
    for rv in m["reviewers"]:
        order = rows[:]
        random.Random(f"{m['batch']}:{rv}").shuffle(order)  # different order per reviewer
        d = packet_dir(batch_dir, rv)
        if d.exists() and any(d.iterdir()):
            raise SystemExit(f"{d} already exists; packets are built once")
        d.mkdir(parents=True)
        tasks = [task_of(r, m["batch"]) for r in order]
        pid = f"{m['batch']}-{rv}"
        (d / "annotate.html").write_text(build({"packet_id": pid, "mode": "review", "reviewer_id": rv, "tasks": tasks}), encoding="utf-8")
        write_jsonl(d / "tasks.jsonl", tasks)
        aio.export([r | {"id": opaque_id(m["batch"], r["id"])} for r in order], d / "tasks.csv", "csv", False, None)
        (d / "README.md").write_text(REVIEWER_README.format(rv=rv, n=len(tasks), batch=m["batch"]), encoding="utf-8")
        for doc in DOCS_FOR_REVIEWERS:  # repo-relative links would be dead (and point into the repo) in a packet
            text = re.sub(r"\[([^\]]+)\]\((?!https?:)[^)]+\)", r"\1", doc.read_text(encoding="utf-8"))
            (d / doc.name).write_text(text, encoding="utf-8")
        out[rv] = {"packet_id": pid, "files": {f.name: sha(f) for f in sorted(d.iterdir())}}
    m["packets"] = out
    m["opaque_ids"] = {opaque_id(m["batch"], r["id"]): r["id"] for r in rows}
    m["status"] = "packets_built"
    save_manifest(batch_dir, m)
    log(batch_dir, "packets", "tooling", packets={k: v["files"] for k, v in out.items()})
    return out


ML_DIR = Path(__file__).resolve().parents[1]
DOCS_FOR_REVIEWERS = (ML_DIR / "calibration" / "ANNOTATOR_INSTRUCTIONS.md", ML_DIR / "NETRA_ML_TAXONOMY.md")

REVIEWER_README = """# {batch}: review packet for {rv}

You are **{rv}**, one of two independent reviewers. {n} fictional records. Work **alone**: do not discuss records or
answers with anyone until both reviews are submitted. You will not see any machine suggestion or another person's
answers.

1. Read `ANNOTATOR_INSTRUCTIONS.md` and `NETRA_ML_TAXONOMY.md` in this folder first. Do not open the NETRA
   repository: it contains machine-proposed labels you must not see.
2. Open `annotate.html` in your own browser profile (it works offline and saves progress in this browser).
   Alternative: fill `tasks.csv` (indicators separated by `;`; every `ctx:` column = present/absent/not_assessable;
   context_sufficient and unclear_flag = yes/no).
3. Give every record every label. Add a short rationale. Tick "instructions unclear" when the guidelines did not let
   you decide, and say why.
4. Click **Download submission** (only possible when all records are complete) and send
   `submission-{rv}.jsonl` (or the CSV) to the batch coordinator. Do not send it to the other reviewer.
"""


# ---------------------------------------------------------------- import
def _preserved(before: list[dict], after: list[dict]) -> None:
    b = {r["id"]: r["annotations"] for r in before}
    for r in after:
        old = b[r["id"]]
        if json.dumps(r["annotations"][:len(old)], sort_keys=True) != json.dumps(old, sort_keys=True):
            raise SystemExit(f"{r['id']}: an existing annotation would change; refusing")


def read_submission(path: Path, expected_ids: set[str], who: str, packet_id: str, require_all=True) -> dict[str, dict]:
    if path.suffix == ".csv":
        labels = aio.read_labels(path)
        ids_in_file = [l.split(",", 1)[0] for l in path.read_text(encoding="utf-8-sig").splitlines()[1:] if l.strip()]
    else:
        lines = [json.loads(l) for l in path.read_text(encoding="utf-8").splitlines() if l.strip()]
        for d in lines:
            if d.get("annotator_id") != who:
                raise SystemExit(f"submission line for {d.get('id')} is by {d.get('annotator_id')!r}, not {who}")
            if d.get("packet_id") not in (None, packet_id):
                raise SystemExit(f"submission belongs to packet {d.get('packet_id')!r}, expected {packet_id}")
        ids_in_file = [d["id"] for d in lines]
        labels = aio.read_labels(path)
    dup = [k for k, v in Counter(ids_in_file).items() if v > 1]
    if dup:
        raise SystemExit(f"duplicate records in submission: {dup}")
    foreign = sorted(set(labels) - expected_ids)
    if foreign:
        raise SystemExit(f"records not in this packet: {foreign}")
    missing = sorted(expected_ids - set(labels))
    if require_all and missing:
        raise SystemExit(f"incomplete submission: {len(missing)} record(s) missing labels: {missing}")
    for rid, lab in labels.items():
        check_labels(lab, f"{rid}: ")
        if lab.get("unclear_flag") and not lab.get("unclear_note", "").strip():
            raise SystemExit(f"{rid}: unclear_flag set without unclear_note")
    return labels


def import_submission(batch_dir: Path, reviewer: str, submission: Path) -> dict:
    m = manifest(batch_dir)
    if reviewer not in m["reviewers"]:
        raise SystemExit(f"{reviewer} is not a registered reviewer of {m['batch']}")
    if reviewer in m.get("submissions", {}):
        raise SystemExit(f"{reviewer} already submitted (duplicate submission refused)")
    pool_path = batch_dir / "pool.jsonl"
    before = load(pool_path)
    rows = copy.deepcopy(before)
    labels = read_submission(submission, set(m["opaque_ids"]), reviewer, m["packets"][reviewer]["packet_id"])
    labels = {m["opaque_ids"][k]: v for k, v in labels.items()}
    rep = aio.import_annotations(rows, labels, reviewer, saw_proposals=False)
    _preserved(before, rows)
    for r in rows:
        validate_record(r)
    validate_file_level(rows)
    write_jsonl(pool_path, rows)
    stored = batch_dir / "submissions" / f"{reviewer}{submission.suffix}"
    stored.parent.mkdir(exist_ok=True)
    stored.write_bytes(submission.read_bytes())
    m.setdefault("submissions", {})[reviewer] = {"at": now(), "sha256": sha(stored), "records": rep["added"]}
    m["status"] = "all_reviews_submitted" if set(m["submissions"]) == set(m["reviewers"]) else "reviews_in_progress"
    save_manifest(batch_dir, m)
    log(batch_dir, "import_review", reviewer, submission_sha256=sha(stored), records=rep["added"],
        unclear_flags=sum(l.get("unclear_flag", False) for l in labels.values()))
    return rep | {"status": m["status"]}


# ---------------------------------------------------------------- adjudication
def disagreeing_heads(x: dict, y: dict) -> list[str]:
    out = [h for h in ("intent", "case_assessment", "scenario") if x[h] != y[h]]
    out += [f"indicator:{i}" for i in INDICATORS if (i in x["indicators"]) != (i in y["indicators"])]
    out += [f"ctx:{a}" for a in CONTEXT_ANOMALIES if x["context_anomalies"][a] != y["context_anomalies"][a]]
    return out


def _require_both(m: dict) -> None:
    if set(m.get("submissions", {})) != set(m["reviewers"]):
        raise SystemExit("both independent reviews must be submitted before adjudication")


def build_adjudication_packet(batch_dir: Path) -> dict:
    m = manifest(batch_dir)
    _require_both(m)
    pool_path = batch_dir / "pool.jsonl"
    before = load(pool_path)
    rows = copy.deepcopy(before)
    agree_rep = aio.agree(rows, batch_dir / "disagreements.csv")  # gold by agreement for full agreement only
    _preserved(before, rows)
    write_jsonl(pool_path, rows)
    dis = [r for r in rows if r.get("gold") is None and len(r["annotations"]) >= 2]
    tasks = []
    for r in dis:
        revs = [r["annotations"][0], r["annotations"][1]]
        random.Random(f"{m['batch']}:{r['id']}").shuffle(revs)
        t = task_of(r, m["batch"])
        t["reviews"] = [{"label": f"Review {k}", **{h: a[h] for h in (*LABEL_HEADS, "context_sufficient")},
                         "notes": a.get("notes", ""), "unclear_note": a.get("unclear_note", "")}
                        for k, a in zip("AB", revs)]
        tasks.append(t)
    d = packet_dir(batch_dir, m["adjudicator"])
    if d.exists() and any(d.iterdir()):
        raise SystemExit(f"{d} already exists")
    d.mkdir(parents=True)
    pid = f"{m['batch']}-{m['adjudicator']}"
    (d / "annotate.html").write_text(build({"packet_id": pid, "mode": "adjudicate", "reviewer_id": m["adjudicator"], "tasks": tasks}),
                                     encoding="utf-8")
    write_jsonl(d / "tasks.jsonl", tasks)
    m["adjudication_packet"] = {"packet_id": pid, "records": [m["opaque_ids"][t["id"]] for t in tasks], "files": {f.name: sha(f) for f in sorted(d.iterdir())}}
    m["status"] = "adjudication_pending" if tasks else "complete"
    save_manifest(batch_dir, m)
    log(batch_dir, "adjudication_packet", "tooling", disagreements=len(tasks), gold_by_agreement=agree_rep["gold_by_agreement_now"])
    return {"disagreements": len(tasks), "gold_by_agreement": agree_rep["gold_by_agreement_now"]}


def adjudicate(batch_dir: Path, adjudicator: str, submission: Path) -> dict:
    m = manifest(batch_dir)
    _require_both(m)
    if adjudicator != m["adjudicator"]:
        raise SystemExit(f"{adjudicator} is not the registered adjudicator")
    if "adjudication" in m:
        raise SystemExit("adjudication already imported (duplicate submission refused)")
    expected = {opaque_id(m["batch"], rid) for rid in m["adjudication_packet"]["records"]}
    labels = read_submission(submission, expected, adjudicator, m["adjudication_packet"]["packet_id"])
    labels = {m["opaque_ids"][k]: v for k, v in labels.items()}
    pool_path = batch_dir / "pool.jsonl"
    before = load(pool_path)
    rows = copy.deepcopy(before)
    rep = aio.adjudicate(rows, {k: v for k, v in labels.items()}, adjudicator)
    for r in rows:
        if r["id"] in labels:
            x, y = r["annotations"][0], r["annotations"][1]
            g = r["gold"]
            r["adjudication_detail"] = {"disagreed_heads": disagreeing_heads(x, y),
                                        "matches_annotation_of": [a["annotator_id"] for a in (x, y) if same_labels(a, g)],
                                        "unclear_flag": bool(labels[r["id"]].get("unclear_flag")),
                                        "unclear_note": labels[r["id"]].get("unclear_note", "")}
    _preserved(before, rows)
    for r in rows:
        validate_record(r)
    validate_file_level(rows)
    write_jsonl(pool_path, rows)
    stored = batch_dir / "submissions" / f"{adjudicator}{submission.suffix}"
    stored.write_bytes(submission.read_bytes())
    m["adjudication"] = {"at": now(), "sha256": sha(stored), "records": rep["adjudicated"]}
    m["status"] = "complete"
    save_manifest(batch_dir, m)
    log(batch_dir, "import_adjudication", adjudicator, submission_sha256=sha(stored), records=rep["adjudicated"])
    return rep


# ---------------------------------------------------------------- report
def quality_report(batch_dir: Path) -> dict:
    m = manifest(batch_dir)
    rows = load(batch_dir / "pool.jsonl")
    n = len(rows)
    rep: dict = {"batch": m["batch"], "status": m.get("status"), "records": n, "generated_at": now(),
                 "completion": {rv: round(sum(any(a["annotator_id"] == rv for a in r["annotations"]) for r in rows) / n, 4)
                                for rv in m["reviewers"]}}
    pairs = [(r, *[next(a for a in r["annotations"] if a["annotator_id"] == rv) for rv in m["reviewers"]])
             for r in rows if all(any(a["annotator_id"] == rv for a in r["annotations"]) for rv in m["reviewers"])]
    rep["records_with_both_reviews"] = len(pairs)
    if len(pairs) < n or set(m.get("submissions", {})) != set(m["reviewers"]):
        rep["agreement"] = "NOT COMPUTED: two complete, independent human submissions are required"
        return rep
    X = [x for _, x, _ in pairs]
    Y = [y for _, _, y in pairs]

    def stats(a, b, values=None):
        agree = sum(p == q for p, q in zip(a, b))
        out = {"agreement": round(agree / len(a), 4), "disagreements": len(a) - agree, "cohen_kappa": aio.kappa(a, b)}
        if values is not None:
            out["distribution"] = {rv: dict(Counter(v)) for rv, v in zip(m["reviewers"], (a, b))}
        if out["cohen_kappa"] is None:
            out["kappa_note"] = "undefined: both reviewers used a single value (no variation)"
        return out

    heads = {}
    for h in ("intent", "case_assessment", "scenario", "context_sufficient"):
        a, b = [x[h] for x in X], [y[h] for y in Y]
        heads[h] = stats(a, b, True)
        heads[h]["confusions"] = [{"pair": list(k), "count": v} for k, v in
                                  Counter(tuple(sorted((str(p), str(q)))) for p, q in zip(a, b) if p != q).most_common()]
    rep["single_label_heads"] = heads
    rep["indicators"] = {}
    for i in INDICATORS:
        a, b = [i in x["indicators"] for x in X], [i in y["indicators"] for y in Y]
        s = stats(a, b)
        s["marked_present"] = {rv: sum(v) for rv, v in zip(m["reviewers"], (a, b))}
        rep["indicators"][i] = s
    rep["context_anomalies"] = {c: stats([x["context_anomalies"][c] for x in X], [y["context_anomalies"][c] for y in Y], True)
                                for c in CONTEXT_ANOMALIES}
    rep["full_record_agreement"] = sum(same_labels(x, y) for x, y in zip(X, Y))
    rep["unclear_flags"] = {rv: [r["id"] for r, *anns in pairs if anns[k].get("unclear_flag")] for k, rv in enumerate(m["reviewers"])}
    adj = [r for r in rows if r.get("gold") and r["gold"]["decided_by"] == "adjudication"]
    rep["adjudication"] = {
        "adjudicated": len(adj), "gold_by_agreement": sum(bool(r.get("gold")) and r["gold"]["decided_by"] == "agreement" for r in rows),
        "pending": sum(r.get("gold") is None for r in rows),
        "decision_matches": dict(Counter(",".join(r["adjudication_detail"]["matches_annotation_of"]) or "neither" for r in adj)),
        "most_disputed": Counter(h for r in adj for h in r["adjudication_detail"]["disagreed_heads"]).most_common(10)}
    clarify = []
    for name, s in [*heads.items(), *[(f"indicator:{k}", v) for k, v in rep["indicators"].items()],
                    *[(f"ctx:{k}", v) for k, v in rep["context_anomalies"].items()]]:
        if s["disagreements"] and (s["cohen_kappa"] is None or s["cohen_kappa"] < 0.6):
            clarify.append({"label": name, "kappa": s["cohen_kappa"], "disagreements": s["disagreements"]})
    rep["labels_requiring_clarification"] = clarify
    rep["limitations"] = ("Calibration batch of 30 records: kappa has very wide uncertainty, and is unstable or undefined for "
                          "rare or absent labels (prevalence effect). Use it to find unclear definitions, not to validate data quality "
                          "or models. Records are Claude-written drafts, not authentic messages.")
    return rep


def report_md(rep: dict) -> str:
    lines = [f"# Calibration quality report: {rep['batch']}", "", f"Status: {rep['status']} · records: {rep['records']} · generated {rep['generated_at']}", ""]
    lines += ["| Reviewer | Completion |", "|---|---|"] + [f"| {k} | {v:.0%} |" for k, v in rep["completion"].items()] + [""]
    if isinstance(rep.get("agreement"), str):
        return "\n".join(lines + [f"**{rep['agreement']}**", ""])
    lines += ["## Single-label heads", "", "| Head | Agreement | Disagreements | Cohen's κ |", "|---|---|---|---|"]
    lines += [f"| {h} | {s['agreement']:.0%} | {s['disagreements']} | {s['cohen_kappa']} |" for h, s in rep["single_label_heads"].items()]
    lines += ["", "## Indicators", "", "| Indicator | Present (per reviewer) | Agreement | κ |", "|---|---|---|---|"]
    lines += [f"| {i} | {s['marked_present']} | {s['agreement']:.0%} | {s['cohen_kappa']} |" for i, s in rep["indicators"].items()]
    lines += ["", "## Context anomalies", "", "| Anomaly | Agreement | κ | Distribution |", "|---|---|---|---|"]
    lines += [f"| {c} | {s['agreement']:.0%} | {s['cohen_kappa']} | {s['distribution']} |" for c, s in rep["context_anomalies"].items()]
    lines += ["", f"Full-record agreement: {rep['full_record_agreement']} / {rep['records']}", "",
              "## Adjudication", "", "```", json.dumps(rep["adjudication"], indent=1), "```", "",
              "## Labels requiring clarification", ""]
    lines += [f"- {c['label']} (κ {c['kappa']}, {c['disagreements']} disagreements)" for c in rep["labels_requiring_clarification"]] or ["- none"]
    lines += ["", f"Unclear-instruction flags: {rep['unclear_flags']}", "", f"_Limitations: {rep['limitations']}_", ""]
    return "\n".join(lines)


# ---------------------------------------------------------------- CLI
def main() -> None:
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    for name in ("select", "packets", "import", "status", "adjudication-packet", "adjudicate", "report"):
        s = sub.add_parser(name)
        s.add_argument("--batch-dir", type=Path, required=True)
        if name == "select":
            s.add_argument("--drafts", type=Path, required=True)
        if name == "import":
            s.add_argument("--reviewer", required=True)
            s.add_argument("--submission", type=Path, required=True)
        if name == "adjudicate":
            s.add_argument("--adjudicator", required=True)
            s.add_argument("--submission", type=Path, required=True)
    a = ap.parse_args()
    if "/blind/" in str(a.batch_dir.resolve()):
        raise SystemExit("calibration batches must never live in gold/blind/")
    bd = a.batch_dir
    if a.cmd == "select":
        if (bd / "pool.jsonl").exists():
            raise SystemExit(f"{bd}/pool.jsonl exists; a batch is selected once")
        drafts = load(a.drafts)
        chosen = select(drafts)
        rows = []
        for r in chosen:
            r = copy.deepcopy(r)
            r["calibration_batch"] = bd.name
            rows.append(r)
        for x in (ANNOTATOR_ID.match(v) for v in (*REVIEWERS, ADJUDICATOR)):
            assert x
        bd.mkdir(parents=True, exist_ok=True)
        write_jsonl(bd / "pool.jsonl", rows)
        cov = coverage(rows)
        save_manifest(bd, {"batch": bd.name, "purpose": "calibration only; never locked_test, never training evidence on its own",
                           "created_at": now(), "source": str(a.drafts), "source_sha256": sha(a.drafts), "seed": SEED,
                           "allocation": ALLOCATION, "ids": [r["id"] for r in rows], "reviewers": list(REVIEWERS),
                           "adjudicator": ADJUDICATOR, "participants_registered": False, "status": "selected"})
        (bd / "coverage.json").write_text(json.dumps(cov, indent=2) + "\n")
        log(bd, "select", "tooling", source_sha256=sha(a.drafts), records=len(rows))
        print(json.dumps(cov, indent=2))
    elif a.cmd == "packets":
        print(json.dumps(build_packets(bd), indent=2))
    elif a.cmd == "import":
        if not ANNOTATOR_ID.match(a.reviewer):
            raise SystemExit("reviewer id must be pseudonymous")
        print(json.dumps(import_submission(bd, a.reviewer, a.submission), indent=2))
    elif a.cmd == "status":
        m = manifest(bd)
        print(json.dumps({k: m.get(k) for k in ("batch", "status", "reviewers", "adjudicator", "participants_registered", "submissions", "adjudication")}, indent=2))
    elif a.cmd == "adjudication-packet":
        print(json.dumps(build_adjudication_packet(bd), indent=2))
    elif a.cmd == "adjudicate":
        print(json.dumps(adjudicate(bd, a.adjudicator, a.submission), indent=2))
    else:
        rep = quality_report(bd)
        (bd / "quality_report.json").write_text(json.dumps(rep, indent=2, ensure_ascii=False) + "\n")
        (bd / "quality_report.md").write_text(report_md(rep), encoding="utf-8")
        log(bd, "report", "tooling", agreement_computed=not isinstance(rep.get("agreement"), str))
        print(report_md(rep))


if __name__ == "__main__":
    main()
