#!/usr/bin/env python3
"""NETRA submission gate: repository size, forbidden artefacts and secrets. Read-only; never prints secret values.

Usage (repository root):
    python3 scripts/compliance/submission_check.py            # what `git add -A` would publish
    python3 scripts/compliance/submission_check.py --json     # machine-readable report

The publish set is every tracked file plus every untracked file that .gitignore does not exclude
(`git ls-files --cached --others --exclude-standard`), so an oversized or secret file cannot hide by being untracked.
Exit code 1 when any check fails:
  * total raw size of the publish set > --limit-mb (default 8 MiB: safety margin under the 10 MB hackathon rule);
  * any single file > --file-limit-mb (default 1 MiB);
  * a forbidden path (model weights, datasets, caches, env files, keys, build output, blind test data);
  * a secret pattern, or a value from the local .env, in any published file or in Git history.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import subprocess
import sys
import zlib
from pathlib import Path

MIB = 1024 * 1024

FORBIDDEN = [
    (re.compile(r"(^|/)\.env($|\.(?!example$))"), "environment file"),
    (re.compile(r"\.(pem|key|p12|pfx)$"), "private key or certificate"),
    (re.compile(r"\.(onnx|safetensors|pt|pth|bin|ckpt|pdparams|pdiparams|gguf|h5|npz|tflite)$"), "model weights"),
    (re.compile(r"\.(sqlite3?|db|dump)$"), "database file"),
    (re.compile(r"(^|/)(node_modules|target|\.venv|\.next|__pycache__|\.hf-cache|\.laya-cache)/"), "dependency/build cache"),
    (re.compile(r"^ml/(artifacts|data|vision/models|vision/data|vision/adapters|doc/models|doc/fixtures/generated)/"), "ML artefact/dataset"),
    (re.compile(r"^ml/gold/blind/(?!README\.md$|AUTHORING_TEMPLATE\.json$|MANIFEST\.json$|ACCESS_LOG\.jsonl$)"), "blind test data"),
    (re.compile(r"(^|/)(uploads|evidence)/"), "uploaded evidence"),
]

SECRET_RULES = [
    ("aws-access-key", re.compile(r"AKIA[0-9A-Z]{16}")),
    ("google-api-key", re.compile(r"AIza[0-9A-Za-z_\-]{35}")),
    ("gcp-service-account", re.compile(r'"type"\s*:\s*"service_account"')),
    ("private-key-block", re.compile(r"-----BEGIN [A-Z ]*PRIVATE KEY-----")),
    ("github-token", re.compile(r"\b(ghp|gho|ghu|ghs|ghr)_[0-9A-Za-z]{36}\b|github_pat_[0-9A-Za-z_]{40,}")),
    ("anthropic-key", re.compile(r"sk-ant-[0-9A-Za-z_\-]{20,}")),
    ("openai-key", re.compile(r"\bsk-(proj-)?[0-9A-Za-z]{32,}")),
    ("slack-token", re.compile(r"xox[baprs]-[0-9A-Za-z\-]{10,}")),
    ("huggingface-token", re.compile(r"\bhf_[0-9A-Za-z]{30,}")),
    # A postgres URL with an inline password that is not an obvious placeholder.
    ("database-url-password", re.compile(r"postgres(?:ql)?://[^:\s/@]+:(?!replace-with|password@|\$\{|<|…|\*|unused@|secret@)[^@\s]{8,}@")),
    # NETRA key material assigned a real-looking value (placeholders are empty or `replace-with-*`).
    ("netra-key-assignment", re.compile(r"NETRA_(FIELD_ENCRYPTION_KEYS|FINGERPRINT_KEY)\s*=\s*['\"]?(\d+:)?[0-9a-fA-F]{64}")),
    ("netra-token-assignment", re.compile(r"NETRA_[A-Z_]*TOKEN\s*=\s*['\"]?[A-Za-z0-9_\-]{32,}")),
]

# Test files intentionally contain obviously fake key material to exercise validation; they are reviewed by hand.
SECRET_RULE_ALLOW = {
    "netra-key-assignment": re.compile(r"(^|/)(tests?|e2e)/|_test\.|\.test\."),
    "netra-token-assignment": re.compile(r"(^|/)(tests?|e2e)/|_test\.|\.test\."),
}


def git(*args: str) -> bytes:
    return subprocess.run(["git", *args], check=True, capture_output=True).stdout


def publish_set() -> list[str]:
    out = git("ls-files", "--cached", "--others", "--exclude-standard", "-z")
    return sorted(p for p in out.decode().split("\0") if p and os.path.isfile(p))


def local_env_secrets() -> list[str]:
    """Secret-type values from the local .env (never printed; used only for exact-match search)."""
    values: list[str] = []
    env = Path(".env")
    if not env.is_file():
        return values
    for line in env.read_text(errors="ignore").splitlines():
        m = re.match(r"\s*([A-Z0-9_]+)\s*=\s*(.*)", line)
        if not m:
            continue
        key, value = m.group(1), m.group(2).strip().strip("'\"")
        url_pw = re.match(r"postgres(?:ql)?://[^:]+:([^@]+)@", value)
        if url_pw:
            values.append(url_pw.group(1))
        elif re.search(r"PASSWORD|TOKEN|SECRET|KEY", key):
            values += [part.split(":", 1)[-1] for part in value.split(",")]
    return [v for v in values if len(v) >= 12 and not v.startswith("replace-with")]


def scan_text(path: str, text: str, env_values: list[str]) -> list[dict]:
    hits = []
    for lineno, line in enumerate(text.splitlines(), 1):
        for rule, rx in SECRET_RULES:
            allow = SECRET_RULE_ALLOW.get(rule)
            if rx.search(line) and not (allow and allow.search(path)):
                hits.append({"file": path, "line": lineno, "rule": rule})
        for value in env_values:
            if value in line:
                hits.append({"file": path, "line": lineno, "rule": "local-env-value"})
    return hits


def scan_history(env_values: list[str]) -> tuple[int, list[dict]]:
    """Scan every line ever added in any commit on any ref."""
    commits = git("rev-list", "--all").decode().split()
    hits = []
    if commits:
        log = git("log", "--all", "-p", "--no-color", "--format=commit %H").decode(errors="ignore")
        current = "?"
        for line in log.splitlines():
            if line.startswith("commit "):
                current = line[7:19]
            elif line.startswith("+") and not line.startswith("+++"):
                for h in scan_text(f"history:{current}", line[1:], env_values):
                    hits.append(h)
    return len(commits), hits


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--limit-mb", type=float, default=8.0)
    ap.add_argument("--file-limit-mb", type=float, default=1.0)
    ap.add_argument("--top", type=int, default=15)
    ap.add_argument("--json", action="store_true")
    args = ap.parse_args()

    root = git("rev-parse", "--show-toplevel").decode().strip()
    os.chdir(root)
    files = publish_set()
    tracked = set(git("ls-files", "-z").decode().split("\0"))
    sizes = {p: os.path.getsize(p) for p in files}
    total = sum(sizes.values())
    compressed = sum(len(zlib.compress(Path(p).read_bytes(), 6)) for p in files)
    largest = sorted(sizes.items(), key=lambda kv: -kv[1])[: args.top]
    oversized = [p for p, s in sizes.items() if s > args.file_limit_mb * MIB]
    forbidden = [{"file": p, "reason": why} for p in files for rx, why in FORBIDDEN if rx.search(p)]

    env_values = local_env_secrets()
    secrets: list[dict] = []
    for p in files:
        data = Path(p).read_bytes()
        if b"\0" in data[:8192]:
            continue  # binary
        secrets += scan_text(p, data.decode(errors="ignore"), env_values)
    commit_count, history_hits = scan_history(env_values)
    branches = [b for b in git("for-each-ref", "--format=%(refname:short)", "refs/heads").decode().split() if b]
    remote_branches = [b.removeprefix("refs/remotes/") for b in git("for-each-ref", "--format=%(refname)", "refs/remotes").decode().split()
                       if b and not b.endswith("/HEAD")]  # origin/HEAD is a symbolic pointer, not a branch

    report = {
        "publish_files": len(files),
        "tracked_files": len(tracked & set(files)),
        "untracked_publishable_files": len(set(files) - tracked),
        "raw_bytes": total,
        "raw_mib": round(total / MIB, 3),
        "zlib_bytes_upper_bound_of_git_objects": compressed,
        "zlib_mib": round(compressed / MIB, 3),
        "limit_mib": args.limit_mb,
        "largest": [{"file": p, "bytes": s} for p, s in largest],
        "oversized_files": oversized,
        "forbidden": forbidden,
        "secret_hits": secrets,
        "history_commits_scanned": commit_count,
        "history_secret_hits": history_hits,
        "local_env_values_checked": len(env_values),
        "local_branches": branches,
        "remote_branches": remote_branches,
    }
    failures = []
    if total > args.limit_mb * MIB:
        failures.append(f"publish set is {total / MIB:.2f} MiB > {args.limit_mb} MiB limit")
    if oversized:
        failures.append(f"{len(oversized)} file(s) over {args.file_limit_mb} MiB")
    if forbidden:
        failures.append(f"{len(forbidden)} forbidden file(s)")
    if secrets or history_hits:
        failures.append(f"{len(secrets)} secret hit(s) in files, {len(history_hits)} in history")
    if len(branches) != 1 or len(remote_branches) > 1:
        failures.append(f"branch rule: {len(branches)} local, {len(remote_branches)} remote (exactly one required)")
    report["failures"] = failures
    report["result"] = "FAIL" if failures else "PASS"

    if args.json:
        print(json.dumps(report, indent=2))
    else:
        print(f"Publish set: {len(files)} files ({report['tracked_files']} tracked, {report['untracked_publishable_files']} untracked, not ignored)")
        print(f"Raw size: {report['raw_mib']} MiB (limit {args.limit_mb} MiB); zlib-compressed: {report['zlib_mib']} MiB")
        print(f"Largest {args.top} files:")
        for p, s in largest:
            print(f"  {s / 1024:9.1f} KiB  {p}")
        print(f"Forbidden files: {len(forbidden)}")
        for f in forbidden:
            print(f"  {f['file']}  ({f['reason']})")
        print(f"Secret scan: {len(secrets)} hit(s) in files; {commit_count} commit(s) scanned, {len(history_hits)} hit(s) in history; "
              f"{len(env_values)} local .env value(s) checked (values never printed)")
        for h in secrets + history_hits:
            print(f"  {h['file']}:{h['line']}  rule={h['rule']}")
        print(f"Branches: local={branches} remote={remote_branches}")
        print("RESULT:", report["result"])
        for f in failures:
            print("  FAIL:", f)
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
