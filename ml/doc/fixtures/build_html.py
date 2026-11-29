"""Build SYNTHETIC test-fixture invoices (HTML + ground truth). Fictional companies, .example domains,
TEST IFSC prefixes, fake account numbers. Never real data; never stored as business incidents.

  .venv/bin/python fixtures/build_html.py --out fixtures/generated
"""

from __future__ import annotations

import argparse
import base64
import json
from pathlib import Path

import cv2

from netra_doc.fields import _GST_CHARS


def gstin(base14: str) -> str:
    total = 0
    for i, ch in enumerate(base14):
        v = _GST_CHARS.index(ch) * (2 if i % 2 else 1)
        total += v // 36 + v % 36
    return base14 + _GST_CHARS[(36 - total % 36) % 36]


def qr_data_uri(payload: str) -> str:
    img = cv2.QRCodeEncoder.create().encode(payload)
    img = cv2.resize(img, None, fx=6, fy=6, interpolation=cv2.INTER_NEAREST)
    img = cv2.copyMakeBorder(img, 24, 24, 24, 24, cv2.BORDER_CONSTANT, value=255)
    return "data:image/png;base64," + base64.b64encode(cv2.imencode(".png", img)[1].tobytes()).decode()


CSS = """body{font-family:Arial,'Kohinoor Devanagari','Devanagari Sangam MN',sans-serif;font-size:17px;margin:36px;color:#111}
h1{font-size:28px;margin:0 0 6px} table{border-collapse:collapse;width:100%;margin:14px 0} td,th{border:1px solid #444;padding:6px 8px;text-align:left}
.r{text-align:right}.box{border:2px solid #222;padding:10px;margin-top:12px}.fx{font-size:12px;color:#555}.pb{page-break-before:always}"""

DOCS = {
    "invoice_en": dict(lang="en", vendor="Nilachal Cables Pvt Ltd", gst=gstin("21AABCN1234F1Z"), inv="NCL/24-25/0457", date="12/03/2025",
                       due="27/03/2025", po="PO-55120", items=[("Copper cable 4 sq mm", "40", "1,250.00", "50,000.00"),
                                                                ("PVC conduit 25 mm", "120", "85.00", "10,200.00")],
                       subtotal="60,200.00", tax="10,836.00", total="71,036.00", bank="Sahyog Bank", ben="Nilachal Cables Pvt Ltd",
                       acct="501002349876", ifsc="TEST0001234", upi="nilachal@okexample",
                       labels=dict(title="TAX INVOICE", inv="Invoice No", date="Invoice Date", due="Due Date", po="PO No", gst="GSTIN",
                                   item="Description", qty="Qty", rate="Rate", amt="Amount", sub="Sub-total", tax="GST 18%", total="Grand Total",
                                   pay="Payment details", bank="Bank Name", ben="Beneficiary Name", acct="A/c No", ifsc="IFSC", upi="UPI ID")),
    "invoice_hi": dict(lang="hi", vendor="अरुणोदय कास्टिंग्स", gst=gstin("27AACCA5678K1Z"), inv="AC/2025/118", date="05/04/2025", due="20/04/2025",
                       po="PO-60311", items=[("ढलाई पुर्ज़े", "200", "310.00", "62,000.00"), ("पैकिंग सामग्री", "50", "40.00", "2,000.00")],
                       subtotal="64,000.00", tax="11,520.00", total="75,520.00", bank="प्रकाश बैंक", ben="अरुणोदय कास्टिंग्स",
                       acct="602003451122", ifsc="TEST0005678", upi="arunodaya@okexample",
                       labels=dict(title="कर बीजक", inv="इनवॉइस क्रमांक", date="दिनांक", due="देय तिथि", po="PO No", gst="GSTIN", item="विवरण",
                                   qty="मात्रा", rate="दर", amt="राशि", sub="उप योग", tax="कर (GST 18%)", total="कुल राशि", pay="भुगतान विवरण",
                                   bank="बैंक", ben="लाभार्थी नाम", acct="खाता संख्या", ifsc="IFSC", upi="UPI ID")),
    "invoice_mixed": dict(lang="mixed", vendor="Meghdoot Packaging", gst=gstin("07AAFCM4321P1Z"), inv="MP-2025-3390", date="18/05/2025",
                          due="02/06/2025", po="PO-71802", items=[("Corrugated boxes (बड़े)", "500", "22.00", "11,000.00"),
                                                                  ("Tape rolls", "60", "45.00", "2,700.00")],
                          subtotal="13,700.00", tax="2,466.00", total="16,166.00", bank="Vishwas Bank", ben="Meghdoot Packaging",
                          acct="703004562233", ifsc="TEST0009012", upi="meghdoot@okexample",
                          labels=dict(title="TAX INVOICE / कर बीजक", inv="Invoice No", date="Date", due="Due Date", po="PO No", gst="GSTIN",
                                      item="Item / विवरण", qty="Qty", rate="Rate", amt="Amount", sub="Sub-total", tax="GST 18%",
                                      total="Grand Total / कुल राशि", pay="Payment details / भुगतान", bank="Bank Name", ben="Beneficiary Name",
                                      acct="A/c No", ifsc="IFSC", upi="UPI ID")),
}


