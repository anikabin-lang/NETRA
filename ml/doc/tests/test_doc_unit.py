"""Unit tests for the document pipeline that need no OCR model (fixtures are synthetic)."""

from __future__ import annotations

import io
import unittest
from email.message import EmailMessage

from netra_doc import fields, pipeline, qr
from netra_doc.limits import MAX_PDF_PAGES, EvidenceError, sniff


def L(text):
    return [{"text": text, "bbox": [0, 0, 10, 10], "confidence": 0.95}]


def find(cands, field):
    return [c for c in cands if c["field"] == field]


class Fields(unittest.TestCase):
    def test_gstin_checksum(self):
        self.assertTrue(fields.gstin_checksum_ok("21AABCN1234F1Z8"))
        self.assertFalse(fields.gstin_checksum_ok("21AABCN1234F1Z7"))
        c = find(fields.extract(L("GSTIN: 21AABCN1234F1Z8"), 1, "ocr", "paddleocr"), "gstin")[0]
        self.assertTrue(c["checks"]["checksum_valid"])
        self.assertEqual(c["verification_status"], "unverified")

    def test_account_numbers_are_masked_and_need_confirmation(self):
        c = find(fields.extract(L("A/c No: 5010 0234 9876"), 2, "ocr", "paddleocr"), "account_number")[0]
        self.assertEqual(c["normalized"], "XXXXXXXX9876")
        self.assertNotIn("501002349876", str(c))
        self.assertEqual(c["verification_status"], "requires_human_confirmation")
        self.assertEqual((c["page"], c["bbox"]), (2, [0, 0, 10, 10]))

    def test_ifsc_upi_and_email_are_distinguished(self):
        cands = fields.extract(L("IFSC: TEST0001234 UPI ID: Nilachal@okexample mail accounts@nilachal.example"), 1, "ocr", "p")
        self.assertEqual([c["normalized"] for c in find(cands, "ifsc")], ["TEST0001234"])
        self.assertEqual([c["normalized"] for c in find(cands, "upi_id")], ["nilachal@okexample"])  # e-mail (dotted domain) excluded

    def test_amounts_in_paise_and_labels(self):
        self.assertEqual(fields.amount_value("71,036.00"), 7103600)
        self.assertEqual(fields.amount_value("1,23,456.5"), 12345650)
        lines = [{"text": "Grand Total"}, {"text": "71,036.00"}, {"text": "GST 18% 10,836.00"}]
        cands = fields.extract(lines, 1, "native_text", None)
        self.assertEqual(find(cands, "total")[0]["normalized"], 7103600)
        self.assertEqual(find(cands, "tax")[0]["normalized"], 1083600)

    def test_dates_are_not_taken_from_invoice_numbers_and_subtotal_is_not_total(self):
        cands = fields.extract([{"text": "Invoice No: NCL/24-25/0457 Invoice Date: 12/03/2025"}, {"text": "Sub-total 60,200.00"},
                                {"text": "Grand Total 71,036.00"}], 1, "ocr", "p")
        self.assertEqual([c["normalized"] for c in find(cands, "date")], ["12/03/2025"])
        self.assertEqual([c["normalized"] for c in find(cands, "subtotal")], [6020000])
        self.assertEqual([c["normalized"] for c in find(cands, "total")], [7103600])

    def test_invoice_dates_beneficiary(self):
        cands = fields.extract([{"text": "Invoice No: NCL/24-25/0457  Invoice Date: 12/03/2025"}, {"text": "Due Date: 27/03/2025"},
                                {"text": "Beneficiary Name: Nilachal Cables Pvt Ltd"}, {"text": "इनवॉइस क्रमांक: AC/2025/118"}], 1, "native_text", None)
        self.assertEqual({c["normalized"] for c in find(cands, "invoice_number")}, {"NCL/24-25/0457", "AC/2025/118"})
        self.assertEqual(find(cands, "due_date")[0]["normalized"], "27/03/2025")
        self.assertEqual(find(cands, "beneficiary_name")[0]["normalized"], "Nilachal Cables Pvt Ltd")


class Sniff(unittest.TestCase):
    def test_signatures(self):
        self.assertEqual(sniff(b"%PDF-1.7 ..."), "pdf")
        self.assertEqual(sniff(b"\x89PNG\r\n\x1a\n...."), "png")
        self.assertEqual(sniff(b"\xff\xd8\xff\xe0"), "jpeg")
        self.assertEqual(sniff(b"From: a@b.example\nSubject: x\n\nhi"), "eml")
        with self.assertRaises(EvidenceError):
            sniff(b"MZ\x90\x00 executable", "invoice.pdf")  # extension is not trusted


