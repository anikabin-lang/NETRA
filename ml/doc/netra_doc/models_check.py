"""Deployment model integrity (Cloud Run): stage pinned OCR models from a read-only mount and verify SHA-256.

The expected checksums live in the repository (deploy/cloudrun/models/paddleocr.sha256), so a model bucket that was
changed or corrupted is refused before PaddleOCR loads anything. Used only when the env variables are set; local
development keeps loading ml/doc/models directly.
"""

from __future__ import annotations

import hashlib
import shutil
from pathlib import Path, PurePosixPath


class ModelIntegrityError(RuntimeError):
    pass


def _sha256(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def read_sums(sums_file: Path) -> list[tuple[str, str]]:
    """Parse `sha256sum` output lines (`<hex>  <relative path>`); rejects absolute or `..` paths."""
    entries = []
    for line in sums_file.read_text(encoding="utf-8").splitlines():
        if not line.strip() or line.startswith("#"):
            continue
        digest, _, rel = line.partition("  ")
        rel_path = PurePosixPath(rel.strip())
        if len(digest) != 64 or rel_path.is_absolute() or ".." in rel_path.parts or not rel_path.parts:
            raise ModelIntegrityError("malformed checksum entry")
        entries.append((digest.lower(), str(rel_path)))
    if not entries:
        raise ModelIntegrityError("checksum file lists no models")
    return entries


def verify(root: Path, sums_file: Path) -> int:
    """Verify every listed file under `root`; returns the number of files checked."""
    entries = read_sums(sums_file)
    for digest, rel in entries:
        path = root / rel
        if not path.is_file():
            raise ModelIntegrityError(f"model file missing: {rel}")
        if _sha256(path) != digest:
            raise ModelIntegrityError(f"model checksum mismatch: {rel}")
    return len(entries)


def stage(source: Path, dest: Path, sums_file: Path) -> int:
    """Copy only the listed files from a read-only mount to the writable model cache, then verify them."""
    for _, rel in read_sums(sums_file):
        target = dest / rel
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(source / rel, target)
    return verify(dest, sums_file)
