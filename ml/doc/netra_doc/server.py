"""Private document-intelligence worker (loopback only). Owner-approved Python worker (D-043).

  NETRA_DOC_WORKER_TOKEN=... .venv/bin/python -m netra_doc.server          # 127.0.0.1:8789

POST /v1/extract   body: raw file bytes (application/octet-stream), headers:
                   Authorization: Bearer <token>, X-Request-Id, X-Filename (optional), X-Languages: en | en,hi
GET  /healthz
Never logs evidence content. One job at a time, small queue, hard timeout.
"""

from __future__ import annotations

import json
import os
import re
import signal
import threading
import time
from concurrent.futures import ThreadPoolExecutor, TimeoutError as FutTimeout
from hmac import compare_digest
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

from .limits import DEADLINE_SECONDS, MAX_BYTES, EvidenceError
from .pipeline import SCHEMA_VERSION, process

TOKEN = os.environ.get("NETRA_DOC_WORKER_TOKEN", "")
ID_RE = re.compile(r"^[A-Za-z0-9._:-]{1,64}$")
_POOL = ThreadPoolExecutor(max_workers=1)
_QUEUE = threading.BoundedSemaphore(3)
_STOP = threading.Event()


def log(**kw):
    print(json.dumps({"ts": time.strftime("%Y-%m-%dT%H:%M:%S"), **kw}), flush=True)


class Handler(BaseHTTPRequestHandler):
    server_version = "netra-doc/1"

    def log_message(self, *args):  # silence default access log (could include paths only, but keep it uniform)
        pass

    def _send(self, status: int, obj: dict):
        body = json.dumps(obj, ensure_ascii=False).encode()
        self.send_response(status)
        self.send_header("content-type", "application/json")
        self.send_header("cache-control", "no-store")
        self.send_header("content-length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def _problem(self, status: int, code: str, msg: str):
        self._send(status, {"schema_version": SCHEMA_VERSION, "error": {"code": code, "message": msg}})

    def do_GET(self):
        if self.path == "/healthz":
            from .ocr import engine_info
            return self._send(200, {"status": "ok", "schema_version": SCHEMA_VERSION, "ocr": engine_info(),
                                    "limits": {"max_bytes": MAX_BYTES, "deadline_s": DEADLINE_SECONDS}})
        self._problem(404, "not_found", "unknown path")

    def do_POST(self):
        t0 = time.monotonic()
        status = 500
        try:
            if self.path != "/v1/extract":
                status = 404
                return self._problem(404, "not_found", "unknown path")
            auth = self.headers.get("authorization", "")
            if len(TOKEN) < 32 or not compare_digest(auth.encode(), f"Bearer {TOKEN}".encode()):
                status = 401
                return self._problem(401, "unauthenticated", "missing or invalid bearer token")
            rid = self.headers.get("x-request-id", "")
            if not ID_RE.match(rid):
                status = 422
                return self._problem(422, "invalid_field", "X-Request-Id must match [A-Za-z0-9._:-]{1,64}")
            length = int(self.headers.get("content-length") or 0)
            if length <= 0 or length > MAX_BYTES:
                status = 413
                return self._problem(413, "too_large" if length else "empty_document", f"body must be 1..{MAX_BYTES} bytes")
            langs = tuple(x for x in (self.headers.get("x-languages") or "en").split(",") if x in ("en", "hi")) or ("en",)
            fname = re.sub(r"[^A-Za-z0-9._ -]", "_", self.headers.get("x-filename") or "")[:120] or None
            data = self.rfile.read(length)
            if not _QUEUE.acquire(blocking=False):
                status = 503
                return self._problem(503, "busy", "worker queue full; retry later")
            try:
                fut = _POOL.submit(process, data, fname, langs)
                result = fut.result(timeout=DEADLINE_SECONDS + 15)
            finally:
                _QUEUE.release()
            status = 200
            self._send(200, {"request_id": rid, **result})
        except FutTimeout:
            status = 504
            self._problem(504, "timeout", "document processing timed out")
        except EvidenceError as e:
            status = 422
            self._problem(422, e.code, str(e))
        except Exception as e:  # never echo internals or content
            log(event="error", kind=type(e).__name__)
            self._problem(500, "processing_failed", "document processing failed")
        finally:
            log(event="request", path=self.path, status=status, ms=round((time.monotonic() - t0) * 1000))


def _on_sigterm(*_):
    _STOP.set()


def _serve(srv: ThreadingHTTPServer) -> None:
    """Serve until SIGTERM (Cloud Run shutdown), then finish in-flight requests.

    Paddle's native predictor replaces the process SIGTERM handler when it loads, and `signal.signal` only works on
    the main thread, so the loop re-asserts the handler on every iteration (a cheap syscall)."""
    srv.timeout = 0.5
    srv.daemon_threads = False  # server_close() then waits for request threads to send their responses
    while not _STOP.is_set():
        signal.signal(signal.SIGTERM, _on_sigterm)
        srv.handle_request()
    srv.server_close()


def main():
    if len(TOKEN) < 32:
        raise SystemExit("NETRA_DOC_WORKER_TOKEN must be at least 32 characters")
    sums = os.environ.get("NETRA_DOC_MODEL_SHA256SUMS")
    if sums:  # deployment: pinned OCR models from a read-only mount, verified before first use
        from . import models_check
        from .ocr import MODELS

        cache = Path(os.environ.get("PADDLE_PDX_CACHE_HOME", str(MODELS)))
        source = os.environ.get("NETRA_DOC_MODEL_SOURCE")
        count = models_check.stage(Path(source), cache, Path(sums)) if source else models_check.verify(cache, Path(sums))
        log(event="models_verified", files=count)
    port = int(os.environ.get("NETRA_DOC_WORKER_PORT", "8789"))
    srv = ThreadingHTTPServer(("127.0.0.1", port), Handler)
    log(event="listening", port=port)
    try:
        _serve(srv)
    finally:
        _POOL.shutdown(wait=True)
        log(event="stopped")


if __name__ == "__main__":
    main()