class QR(unittest.TestCase):
    def test_classify(self):
        u = qr.classify("upi://pay?pa=meghdoot@okaxis&pn=Meghdoot&am=16166.00&cu=INR")
        self.assertEqual((u["kind"], u["upi_id"], u["amount"]), ("upi_payment_uri", "meghdoot@okaxis", "16166.00"))
        self.assertEqual(qr.classify("https://pay.example/x")["kind"], "url")
        self.assertEqual(qr.classify("hello")["kind"], "text")

    def test_encode_decode_roundtrip(self):
        import cv2
        img = cv2.QRCodeEncoder.create().encode("upi://pay?pa=a@okaxis&am=10")
        img = cv2.cvtColor(cv2.copyMakeBorder(cv2.resize(img, None, fx=8, fy=8, interpolation=cv2.INTER_NEAREST), 40, 40, 40, 40,
                                              cv2.BORDER_CONSTANT, value=255), cv2.COLOR_GRAY2BGR)
        out = qr.decode(img)
        self.assertEqual(out[0]["kind"], "upi_payment_uri")
        self.assertEqual(len(out[0]["bbox"]), 4)


class Rejections(unittest.TestCase):
    def test_empty_large_corrupt_encrypted_and_page_limit(self):
        import pypdf
        for data, code in ((b"", "empty_document"), (b"%PDF-1.7 garbage that is not a pdf", "corrupt_pdf")):
            with self.assertRaises(EvidenceError) as e:
                pipeline.process(data, "x.pdf")
            self.assertEqual(e.exception.code, code)
        with self.assertRaises(EvidenceError) as e:
            pipeline.process(b"%PDF-" + b"0" * (16 * 1024 * 1024), "big.pdf")
        self.assertEqual(e.exception.code, "too_large")
        w = pypdf.PdfWriter()
        for _ in range(MAX_PDF_PAGES + 1):
            w.add_blank_page(200, 200)
        buf = io.BytesIO()
        w.write(buf)
        with self.assertRaises(EvidenceError) as e:
            pipeline.process(buf.getvalue(), "many.pdf")
        self.assertEqual(e.exception.code, "too_many_pages")
        w = pypdf.PdfWriter()
        w.add_blank_page(200, 200)
        w.encrypt("pw")
        buf = io.BytesIO()
        w.write(buf)
        with self.assertRaises(EvidenceError) as e:
            pipeline.process(buf.getvalue(), "enc.pdf")
        self.assertEqual(e.exception.code, "encrypted_pdf")


class Email(unittest.TestCase):
    def test_eml_body_headers_and_unsupported_attachment(self):
        m = EmailMessage()
        m["From"] = "Nilachal Accounts <accounts@nilachal-india.example>"
        m["Reply-To"] = "nilachal.pay@freemail.example"
        m["Subject"] = "Revised bank details"
        m.set_content("Please pay invoice NCL/24-25/0457 to A/c 501002349876 IFSC TEST0001234. https://pay.example/x")
        m.add_attachment(b"MZ\x90\x00", maintype="application", subtype="octet-stream", filename="tool.exe")
        r = pipeline.process(bytes(m), "mail.eml")
        self.assertEqual(r["detected_type"], "eml")
        self.assertEqual(r["email"]["reply_to"], "nilachal.pay@freemail.example")
        self.assertEqual(r["attachments"][0]["status"], "unsupported")
        self.assertEqual(r["urls"], [{"url": "https://pay.example/x", "fetched": False}])
        self.assertEqual(r["status"], "requires_review")  # account number found -> human confirmation
        self.assertTrue(find(r["field_candidates"], "ifsc"))

    def test_html_to_text_drops_scripts(self):
        self.assertEqual(pipeline.html_to_text("<p>Pay now</p><script>alert(1)</script><div>ok</div>"), "Pay now\nok")


if __name__ == "__main__":
    unittest.main()


class ModelIntegrity(unittest.TestCase):
    """Deployment model pinning: stage + verify refuse tampered, missing or traversal entries."""

    def setUp(self):
        import hashlib
        import tempfile
        from pathlib import Path

        self.tmp = tempfile.TemporaryDirectory()
        root = Path(self.tmp.name)
        self.src, self.dst = root / "src", root / "dst"
        (self.src / "m").mkdir(parents=True)
        (self.src / "m" / "inference.pdiparams").write_bytes(b"weights")
        self.sums = root / "sums"
        self.sums.write_text(f"{hashlib.sha256(b'weights').hexdigest()}  m/inference.pdiparams\n")

    def tearDown(self):
        self.tmp.cleanup()

    def test_stage_copies_and_verifies(self):
        from netra_doc import models_check

        self.assertEqual(models_check.stage(self.src, self.dst, self.sums), 1)
        self.assertEqual((self.dst / "m" / "inference.pdiparams").read_bytes(), b"weights")

    def test_tampered_or_missing_file_is_refused(self):
        from netra_doc import models_check

        (self.src / "m" / "inference.pdiparams").write_bytes(b"tampered")
        with self.assertRaises(models_check.ModelIntegrityError):
            models_check.verify(self.src, self.sums)
        with self.assertRaises(models_check.ModelIntegrityError):
            models_check.verify(self.dst, self.sums)

    def test_path_traversal_and_empty_lists_are_refused(self):
        from netra_doc import models_check

        for body in [f"{'a' * 64}  ../etc/passwd\n", f"{'a' * 64}  /etc/passwd\n", "# nothing\n", "short  m/x\n"]:
            self.sums.write_text(body)
            with self.assertRaises(models_check.ModelIntegrityError):
                models_check.read_sums(self.sums)
