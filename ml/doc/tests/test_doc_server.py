"""HTTP tests for the document worker (real server on a free loopback port; synthetic inputs)."""

from __future__ import annotations

import contextlib
import io
import json
import threading
import unittest
import urllib.error
import urllib.request
from email.message import EmailMessage
from http.server import ThreadingHTTPServer

from netra_doc import server

TOKEN = "d" * 40


class Server(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        server.TOKEN = TOKEN
        cls.srv = ThreadingHTTPServer(("127.0.0.1", 0), server.Handler)
        cls.url = f"http://127.0.0.1:{cls.srv.server_address[1]}"
        threading.Thread(target=cls.srv.serve_forever, daemon=True).start()

    @classmethod
    def tearDownClass(cls):
        cls.srv.shutdown()

    def post(self, data: bytes, token=TOKEN, rid="r-1", path="/v1/extract", filename="mail.eml"):
        req = urllib.request.Request(self.url + path, data=data, method="POST", headers={
            "authorization": f"Bearer {token}", "x-request-id": rid, "x-filename": filename, "content-type": "application/octet-stream"})
        try:
            with urllib.request.urlopen(req, timeout=30) as r:
                return r.status, json.loads(r.read())
        except urllib.error.HTTPError as e:
            return e.code, json.loads(e.read())

    def eml(self) -> bytes:
        m = EmailMessage()
        m["From"] = "a@vendor.example"
        m["Subject"] = "Invoice"
        m.set_content("SECRET-CONTENT Invoice No: AB/123 total Rs. 4,500.00")
        return bytes(m)

    def test_extract_and_no_content_in_logs(self):
        buf = io.StringIO()
        with contextlib.redirect_stdout(buf):
            status, body = self.post(self.eml())
        self.assertEqual(status, 200, body)
        self.assertEqual((body["request_id"], body["schema_version"], body["detected_type"]), ("r-1", "netra.doc.v1", "eml"))
        self.assertIn("AB/123", [c["normalized"] for c in body["field_candidates"] if c["field"] == "invoice_number"])
        self.assertNotIn("SECRET-CONTENT", buf.getvalue())

    def test_auth_ids_limits_and_errors(self):
        self.assertEqual(self.post(self.eml(), token="wrong" * 10)[0], 401)
        self.assertEqual(self.post(self.eml(), rid="bad id!")[0], 422)
        self.assertEqual(self.post(self.eml(), path="/nope")[0], 404)
        status, body = self.post(b"MZ\x90\x00not a document", filename="x.pdf")
        self.assertEqual((status, body["error"]["code"]), (422, "unsupported_type"))


if __name__ == "__main__":
    unittest.main()


class GracefulShutdown(unittest.TestCase):
    """Cloud Run sends SIGTERM before stopping an instance: the worker must exit cleanly (exit code 0)."""

    def test_sigterm_stops_cleanly(self):
        import os
        import signal
        import socket
        import subprocess
        import sys
        import time

        with socket.socket() as s:
            s.bind(("127.0.0.1", 0))
            port = s.getsockname()[1]
        env = {**os.environ, "NETRA_DOC_WORKER_TOKEN": TOKEN, "NETRA_DOC_WORKER_PORT": str(port), "PYTHONPATH": "."}
        env.pop("NETRA_DOC_MODEL_SHA256SUMS", None)
        proc = subprocess.Popen([sys.executable, "-m", "netra_doc.server"], env=env, stdout=subprocess.PIPE, text=True)
        try:
            deadline = time.monotonic() + 20
            while time.monotonic() < deadline:
                with contextlib.suppress(OSError), urllib.request.urlopen(f"http://127.0.0.1:{port}/healthz", timeout=2):
                    break
                time.sleep(0.2)
            proc.send_signal(signal.SIGTERM)
            out, _ = proc.communicate(timeout=20)
        finally:
            if proc.poll() is None:
                proc.kill()
        self.assertEqual(proc.returncode, 0)
        self.assertIn('"event": "stopped"', out)