def html(d: dict, pages: int = 1) -> str:
    L = d["labels"]
    rows = "".join(f"<tr><td>{a}</td><td class=r>{b}</td><td class=r>{c}</td><td class=r>{e}</td></tr>" for a, b, c, e in d["items"])
    upi_uri = f"upi://pay?pa={d['upi']}&pn={d['ben'].replace(' ', '%20')}&am={d['total'].replace(',', '')}&cu=INR"
    body = f"""<h1>{L['title']}</h1><div><b>{d['vendor']}</b></div><div>{L['gst']}: {d['gst']}</div>
<div>{L['inv']}: {d['inv']} &nbsp; {L['date']}: {d['date']}</div><div>{L['due']}: {d['due']} &nbsp; {L['po']}: {d['po']}</div>
<table><tr><th>{L['item']}</th><th>{L['qty']}</th><th>{L['rate']}</th><th>{L['amt']}</th></tr>{rows}
<tr><td colspan=3>{L['sub']}</td><td class=r>{d['subtotal']}</td></tr><tr><td colspan=3>{L['tax']}</td><td class=r>{d['tax']}</td></tr>
<tr><td colspan=3><b>{L['total']}</b></td><td class=r><b>{d['total']}</b></td></tr></table>
<div class=box><b>{L['pay']}</b><div>{L['bank']}: {d['bank']}</div><div>{L['ben']}: {d['ben']}</div>
<div>{L['acct']}: {d['acct']}</div><div>{L['ifsc']}: {d['ifsc']}</div><div>{L['upi']}: {d['upi']}</div></div>
<img src="{qr_data_uri(upi_uri)}" width=170><div class=fx>SYNTHETIC TEST FIXTURE - not a real invoice</div>"""
    extra = "".join(f"<div class=pb><h1>Annexure {k}</h1><p>Delivery note for {d['inv']}: goods dispatched in {k} lots. "
                    f"Contact accounts@{d['upi'].split('@')[0]}.example for queries.</p></div>" for k in range(2, pages + 1))
    return f"<!doctype html><html><head><meta charset=utf-8><style>{CSS}</style></head><body>{body}{extra}</body></html>"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", type=Path, required=True)
    a = ap.parse_args()
    a.out.mkdir(parents=True, exist_ok=True)
    truth = {}
    for name, d in DOCS.items():
        (a.out / f"{name}.html").write_text(html(d), encoding="utf-8")
        truth[name] = {"lang": d["lang"], "gstin": d["gst"], "invoice_number": d["inv"], "date": d["date"], "due_date": d["due"],
                       "po_number": d["po"], "total_paise": int(d["total"].replace(",", "").replace(".", "")), "ifsc": d["ifsc"],
                       "upi_id": d["upi"], "account_last4": d["acct"][-4:], "beneficiary": d["ben"]}
    (a.out / "invoice_en_3pages.html").write_text(html(DOCS["invoice_en"], pages=3), encoding="utf-8")
    (a.out / "truth.json").write_text(json.dumps({"note": "SYNTHETIC TEST FIXTURES", "docs": truth}, ensure_ascii=False, indent=2))
    print(json.dumps({k: v["gstin"] for k, v in truth.items()}))


if __name__ == "__main__":
    main()
