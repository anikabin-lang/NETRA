"""Dataset loading, schema validation, statistics and leakage checks.

Usage:
    python -m netra_bec.dataset --data data/netra-fraud-v0.1 --report reports/netra-bec-v0.1/dataset_report.json
"""

from __future__ import annotations

import argparse
import json
import re
from collections import Counter
from pathlib import Path

from .labels import CHANNELS, LABELS, LANGUAGES, REVIEW_STATUSES, SPLITS

REQUIRED = {
    "id": str, "text": str, "label": str, "language": str, "channel": str, "scenario_id": str,
    "split": str, "source": str, "provenance": dict, "review_status": str, "dataset_version": str,
}


class DatasetError(ValueError):
    pass


def validate_record(rec: dict) -> None:
    for key, kind in REQUIRED.items():
        if key not in rec:
            raise DatasetError(f"{rec.get('id', '?')}: missing field {key}")
        if not isinstance(rec[key], kind):
            raise DatasetError(f"{rec['id']}: field {key} must be {kind.__name__}")
    if rec["label"] not in LABELS:
        raise DatasetError(f"{rec['id']}: unknown label {rec['label']!r}")
    if rec["language"] not in LANGUAGES:
        raise DatasetError(f"{rec['id']}: unknown language {rec['language']!r}")
    if rec["channel"] not in CHANNELS:
        raise DatasetError(f"{rec['id']}: unknown channel {rec['channel']!r}")
    if rec["split"] not in SPLITS:
        raise DatasetError(f"{rec['id']}: unknown split {rec['split']!r}")
    if rec["review_status"] not in REVIEW_STATUSES:
        raise DatasetError(f"{rec['id']}: unknown review_status {rec['review_status']!r}")
    if not rec["text"].strip():
        raise DatasetError(f"{rec['id']}: empty text")


def load_split(data_dir: Path, split: str) -> list[dict]:
    records = []
    with (data_dir / f"{split}.jsonl").open(encoding="utf-8") as fh:
        for line_no, line in enumerate(fh, 1):
            rec = json.loads(line)
            validate_record(rec)
            if rec["split"] != split:
                raise DatasetError(f"{rec['id']}: in {split}.jsonl but split={rec['split']}")
            if rec.get("review_status") == "rejected":
                continue
            records.append(rec)
    return records


def load_all(data_dir: Path) -> dict[str, list[dict]]:
    data = {split: load_split(data_dir, split) for split in SPLITS}
    ids = [r["id"] for recs in data.values() for r in recs]
    if len(ids) != len(set(ids)):
        raise DatasetError("duplicate record ids")
    return data


def _norm(text: str) -> str:
    return re.sub(r"\s+", " ", re.sub(r"\d", "0", text.lower())).strip()


def _shingles(text: str, k: int = 5) -> set[str]:
    t = _norm(text)
    return {t[i : i + k] for i in range(max(1, len(t) - k + 1))}


def leakage_report(data: dict[str, list[dict]]) -> dict:
    """Scenario overlap, exact normalised duplicates, and nearest-neighbour similarity across splits."""
    scen = {s: {r["scenario_id"] for r in recs} for s, recs in data.items()}
    overlap = {
        "train∩validation": sorted(scen["train"] & scen["validation"]),
        "train∩test": sorted(scen["train"] & scen["test"]),
        "validation∩test": sorted(scen["validation"] & scen["test"]),
    }
    norm_train = {_norm(r["text"]) for r in data["train"]}
    exact_dupes = {s: sum(_norm(r["text"]) in norm_train for r in data[s]) for s in ("validation", "test")}

    train_sh = [(_shingles(r["text"]), r["id"]) for r in data["train"]]
    sims = []
    for rec in data["test"]:
        sh = _shingles(rec["text"])
        best = max((len(sh & t) / len(sh | t), tid) for t, tid in train_sh)
        sims.append((best[0], rec["id"], best[1]))
    sims.sort(reverse=True)
    values = [s for s, _, _ in sims]
    return {
        "scenario_overlap": overlap,
        "exact_normalised_duplicates_with_train": exact_dupes,
        "test_to_train_char5_jaccard": {
            "max": round(values[0], 3),
            "p95": round(values[int(len(values) * 0.05)], 3),
            "median": round(values[len(values) // 2], 3),
            "top_pairs": [{"test_id": t, "train_id": n, "jaccard": round(s, 3)} for s, t, n in sims[:5]],
        },
    }


def stats(data: dict[str, list[dict]]) -> dict:
    out = {}
    for split, recs in data.items():
        out[split] = {
            "records": len(recs),
            "by_label": dict(Counter(r["label"] for r in recs)),
            "by_language": dict(Counter(r["language"] for r in recs)),
            "by_channel": dict(Counter(r["channel"] for r in recs)),
            "scenarios": len({r["scenario_id"] for r in recs}),
            "review_status": dict(Counter(r["review_status"] for r in recs)),
        }
    return out


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--data", type=Path, required=True)
    parser.add_argument("--report", type=Path)
    args = parser.parse_args()
    data = load_all(args.data)
    report = {"stats": stats(data), "leakage": leakage_report(data)}
    overlap = report["leakage"]["scenario_overlap"]
    if any(overlap.values()):
        raise DatasetError(f"scenario leakage across splits: {overlap}")
    text = json.dumps(report, indent=2, ensure_ascii=False)
    if args.report:
        args.report.parent.mkdir(parents=True, exist_ok=True)
        args.report.write_text(text + "\n")
    print(text)


if __name__ == "__main__":
    main()
