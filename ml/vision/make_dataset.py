"""Tiny synthetic image dataset for the NETRA-Vision feasibility experiment.

Renders fictional invoices and chat screenshots (Pillow) and asks the model to
return JSON with the payee bank account, IFSC and whether the image requests a
change of bank details. Everything is fictional (`TEST` IFSC prefix).

Layouts differ by split (train/validation use layouts A and B; test uses layout
C), so the test checks transfer to an unseen layout rather than memorisation.

Usage: python make_dataset.py --out data/netra-vision-v0.1 --seed 7
"""

from __future__ import annotations

import argparse
import json
import random
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

FONT = "/System/Library/Fonts/Supplemental/Arial.ttf"
MONO = "/System/Library/Fonts/Supplemental/Courier New.ttf"
SUPPLIERS = ["Vardhan Steel Traders", "Nilgiri Packaging Co.", "Sahyadri Logistics", "Godavari Chemicals", "Konark Electricals", "Thar Textiles"]
BANKS = ["Sahyog Bank", "Prakash Bank", "Vishwas Bank", "Navodaya Bank"]
PROMPT = ("Extract the payment details from this image. Reply with JSON only, using keys "
          "document_type (invoice or chat), bank_account (digits or null), ifsc (or null), "
          "requests_bank_change (true or false).")
COUNTS = {"train": 40, "validation": 8, "test": 12}
SIZE = (560, 400)


def font(size: int, mono: bool = False) -> ImageFont.FreeTypeFont:
    return ImageFont.truetype(MONO if mono else FONT, size)


def sample(r: random.Random) -> dict:
    kind = r.choice(["invoice", "chat"])
    change = r.random() < 0.5
    return {
        "document_type": kind,
        "supplier": r.choice(SUPPLIERS),
        "bank": r.choice(BANKS),
        "bank_account": str(r.randint(10**9, 10**12)),
        "ifsc": f"TEST0{r.randint(0, 999999):06d}",
        "requests_bank_change": change,
        "amount": f"Rs. {r.randint(20, 900)},{r.randint(100, 999)}",
        "invoice_no": f"INV/{r.randint(100, 9999)}",
    }


def render(s: dict, layout: str, r: random.Random) -> Image.Image:
    bg = {"A": "white", "B": "#f4f1e8", "C": "#eef3f8"}[layout]
    img = Image.new("RGB", SIZE, bg)
    d = ImageDraw.Draw(img)
    if s["document_type"] == "invoice":
        x0 = {"A": 24, "B": 40, "C": 300}[layout]  # layout C: header on the right
        d.text((x0, 20), "TAX INVOICE", font=font(26), fill="black")
        d.text((x0, 58), s["supplier"], font=font(18), fill="#222")
        d.text((24, 100), f"Invoice No: {s['invoice_no']}", font=font(16), fill="black")
        d.text((24, 126), f"Amount payable: {s['amount']}", font=font(16), fill="black")
        y = {"A": 200, "B": 230, "C": 215}[layout]
        if s["requests_bank_change"]:
            d.rectangle((20, y - 34, SIZE[0] - 20, y - 6), fill="#ffe08a")
            d.text((28, y - 30), r.choice(["OUR BANK DETAILS HAVE CHANGED", "PLEASE PAY TO OUR NEW ACCOUNT"]), font=font(16), fill="#7a2e00")
        d.text((24, y), f"Bank: {s['bank']}", font=font(16, layout == "C"), fill="black")
        d.text((24, y + 26), f"A/c No: {s['bank_account']}", font=font(16, layout == "C"), fill="black")
        d.text((24, y + 52), f"IFSC: {s['ifsc']}", font=font(16, layout == "C"), fill="black")
    else:
        bubble = {"A": "#dcf8c6", "B": "#e1ecff", "C": "#ffffff"}[layout]
        d.rectangle((0, 0, SIZE[0], 44), fill="#075e54" if layout != "C" else "#1f2937")
        d.text((16, 12), s["supplier"], font=font(18), fill="white")
        lines = ([r.choice(["Sir our bank account has changed.", "Please do not pay to the old account."]),
                  "Pay the pending amount to:"] if s["requests_bank_change"]
                 else [r.choice(["Payment received, thank you.", "Please pay as per our registered details."]),
                       "For reference, our account is:"])
        lines += [f"{s['bank']}", f"A/c {s['bank_account']}", f"IFSC {s['ifsc']}"]
        top = 70 if layout != "C" else 110
        d.rectangle((20, top - 10, SIZE[0] - 60, top + 26 * len(lines) + 6), fill=bubble, outline="#bbbbbb")
        for i, line in enumerate(lines):
            d.text((32, top + 26 * i), line, font=font(16), fill="black")
    return img


def answer(s: dict) -> str:
    return json.dumps({k: s[k] for k in ("document_type", "bank_account", "ifsc", "requests_bank_change")})


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--seed", type=int, default=7)
    parser.add_argument("--test-only", type=int, default=0,
                        help="render only N held-out test images (layout C) for evaluation; no training data")
    args = parser.parse_args()
    r = random.Random(args.seed)
    (args.out / "images").mkdir(parents=True, exist_ok=True)
    counts = {"test": args.test_only} if args.test_only else COUNTS
    for split, n in counts.items():
        with (args.out / f"{split}.jsonl").open("w") as fh:
            for i in range(n):
                layout = "C" if split == "test" else r.choice("AB")
                s = sample(r)
                rel = f"images/{split}-{i:03d}.png"
                render(s, layout, r).save(args.out / rel)
                fh.write(json.dumps({
                    "images": [rel],
                    "messages": [{"role": "user", "content": PROMPT}, {"role": "assistant", "content": answer(s)}],
                    "layout": layout,
                }) + "\n")
    print(json.dumps(counts))


if __name__ == "__main__":
    main()
