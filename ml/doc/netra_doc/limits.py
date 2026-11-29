"""Input limits and file-type detection by signature (never by extension or client MIME alone)."""

from __future__ import annotations

MAX_BYTES = 15 * 1024 * 1024
MAX_PDF_PAGES = 20
MAX_IMAGE_PIXELS = 40_000_000
RENDER_DPI = 200
NATIVE_TEXT_MIN_CHARS = 40  # fewer embedded characters than this on a page => treat the page as scanned
DEADLINE_SECONDS = 90


class EvidenceError(Exception):
    """Rejected input. `code` is stable and safe to show; messages never contain evidence content."""

    def __init__(self, code: str, message: str):
        super().__init__(message)
        self.code = code


def sniff(data: bytes, filename: str | None = None) -> str:
    head = data[:16]
    if head.startswith(b"%PDF-"):
        return "pdf"
    if head.startswith(b"\x89PNG\r\n\x1a\n"):
        return "png"
    if head[:3] == b"\xff\xd8\xff":
        return "jpeg"
    if head[:4] == b"RIFF" and data[8:12] == b"WEBP":
        return "webp"
    text_head = data[:4096].decode("utf-8", "ignore").lower()
    if (filename or "").lower().endswith(".eml") or ("\nsubject:" in "\n" + text_head and ("\nfrom:" in "\n" + text_head)):
        return "eml"
    if filename and filename.lower().endswith(".txt"):
        return "text"
    raise EvidenceError("unsupported_type", "unsupported or unrecognised file type")
