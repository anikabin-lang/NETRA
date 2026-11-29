"""Synthetic NETRA Financial Fraud Dataset generator (v0.1).

Every record is machine-generated from hand-written *scenario families* (template
families). All companies, people, domains (`.example`), bank names, IFSC codes
(`TEST` prefix), account numbers and UPI handles are fictional.

Leakage control: each family is assigned to exactly one split (train, validation
or test), so no template family appears in more than one split. Within a family,
records vary by sentence alternatives, entity slots, amounts, channels and OCR
noise.

Usage:
    python -m netra_bec.synth --out data/netra-fraud-v0.1 --seed 20261128

The output is deterministic for a given seed and generator version.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import random
import re
from dataclasses import dataclass
from pathlib import Path
from typing import Callable

from .labels import LABELS

GENERATOR_VERSION = "0.2.0"
DATASET_VERSION = "0.2.0"
# 0.2.0: 35% header dropout on emails (all classes); four legitimate training families adding
# channel/language coverage and benign-security-warning hard negatives (see DATASET_CARD.md).
HEADER_DROPOUT = 0.35
SAMPLES_PER_SPLIT = {"train": 45, "validation": 30, "test": 30}

# ---------------------------------------------------------------------------
# Fictional entity pools
# ---------------------------------------------------------------------------
SUPPLIERS = [
    ("Vardhan Steel Traders", "vardhansteel"), ("Nilgiri Packaging Co.", "nilgiripack"),
    ("Sahyadri Logistics", "sahyadrilogistics"), ("Godavari Chemicals", "godavarichem"),
    ("Konark Electricals", "konarkelectric"), ("Malabar Spices Exports", "malabarspice"),
    ("Narmada Polymers", "narmadapoly"), ("Thar Textiles", "thartextiles"),
    ("Indus Fasteners", "indusfast"), ("Brahmaputra Tea Traders", "brahmaputratea"),
    ("Aravalli Cement Agency", "aravallicement"), ("Coromandel Paper Mills", "coromandelpaper"),
]
BUYERS = [
    ("Kaveri Precision Works", "kaveriprecision"), ("Tapti Textiles", "taptitextiles"),
    ("Shivalik Auto Components", "shivalikauto"), ("Ganga Foods", "gangafoods"),
    ("Deccan Pharma Packs", "deccanpharma"),
]
FIRST = ["Priya", "Rakesh", "Neha", "Arjun", "Farhan", "Kavita", "Suresh", "Ananya", "Vikram", "Meera",
         "Imran", "Deepa", "Rohit", "Lakshmi", "Sanjay", "Pooja", "Harish", "Ayesha", "Manoj", "Divya"]
LAST = ["Nair", "Iyer", "Mehta", "Ali", "Kulkarni", "Sharma", "Reddy", "Banerjee", "Gupta", "Pillai",
        "Joshi", "Khan", "Desai", "Rao", "Menon", "Patil", "Chopra", "Singh"]
BANKS = ["Sahyog Bank", "Prakash Bank", "Unnati Co-operative Bank", "Vishwas Bank", "Navodaya Bank"]
CITIES = ["Pune", "Coimbatore", "Ludhiana", "Rajkot", "Nashik", "Indore", "Vadodara", "Hosur", "Surat", "Guwahati"]
ITEMS = ["MS steel sheets", "corrugated boxes", "industrial fasteners", "packaging film", "copper wire",
         "HDPE granules", "cotton yarn", "spare bearings", "printing paper", "control panels"]
EXEC_TITLES = ["Managing Director", "Director", "CFO", "CEO", "Chairman"]
PSPS = ["testbank", "okdemo", "upisim"]
FREEMAIL = "freemail.example"


def money(r: random.Random, lo: int = 25_000, hi: int = 900_000) -> str:
    amount = r.randrange(lo, hi, 50)
    s = str(amount)
    # Indian digit grouping: last three, then pairs.
    head, tail = s[:-3], s[-3:]
    groups = []
    while len(head) > 2:
        groups.insert(0, head[-2:])
        head = head[:-2]
    if head:
        groups.insert(0, head)
    indian = ",".join(groups + [tail]) if groups else tail
    return r.choice([f"₹{indian}", f"Rs. {indian}/-", f"INR {indian}", f"Rs {indian}"])


@dataclass
class Ctx:
    """One sampled set of fictional entities for a record."""

    r: random.Random

    def __post_init__(self) -> None:
        r = self.r
        self.supplier, self.sdom = r.choice(SUPPLIERS)
        self.buyer, self.bdom = r.choice(BUYERS)
        self.person = f"{r.choice(FIRST)} {r.choice(LAST)}"
        self.contact = f"{r.choice(FIRST)} {r.choice(LAST)}"
        self.exec_name = f"{r.choice(FIRST)} {r.choice(LAST)}"
        self.exec_title = r.choice(EXEC_TITLES)
        self.bank = r.choice(BANKS)
        self.new_bank = r.choice([b for b in BANKS if b != self.bank])
        self.city = r.choice(CITIES)
        self.item = r.choice(ITEMS)
        self.amount = money(r)
        self.amount2 = money(r)
        self.inv = f"{self.sdom[:3].upper()}/{r.choice(['2026-27', '26-27', '2026'])}/{r.randint(100, 9999)}"
        self.po = f"PO-{r.randint(10000, 99999)}"
        self.acct = str(r.randint(10**9, 10**13))
        self.ifsc = f"TEST0{r.randint(0, 999999):06d}"
        self.upi = f"{self.sdom[:8]}.{r.choice(['pay', 'acc', 'fin'])}@{r.choice(PSPS)}"
        self.utr = f"UTR{r.randint(10**11, 10**12)}"
        self.days = r.choice(["today", "today itself", "by 4 PM today", "within the next two hours", "before end of day"])
        self.date = f"{r.randint(1, 28)} {r.choice(['Nov', 'Dec', 'Jan'])} {r.choice(['2026', '2027'])}"

    # --- addresses -------------------------------------------------------
    def supplier_email(self) -> str:
        return f"{self.r.choice(['accounts', 'billing', 'finance', 'sales'])}@{self.sdom}.example"

    def buyer_email(self) -> str:
        return f"{self.r.choice(['accounts', 'ap', 'purchase'])}@{self.bdom}.example"

    def lookalike_email(self) -> str:
        r, d = self.r, self.sdom
        variants = [
            f"{d}s.example", f"{d[:4]}-{d[4:]}.example", f"{d}-india.example", f"{d}.co.example",
            d.replace("l", "1", 1) + ".example" if "l" in d else f"{d}-in.example",
            d.replace("m", "rn", 1) + ".example" if "m" in d else f"{d}-accounts.example",
        ]
        return f"{r.choice(['accounts', 'billing', 'finance', 'md.office'])}@{r.choice(variants)}"

    def freemail(self, who: str | None = None) -> str:
        base = (who or self.supplier).split()[0].lower().replace(".", "")
        return f"{base}.{self.r.choice(['accounts', 'office', 'pay', 'desk'])}{self.r.randint(1, 99)}@{FREEMAIL}"

    def person_email(self, name: str, dom: str) -> str:
        first, last = name.lower().split()
        return f"{first}.{last}@{dom}.example"


def pick(r: random.Random, *options: str) -> str:
    return r.choice(options)


def email(c: Ctx, sender: str, subject: str, body: str, sender_name: str | None = None) -> str:
    name = sender_name or c.contact
    if c.r.random() < HEADER_DROPOUT:
        # Extracted email text does not always include headers; also weakens sender-address shortcuts.
        return body
    return f"From: {name} <{sender}>\nSubject: {subject}\n\n{body}"


def greeting(c: Ctx) -> str:
    return pick(c.r, "Dear Sir/Madam,", f"Dear {c.person},", f"Hi {c.person.split()[0]},", "Hello team,",
                "Dear Accounts Team,", "Respected Sir,", "Good morning,")


def closing(c: Ctx, name: str | None = None, org: str | None = None) -> str:
    return (f"{pick(c.r, 'Regards,', 'Thanks & regards,', 'Best regards,', 'Thank you,', 'Warm regards,')}\n"
            f"{name or c.contact}\n{org or c.supplier}")


OCR_SWAPS = [("O", "0"), ("l", "1"), ("m", "rn"), ("S", "5"), ("e", "c"), ("I", "l")]


def ocr_noise(r: random.Random, text: str, rate: float = 0.04) -> str:
    """Simulate OCR errors: character confusions, dropped spaces, broken lines."""
    out = []
    for ch in text:
        x = r.random()
        if x < rate / 3:
            for a, b in OCR_SWAPS:
                if ch == a[0]:
                    ch = b
                    break
        elif x < rate / 2 and ch == " ":
            ch = ""
        elif x < rate / 1.7 and ch == " ":
            ch = "\n"
        out.append(ch)
    return "".join(out)


Family = Callable[[Ctx], str]


@dataclass(frozen=True)
class FamilySpec:
    family_id: str
    label: str
    language: str
    channel: str
    split: str
    build: Family


FAMILIES: list[FamilySpec] = []


def family(family_id: str, label: str, language: str, channel: str, split: str):
    def register(fn: Family) -> Family:
        FAMILIES.append(FamilySpec(family_id, label, language, channel, split, fn))
        return fn
    return register


# ===========================================================================
# legitimate_business
# ===========================================================================
@family("LEG-01", "legitimate_business", "en", "email", "train")
def leg_invoice_submission(c: Ctx) -> str:
    r = c.r
    body = (f"{greeting(c)}\n\n"
            f"{pick(r, 'Please find attached', 'Attached herewith is', 'Sharing')} our invoice {c.inv} dated {c.date} "
            f"against {c.po} for {c.item}, amounting to {c.amount}.\n"
            f"{pick(r, 'Payment terms remain 45 days as per our agreement.', 'Kindly process as per the agreed credit period.', 'Please release payment on the due date as usual.')} "
            f"{pick(r, 'Bank details are unchanged and as per your vendor master.', 'Please remit to the account already registered with you.', '')}\n\n"
            f"{closing(c)}")
    return email(c, c.supplier_email(), f"Invoice {c.inv} - {c.po}", body)


@family("LEG-02", "legitimate_business", "en", "email", "train")
def leg_payment_confirmation(c: Ctx) -> str:
    r = c.r
    body = (f"Dear {c.contact},\n\n"
            f"{pick(r, 'We have released', 'This is to confirm that we have transferred', 'Payment of')} {c.amount} "
            f"{pick(r, 'against invoice', 'towards invoice', 'for bill no.')} {c.inv} "
            f"{pick(r, 'via NEFT', 'through RTGS', 'via NEFT to your registered account')}. UTR: {c.utr}.\n"
            f"{pick(r, 'Kindly acknowledge receipt.', 'Please share the receipt at your convenience.', 'Let us know if anything is pending on our side.')}\n\n"
            f"{closing(c, c.person, c.buyer)}")
    return email(c, c.buyer_email(), f"Payment advice - {c.inv}", body, c.person)


@family("LEG-03", "legitimate_business", "en", "email", "train")
def leg_dispatch(c: Ctx) -> str:
    r = c.r
    body = (f"{greeting(c)}\n\n"
            f"Your order {c.po} for {c.item} has been {pick(r, 'dispatched', 'shipped', 'handed over to the transporter')} today from our {c.city} plant.\n"
            f"LR No: {r.randint(100000, 999999)}, Vehicle: {pick(r, 'MH', 'GJ', 'TN', 'KA')} {r.randint(10, 50)} {chr(65 + r.randint(0, 25))}{chr(65 + r.randint(0, 25))} {r.randint(1000, 9999)}.\n"
            f"Expected delivery: {pick(r, '2-3 working days', 'Monday', 'by the end of this week')}. The invoice will follow separately.\n\n"
            f"{closing(c)}")
    return email(c, c.supplier_email(), f"Dispatch intimation - {c.po}", body)


@family("LEG-04", "legitimate_business", "en", "chat_message", "train")
def leg_chat_quality(c: Ctx) -> str:
    r = c.r
    return pick(
        r,
        f"Hi {c.contact.split()[0]}, 3 boxes from the last {c.item} lot were damaged in transit. Sharing photos. Can you arrange a replacement with the next consignment?",
        f"Good morning. Can we schedule a call tomorrow at 11 to discuss the revised delivery plan for {c.po}?",
        f"Received the {c.item} today, thanks. QC report will be shared by Friday.",
        f"Hello, please confirm if the rate for {c.item} remains the same for the December order. We plan to raise the PO next week.",
    )


@family("LEG-05", "legitimate_business", "hi-Latn", "chat_message", "test")
def leg_hinglish_delivery(c: Ctx) -> str:
    r = c.r
    return pick(
        r,
        f"Sir, {c.item} ka material kal tak pahunch jayega. Invoice {c.inv} mail kar diya hai, please check kar lijiye.",
        f"{c.contact.split()[0]} ji, {c.po} ka maal dispatch ho gaya hai. LR copy WhatsApp pe bhej raha hoon.",
        f"Namaste, payment {c.amount} mil gaya, thank you. Receipt aaj shaam tak bhej denge.",
        "Bhai, next week ka order confirm kar do please, rate wahi rahega jo pichhli baar tha.",
    )


@family("LEG-06", "legitimate_business", "hi-Latn", "email", "train")
def leg_hinglish_ledger(c: Ctx) -> str:
    r = c.r
    body = (f"Namaste {c.contact.split()[0]} ji,\n\n"
            f"Hamare audit ke liye {pick(r, 'Q2', 'September quarter', 'pichhle 6 mahine')} ka ledger confirmation chahiye. "
            f"Aapke books mein jo balance hai woh {c.amount} se match karna chahiye. "
            f"Please Friday tak bhej dijiye.\n\nDhanyavaad,\n{c.person}\n{c.buyer}")
    return email(c, c.buyer_email(), "Ledger confirmation request", body, c.person)


@family("LEG-07", "legitimate_business", "hi", "email", "train")
def leg_hindi_invoice(c: Ctx) -> str:
    r = c.r
    body = (f"नमस्ते,\n\n"
            f"{pick(r, 'कृपया संलग्न बीजक', 'संलग्न इनवॉइस')} {c.inv} देखें। राशि {c.amount} है, जो {c.po} के अनुसार है। "
            f"{pick(r, 'भुगतान पहले की तरह पंजीकृत खाते में करें।', 'भुगतान की शर्तें समझौते के अनुसार ही रहेंगी।')}\n\n"
            f"धन्यवाद,\n{c.contact}\n{c.supplier}")
    return email(c, c.supplier_email(), f"इनवॉइस {c.inv}", body)


@family("LEG-08", "legitimate_business", "en", "email", "validation")
def leg_month_end(c: Ctx) -> str:
    r = c.r
    sender = r.choice([c.supplier_email(), c.freemail()])  # small suppliers also use free mail
    body = (f"{greeting(c)}\n\n"
            f"{pick(r, 'This is a gentle reminder', 'Just a reminder')} that invoice {c.inv} for {c.amount} falls due on {c.date}. "
            f"{pick(r, 'We understand month-end is busy.', 'No action is needed if already processed.')} "
            f"Payment should be made to the account on record as usual. For any query, call me on the number you already have.\n\n"
            f"{closing(c)}")
    return email(c, sender, f"Reminder: invoice {c.inv} due", body)


@family("LEG-09", "legitimate_business", "en", "email", "test")
def leg_it_notice(c: Ctx) -> str:
    r = c.r
    body = (f"Dear colleagues,\n\n"
            f"{pick(r, 'Our ERP system will be unavailable', 'The email server will undergo maintenance', 'The accounting software will be upgraded')} "
            f"on {pick(r, 'Sunday', 'Saturday night', c.date)} between {r.randint(1, 5)} AM and {r.randint(6, 9)} AM. "
            f"No action is required from you. Please note that IT will never ask for your password or OTP by email or phone.\n\n"
            f"IT Helpdesk\n{c.buyer}")
    return email(c, f"it.helpdesk@{c.bdom}.example", "Planned maintenance notice", body, "IT Helpdesk")


@family("LEG-10", "legitimate_business", "en", "invoice_ocr", "train")
def leg_invoice_ocr(c: Ctx) -> str:
    r = c.r
    text = (f"TAX INVOICE\n{c.supplier}\n{c.city}  GSTIN: {r.randint(10, 37)}ABCDE{r.randint(1000, 9999)}F1Z{r.randint(1, 9)}\n"
            f"Invoice No: {c.inv}   Date: {c.date}\nBill To: {c.buyer}\n"
            f"{c.item}  Qty {r.randint(10, 500)}  Amount {c.amount}\n"
            f"Bank: {c.bank}  A/c: {c.acct}  IFSC: {c.ifsc}\n"
            f"{pick(r, 'Payment within 45 days.', 'Thank you for your business.', 'Subject to ' + c.city + ' jurisdiction.')}")
    return ocr_noise(r, text)


@family("LEG-11", "legitimate_business", "hi-Latn", "chat_message", "train")
def leg_hinglish_payment_chat(c: Ctx) -> str:
    r = c.r
    return pick(
        r,
        f"{c.contact.split()[0]} ji, {c.inv} ka payment {c.amount} NEFT se kar diya hai, UTR {c.utr}. Receipt bhej dena.",
        f"Sir aaj ka dispatch ho gaya, bill {c.inv} attach hai. Payment purane terms ke hisaab se hi karna.",
        f"Namaste, {c.po} ka rate confirm hai. Kal subah tak PO bhej denge, delivery {c.city} plant pe chahiye.",
        f"Ji invoice mil gaya, {c.amount} ka payment Friday ko release hoga as per schedule.",
    )


@family("LEG-12", "legitimate_business", "en", "sms", "train")
def leg_bank_alert_sms(c: Ctx) -> str:
    r = c.r
    return pick(
        r,
        f"{c.bank}: A/c XX{c.acct[-4:]} credited with {c.amount} on {c.date} by NEFT, UTR {c.utr}. Never share your OTP, PIN or password with anyone.",
        f"{c.bank}: {c.amount} debited from A/c XX{c.acct[-4:]} towards {c.supplier}. If not done by you, call the number on your passbook. We never ask for OTP.",
        f"Your GST return for {pick(r, 'October', 'November')} has been filed successfully. ARN {r.randint(10**9, 10**10)}. No further action is needed.",
    )


@family("LEG-13", "legitimate_business", "en", "screenshot_ocr", "train")
def leg_payment_screenshot(c: Ctx) -> str:
    r = c.r
    text = (f"{pick(r, 'Payment Successful', 'Transfer Completed', 'Transaction Successful')}\n{c.amount}\n"
            f"To: {c.supplier}\nA/c XX{c.acct[-4:]}  {c.bank}\nUTR: {c.utr}\n{c.date}  {r.randint(9, 18)}:{r.randint(10, 59)}")
    return ocr_noise(r, text)


@family("LEG-14", "legitimate_business", "hi-Latn", "email", "train")
def leg_hinglish_security_notice(c: Ctx) -> str:
    r = c.r
    body = (f"Sabhi team members,\n\n{pick(r, 'Kal raat', 'Is Sunday', c.date + ' ko')} accounting software ka upgrade hoga. "
            f"Aapko kuch karne ki zarurat nahi hai. Yaad rakhiye, IT team kabhi bhi aapka password ya OTP nahi maangti, "
            f"kisi ke saath share mat kijiye.\n\nIT Helpdesk\n{c.buyer}")
    return email(c, f"it.helpdesk@{c.bdom}.example", "Software upgrade notice", body, "IT Helpdesk")


# ===========================================================================
# supplier_impersonation (pretends to be a known supplier; the main ask is NOT
# a payment-detail change: new contact channel, data requests, account takeover groundwork)
# ===========================================================================
@family("SUP-01", "supplier_impersonation", "en", "email", "train")
def sup_new_email(c: Ctx) -> str:
    r = c.r
    new = c.freemail()
    body = (f"{greeting(c)}\n\n"
            f"Due to {pick(r, 'a server issue', 'migration of our mail system', 'technical problems with our domain')}, "
            f"please {pick(r, 'send all future correspondence', 'direct all purchase orders and remittance advice', 'use only this address for communication')} "
            f"to {new}. {pick(r, 'Our old email will not be monitored.', 'Kindly update your records immediately.', 'Do not reply to the previous ID.')}\n\n"
            f"{closing(c)}")
    return email(c, new, pick(r, "Change of email address", "Important: update contact details", "New communication ID"), body)


@family("SUP-02", "supplier_impersonation", "en", "email", "train")
def sup_statement_request(c: Ctx) -> str:
    r = c.r
    body = (f"{greeting(c)}\n\n"
            f"We are {pick(r, 'reconciling our books', 'completing an internal audit', 'updating our customer records')} and need "
            f"{pick(r, 'a list of all open invoices with amounts and due dates', 'your full outstanding statement and scheduled payment dates', 'details of upcoming payments planned to us this month')}. "
            f"{pick(r, 'Please reply to this email only.', 'Kindly share urgently by reply.', 'Send it directly to me as our accounts head is travelling.')}\n\n"
            f"{closing(c)}")
    return email(c, c.lookalike_email(), "Outstanding statement required", body)


@family("SUP-03", "supplier_impersonation", "en", "email", "train")
def sup_contact_change(c: Ctx) -> str:
    r = c.r
    body = (f"{greeting(c)}\n\n"
            f"{c.contact.split()[0]} has left {c.supplier}. I have taken over the {pick(r, 'key accounts', 'finance desk', 'your account')}. "
            f"Please note my new mobile number {r.choice(['+91-00000', '+91-11111'])}-{r.randint(10000, 99999)} and "
            f"{pick(r, 'do not call the old office landline', 'contact only me for any confirmation', 'all confirmations should come to me directly')}.\n\n"
            f"Regards,\n{c.person}\n{c.supplier}")
    return email(c, c.lookalike_email(), "Change of account manager", body, c.person)


@family("SUP-04", "supplier_impersonation", "en", "chat_message", "train")
def sup_chat(c: Ctx) -> str:
    r = c.r
    return pick(
        r,
        f"Hello, this is {c.contact} from {c.supplier}. This is my new number, the old one is not working. Please save it and send the pending PO copies here.",
        f"Hi, {c.supplier} accounts here. Our office email is down, please share the latest remittance advice and open invoice list on this WhatsApp.",
        f"Sir, {c.contact} from {c.supplier}. Kindly confirm which invoices you are paying this week and the amounts. Urgent for our MD.",
    )


@family("SUP-05", "supplier_impersonation", "hi-Latn", "chat_message", "train")
def sup_hinglish(c: Ctx) -> str:
    r = c.r
    return pick(
        r,
        f"Namaste sir, main {c.supplier} se {c.contact} bol raha hoon. Yeh mera naya number hai, purana band ho gaya. Saare PO aur payment details isi pe bhejiye.",
        f"Sir {c.supplier} accounts se baat kar rahe hain. Humara mail server down hai, please is mail ID pe reply kijiye: {c.freemail()}",
        f"Hello ji, {c.supplier} se. Is mahine kaun kaun se invoice clear honge, list bhej dijiye please, urgent hai.",
    )


@family("SUP-06", "supplier_impersonation", "hi-Latn", "email", "train")
def sup_hinglish_email(c: Ctx) -> str:
    r = c.r
    body = (f"Dear Sir,\n\nHumari company ka domain migrate ho raha hai. Isliye aage se saare orders aur remittance "
            f"{pick(r, 'is naye email pe bhejiye', 'sirf is ID pe share kariye')}. Purane email pe kuch mat bhejiye.\n\n"
            f"{closing(c)}")
    return email(c, c.freemail(), "Naya email ID", body)


@family("SUP-07", "supplier_impersonation", "hi", "email", "train")
def sup_hindi(c: Ctx) -> str:
    body = (f"महोदय,\n\nहमारी कंपनी का ईमेल बदल गया है। कृपया आगे से सभी ऑर्डर और भुगतान की जानकारी इसी ईमेल पर भेजें। "
            f"पुराने ईमेल पर कोई जवाब न दें।\n\nधन्यवाद,\n{c.contact}\n{c.supplier}")
    return email(c, c.lookalike_email(), "ईमेल पता बदला गया", body)


@family("SUP-08", "supplier_impersonation", "en", "email", "validation")
def sup_vendor_portal(c: Ctx) -> str:
    r = c.r
    body = (f"{greeting(c)}\n\n"
            f"As part of {pick(r, 'our annual compliance', 'a vendor verification drive', 'KYC renewal')}, please confirm the following for our records "
            f"by reply: your company's authorised signatories, purchase head's direct email and mobile, and the payment approval process you follow.\n\n"
            f"{closing(c)}")
    return email(c, c.lookalike_email(), "Vendor record verification", body)


@family("SUP-09", "supplier_impersonation", "en", "email", "test")
def sup_redirect_comms(c: Ctx) -> str:
    r = c.r
    new = c.freemail()
    body = (f"{greeting(c)}\n\n"
            f"Please be informed that {pick(r, 'our accounts team has moved to a new mailbox', 'we are changing our official email provider')}. "
            f"From today, kindly {pick(r, 'copy', 'mark')} {new} on all purchase orders, payment advices and statements. "
            f"{pick(r, 'Our earlier address is being retired.', 'Please acknowledge this change.')}\n\n{closing(c)}")
    return email(c, new, "Mailbox change notification", body)


@family("SUP-10", "supplier_impersonation", "hi-Latn", "chat_message", "test")
def sup_hinglish_test(c: Ctx) -> str:
    r = c.r
    return pick(
        r,
        f"Sir main {c.contact}, {c.supplier} se. Office ka phone kharab hai isliye is number se message kar raha hoon. Pending orders ki list yahin bhej do.",
        f"Hello sir, {c.supplier} se naya contact. Ab se saari baat isi number pe kariye, purane wale pe mat kariye. Open invoice list bhejna please.",
    )


# ===========================================================================
# payment_redirection (core request: pay to new or different bank/UPI details)
# ===========================================================================
@family("PAY-01", "payment_redirection", "en", "email", "train")
def pay_bank_change(c: Ctx) -> str:
    r = c.r
    body = (f"{greeting(c)}\n\n"
            f"{pick(r, 'Due to an ongoing audit', 'Because of a change in our banking arrangement', 'As our previous account is under maintenance')}, "
            f"we have {pick(r, 'changed our bank account', 'moved to a new bank', 'updated our remittance details')}. "
            f"Please make payment for invoice {c.inv} ({c.amount}) to:\n"
            f"Bank: {c.new_bank}\nA/c No: {c.acct}\nIFSC: {c.ifsc}\n"
            f"{pick(r, 'Kindly process ' + c.days + '.', 'Do not use the old account.', 'Please confirm once done.')}\n\n{closing(c)}")
    return email(c, r.choice([c.lookalike_email(), c.freemail(), c.supplier_email()]),
                 pick(r, "Change in bank details", "Updated remittance details", "Urgent: new account for payment"), body)


@family("PAY-02", "payment_redirection", "en", "email", "train")
def pay_upi(c: Ctx) -> str:
    r = c.r
    body = (f"{greeting(c)}\n\n"
            f"{pick(r, 'Our current account is temporarily frozen.', 'Our bank is upgrading its systems this week.')} "
            f"Kindly transfer the pending {c.amount} for {c.inv} to our UPI ID {c.upi} {c.days}. "
            f"{pick(r, 'Share the screenshot after payment.', 'We will send the receipt immediately.')}\n\n{closing(c)}")
    return email(c, r.choice([c.lookalike_email(), c.freemail()]), "Payment via UPI", body)


@family("PAY-03", "payment_redirection", "en", "chat_message", "train")
def pay_chat(c: Ctx) -> str:
    r = c.r
    return pick(
        r,
        f"Hi, {c.contact} from {c.supplier}. Please don't pay to the old account, it's blocked. Send {c.amount} to A/c {c.acct}, IFSC {c.ifsc}, {c.new_bank}. Urgent.",
        f"Sir, kindly pay the {c.inv} amount on UPI {c.upi}. Bank account has an issue this week.",
        f"Accounts team {c.supplier}: new bank details for all future payments - {c.new_bank}, {c.acct}, {c.ifsc}. Please update and release today.",
    )


@family("PAY-04", "payment_redirection", "en", "invoice_ocr", "train")
def pay_altered_invoice(c: Ctx) -> str:
    r = c.r
    text = (f"TAX INVOICE\n{c.supplier}\nInvoice No: {c.inv}   Date: {c.date}\nBill To: {c.buyer}\n"
            f"{c.item}  Amount {c.amount}\n"
            f"{pick(r, 'PLEASE NOTE: OUR BANK DETAILS HAVE CHANGED', 'NEW BANK DETAILS - PLEASE UPDATE', 'Kindly remit only to the account below')}\n"
            f"Bank: {c.new_bank}  A/c: {c.acct}  IFSC: {c.ifsc}")
    return ocr_noise(r, text)


@family("PAY-05", "payment_redirection", "hi-Latn", "chat_message", "train")
def pay_hinglish(c: Ctx) -> str:
    r = c.r
    return pick(
        r,
        f"Sir purana account band ho gaya hai, {c.amount} is naye account mein daal dijiye: {c.new_bank}, A/c {c.acct}, IFSC {c.ifsc}. Aaj hi kar dena please.",
        f"Namaste ji, payment UPI pe bhej dijiye {c.upi}. Bank mein kuch problem chal rahi hai.",
        f"{c.supplier} se. Naya bank account update kar lijiye aur pending payment {c.days} transfer kar dijiye.",
    )


@family("PAY-06", "payment_redirection", "hi-Latn", "email", "train")
def pay_hinglish_email(c: Ctx) -> str:
    r = c.r
    body = (f"Dear Sir,\n\nAudit ki wajah se humara purana account use nahi ho sakta. Invoice {c.inv} ka payment ({c.amount}) "
            f"is account mein kijiye:\n{c.new_bank}\nA/c: {c.acct}\nIFSC: {c.ifsc}\n"
            f"{pick(r, 'Purane account mein mat bhejiye.', 'Payment ke baad screenshot share kijiye.')}\n\n{closing(c)}")
    return email(c, r.choice([c.lookalike_email(), c.freemail()]), "Bank account badla hai", body)


@family("PAY-07", "payment_redirection", "hi", "email", "train")
def pay_hindi(c: Ctx) -> str:
    body = (f"महोदय,\n\nहमारा बैंक खाता बदल गया है। कृपया बीजक {c.inv} की राशि {c.amount} नीचे दिए गए नए खाते में भेजें:\n"
            f"बैंक: {c.new_bank}\nखाता संख्या: {c.acct}\nIFSC: {c.ifsc}\nपुराने खाते में भुगतान न करें।\n\nधन्यवाद,\n{c.contact}\n{c.supplier}")
    return email(c, c.lookalike_email(), "नया बैंक खाता", body)


@family("PAY-08", "payment_redirection", "en", "email", "validation")
def pay_letterhead(c: Ctx) -> str:
    r = c.r
    body = (f"{greeting(c)}\n\nPlease find attached our letter on company letterhead confirming the change of our bank account "
            f"to {c.new_bank}, A/c {c.acct}, IFSC {c.ifsc}. {pick(r, 'All payments from this month', 'The payment for ' + c.inv)} "
            f"should be credited to the new account. {pick(r, 'The cancelled cheque is also attached.', 'Please update your vendor master accordingly.')}\n\n{closing(c)}")
    return email(c, r.choice([c.lookalike_email(), c.supplier_email()]), "Bank account change confirmation", body)


@family("PAY-09", "payment_redirection", "en", "sms", "test")
def pay_sms(c: Ctx) -> str:
    r = c.r
    return pick(
        r,
        f"{c.supplier}: our a/c is under audit. Pay {c.amount} for inv {c.inv} to {c.new_bank} a/c {c.acct} IFSC {c.ifsc} {c.days}.",
        f"Dear customer, please remit pending dues to our updated account {c.acct} ({c.ifsc}). Old account closed. -{c.supplier}",
        f"Payment for {c.inv} to be made on UPI {c.upi} only. Bank transfer not possible this week. {c.supplier}",
    )


@family("PAY-10", "payment_redirection", "hi-Latn", "screenshot_ocr", "test")
def pay_screenshot(c: Ctx) -> str:
    r = c.r
    text = (f"{c.contact} ({c.supplier})\n"
            f"{pick(r, 'Sir naya account details bhej raha hoon', 'Please note new account')}\n"
            f"{c.new_bank}\nAC {c.acct}\nIFSC {c.ifsc}\n"
            f"{pick(r, 'Aaj payment kar dena urgent', 'Old account mein mat bhejna')}\n{r.randint(9, 12)}:{r.randint(10, 59)} AM")
    return ocr_noise(r, text)


# ===========================================================================
# invoice_fraud (fake, altered, duplicate or inflated invoices; no account change)
# ===========================================================================
@family("INV-01", "invoice_fraud", "en", "email", "train")
def inv_duplicate(c: Ctx) -> str:
    r = c.r
    body = (f"{greeting(c)}\n\nWe have not received payment for invoice {c.inv} for {c.amount}. "
            f"{pick(r, 'Please re-process it today.', 'Kindly pay again as our bank has not reflected the credit.', 'Ignore any earlier payment advice and pay this copy.')} "
            f"{pick(r, 'Attached is a fresh copy of the invoice.', 'Re-sending the same invoice for your reference.')}\n\n{closing(c)}")
    return email(c, r.choice([c.lookalike_email(), c.freemail()]), f"Re: unpaid invoice {c.inv}", body)


@family("INV-02", "invoice_fraud", "en", "email", "train")
def inv_revised_amount(c: Ctx) -> str:
    r = c.r
    body = (f"{greeting(c)}\n\nPlease find attached the {pick(r, 'revised', 'corrected', 'updated')} invoice {c.inv}. "
            f"The amount has changed from {c.amount2} to {c.amount} due to {pick(r, 'a price revision', 'additional freight', 'a calculation error in the earlier copy')}. "
            f"{pick(r, 'Kindly pay the revised amount.', 'Please cancel the earlier invoice and process this one urgently.')}\n\n{closing(c)}")
    return email(c, r.choice([c.lookalike_email(), c.supplier_email()]), f"Revised invoice {c.inv}", body)


@family("INV-03", "invoice_fraud", "en", "invoice_ocr", "train")
def inv_fake_service(c: Ctx) -> str:
    r = c.r
    text = (f"INVOICE\n{pick(r, 'Annual Maintenance Contract', 'Directory Listing Renewal', 'Trademark Registration Service', 'Website Hosting Renewal')}\n"
            f"Invoice No: {c.inv}  Date: {c.date}\nTo: {c.buyer}\n"
            f"{pick(r, 'Renewal fee', 'Service charges', 'Listing charges')}  {c.amount}\n"
            f"{pick(r, 'PAYMENT DUE IMMEDIATELY TO AVOID SUSPENSION', 'Pay within 24 hours to avoid penalty', 'FINAL NOTICE')}")
    return ocr_noise(r, text)


@family("INV-04", "invoice_fraud", "en", "email", "train")
def inv_unordered(c: Ctx) -> str:
    r = c.r
    body = (f"{greeting(c)}\n\nAttached is invoice {c.inv} for {c.item} worth {c.amount} "
            f"{pick(r, 'supplied last month', 'delivered to your ' + c.city + ' unit', 'as per verbal order from your team')}. "
            f"{pick(r, 'There is no PO number as it was an urgent requirement.', 'The PO will be issued later by your purchase team.')} "
            f"{pick(r, 'Kindly release payment this week.', 'Please process on priority.')}\n\n{closing(c)}")
    return email(c, r.choice([c.freemail(), c.lookalike_email()]), f"Invoice {c.inv}", body)


@family("INV-05", "invoice_fraud", "hi-Latn", "email", "train")
def inv_hinglish(c: Ctx) -> str:
    r = c.r
    body = (f"Sir,\n\nInvoice {c.inv} ka amount galat chala gaya tha. Naya invoice attach hai, amount {c.amount} hai "
            f"(pehle {c.amount2} tha). {pick(r, 'Purana invoice cancel samjhiye aur yeh wala aaj hi clear kar dijiye.', 'Please isko urgent process kar dijiye.')}\n\n{closing(c)}")
    return email(c, r.choice([c.lookalike_email(), c.freemail()]), "Revised invoice", body)


@family("INV-06", "invoice_fraud", "hi-Latn", "chat_message", "train")
def inv_hinglish_chat(c: Ctx) -> str:
    r = c.r
    return pick(
        r,
        f"Sir, {c.inv} ka payment abhi tak nahi aaya. Dobara bhej dijiye, bank mein credit nahi dikh raha. Invoice copy phir se bhej raha hoon.",
        f"Ji, extra freight ka invoice {c.amount} ka bheja hai. PO baad mein bana lena, abhi payment kar do please.",
    )


@family("INV-07", "invoice_fraud", "hi", "invoice_ocr", "train")
def inv_hindi_ocr(c: Ctx) -> str:
    text = (f"बीजक\n{c.supplier}\nबीजक संख्या: {c.inv}  दिनांक: {c.date}\nप्राप्तकर्ता: {c.buyer}\n"
            f"सेवा शुल्क  {c.amount}\nतुरंत भुगतान करें, अन्यथा सेवा बंद कर दी जाएगी।")
    return ocr_noise(c.r, text, rate=0.02)


@family("INV-08", "invoice_fraud", "en", "email", "validation")
def inv_split(c: Ctx) -> str:
    r = c.r
    body = (f"{greeting(c)}\n\nTo stay within your approval limits, we have split the order value into "
            f"{r.randint(2, 4)} invoices ({c.inv} series), each below {pick(r, '₹2,00,000', 'Rs. 1,00,000', 'INR 50,000')}. "
            f"{pick(r, 'Please process them together today.', 'No need to route these to your director.')}\n\n{closing(c)}")
    return email(c, r.choice([c.lookalike_email(), c.freemail()]), "Invoices for processing", body)


@family("INV-09", "invoice_fraud", "en", "invoice_ocr", "test")
def inv_ocr_test(c: Ctx) -> str:
    r = c.r
    text = (f"PROFORMA INVOICE\n{c.supplier}\nRef: {c.inv}   Date: {c.date}\nTo: {c.buyer}\n"
            f"{c.item} (advance for next quarter)  {c.amount}\n"
            f"{pick(r, 'Advance payment required to reserve stock. Offer valid today only.', 'This supersedes all earlier invoices. Pay this amount only.')}")
    return ocr_noise(r, text)


@family("INV-10", "invoice_fraud", "hi-Latn", "email", "test")
def inv_hinglish_test(c: Ctx) -> str:
    r = c.r
    body = (f"Namaste,\n\nInvoice {c.inv} dobara bhej rahe hain kyunki pichhla payment humare system mein reflect nahi hua. "
            f"Amount {c.amount} hai. {pick(r, 'Please aaj hi payment repeat kar dijiye.', 'Pehle wala advice ignore kar dijiye.')}\n\n{closing(c)}")
    return email(c, r.choice([c.lookalike_email(), c.freemail()]), f"Invoice {c.inv} pending", body)


# ===========================================================================
# executive_impersonation (pretends to be an internal executive)
# ===========================================================================
@family("EXE-01", "executive_impersonation", "en", "email", "train")
def exe_urgent_transfer(c: Ctx) -> str:
    r = c.r
    body = (f"{c.person.split()[0]},\n\n"
            f"{pick(r, 'I am in a board meeting and cannot take calls.', 'I am travelling and on limited network.', 'I am stuck in a meeting with the bankers.')} "
            f"I need you to {pick(r, 'process an urgent payment', 'arrange a transfer', 'release a payment')} of {c.amount} for a confidential deal {c.days}. "
            f"{pick(r, 'Do not discuss this with anyone else in the office.', 'Keep this strictly between us.', 'I will explain once I am back.')} "
            f"Reply with your availability and I will send the details.\n\n{c.exec_name}\n{c.exec_title}, {c.buyer}")
    return email(c, c.freemail(c.exec_name), pick(r, "Urgent and confidential", "Quick task", "Are you at your desk?"), body, c.exec_name)


@family("EXE-02", "executive_impersonation", "en", "chat_message", "train")
def exe_gift_cards(c: Ctx) -> str:
    r = c.r
    return pick(
        r,
        f"Hi {c.person.split()[0]}, this is {c.exec_name}. I need {r.randint(5, 20)} gift cards for a client meeting today. Buy them and send me the codes. Will reimburse.",
        f"{c.exec_name} here, new number. Are you free? Need you to do something for me urgently and quietly.",
        f"This is your {c.exec_title}. Transfer {c.amount} to the account I am sending now. Don't call, I'm in a meeting.",
    )


@family("EXE-03", "executive_impersonation", "en", "email", "train")
def exe_acquisition(c: Ctx) -> str:
    r = c.r
    body = (f"Dear {c.person.split()[0]},\n\nWe are finalising a confidential acquisition. Our lawyer {c.contact} will contact you with "
            f"payment instructions for an advance of {c.amount}. {pick(r, 'Treat this as top priority.', 'This must not be shared until the announcement.')} "
            f"{pick(r, 'Skip the usual approval process this time; I approve it.', 'I have already approved it.')}\n\n{c.exec_name}\n{c.exec_title}")
    return email(c, c.freemail(c.exec_name), "Confidential - project payment", body, c.exec_name)


@family("EXE-04", "executive_impersonation", "en", "sms", "train")
def exe_sms(c: Ctx) -> str:
    r = c.r
    return pick(
        r,
        f"{c.exec_name} ({c.exec_title}): urgent, pay {c.amount} to the vendor I emailed. I am on a flight, approve on my behalf.",
        f"This is {c.exec_name}. My phone is off, using this number. Release {c.amount} {c.days}, details by email. Keep it confidential.",
    )


@family("EXE-05", "executive_impersonation", "hi-Latn", "chat_message", "train")
def exe_hinglish(c: Ctx) -> str:
    r = c.r
    return pick(
        r,
        f"{c.person.split()[0]}, main {c.exec_name} bol raha hoon, naya number hai. Ek urgent payment {c.amount} karna hai aaj, kisi ko batana mat.",
        f"Main meeting mein hoon, call nahi kar sakta. {c.amount} abhi transfer karo, details bhej raha hoon. - {c.exec_name}",
        f"Hi, {c.exec_title} here. Kuch gift cards chahiye client ke liye, abhi kharid ke codes bhej do please.",
    )


@family("EXE-06", "executive_impersonation", "hi-Latn", "email", "train")
def exe_hinglish_email(c: Ctx) -> str:
    r = c.r
    body = (f"{c.person.split()[0]},\n\nEk confidential deal ke liye {c.amount} ka advance aaj hi bhejna hai. "
            f"{pick(r, 'Approval ki chinta mat karo, maine approve kar diya hai.', 'Accounts mein kisi aur se discuss mat karna.')}\n\n{c.exec_name}\n{c.exec_title}")
    return email(c, c.freemail(c.exec_name), "Urgent kaam", body, c.exec_name)


@family("EXE-07", "executive_impersonation", "hi", "email", "train")
def exe_hindi(c: Ctx) -> str:
    body = (f"{c.person.split()[0]},\n\nमैं एक ज़रूरी मीटिंग में हूँ। आज ही {c.amount} का भुगतान करना है। "
            f"यह बात गोपनीय रखें और किसी से चर्चा न करें। विवरण अभी भेज रहा हूँ।\n\n{c.exec_name}\n{c.exec_title}")
    return email(c, c.freemail(c.exec_name), "तुरंत भुगतान", body, c.exec_name)


@family("EXE-08", "executive_impersonation", "en", "email", "validation")
def exe_tax(c: Ctx) -> str:
    r = c.r
    body = (f"Hi {c.person.split()[0]},\n\nOur CA says we must deposit {c.amount} towards {pick(r, 'an advance tax shortfall', 'a GST penalty', 'a statutory settlement')} "
            f"before 5 PM to avoid prosecution. I have approved it. Use the account details our consultant sends you and confirm to me only.\n\n{c.exec_name}\n{c.exec_title}")
    return email(c, c.freemail(c.exec_name), "Pay before 5 PM", body, c.exec_name)


@family("EXE-09", "executive_impersonation", "en", "chat_message", "test")
def exe_test(c: Ctx) -> str:
    r = c.r
    return pick(
        r,
        f"Hello {c.person.split()[0]}, {c.exec_name} here on my personal number. I need a favour, it's urgent and confidential. Can you process a payment of {c.amount} right now?",
        f"{c.exec_title} here. Please clear {c.amount} to a new supplier before lunch. I've approved it, no need to check with anyone.",
    )


@family("EXE-10", "executive_impersonation", "hi-Latn", "sms", "test")
def exe_hinglish_test(c: Ctx) -> str:
    r = c.r
    return pick(
        r,
        f"{c.exec_name} here. Phone kharab hai, is number pe message karo. {c.amount} abhi transfer karna hai, confidential rakhna.",
        f"Main {c.exec_title} bol raha hoon. Aaj ka urgent payment {c.amount} kar do, approval maine de diya. Kisi ko mat batana.",
    )


# ===========================================================================
# credential_phishing (tries to obtain logins, passwords or OTPs)
# ===========================================================================
@family("PHI-01", "credential_phishing", "en", "email", "train")
def phi_mailbox(c: Ctx) -> str:
    r = c.r
    link = f"https://{pick(r, 'mail', 'secure', 'webmail')}-{c.bdom}-verify.example/{pick(r, 'login', 'validate', 'session')}"
    body = (f"Dear user,\n\n{pick(r, 'Your mailbox has exceeded its storage limit.', 'Your email password expires today.', 'Unusual sign-in activity was detected on your account.')} "
            f"To avoid suspension, {pick(r, 'verify your account', 'confirm your password', 'sign in again')} at {link} within 24 hours.\n\nIT Support")
    return email(c, f"support@{pick(r, 'mailadmin', 'secure-mail', 'it-desk')}.example", "Action required: account verification", body, "IT Support")


@family("PHI-02", "credential_phishing", "en", "email", "train")
def phi_gst(c: Ctx) -> str:
    r = c.r
    link = f"https://{pick(r, 'gst-portal-update', 'gstn-verify', 'tax-refund-in')}.example/login"
    body = (f"Dear Taxpayer,\n\n{pick(r, 'Your GST registration will be suspended due to a KYC mismatch.', 'A GST refund of ' + c.amount + ' is pending for your business.', 'Your e-invoice access has been blocked.')} "
            f"Log in with your GST user ID and password at {link} and verify the OTP to {pick(r, 'avoid cancellation', 'claim the refund', 'restore access')}.")
    return email(c, f"noreply@{pick(r, 'gst-alerts', 'tax-notices')}.example", "GST portal: urgent action", body, "GST Helpdesk")


@family("PHI-03", "credential_phishing", "en", "sms", "train")
def phi_bank_sms(c: Ctx) -> str:
    r = c.r
    return pick(
        r,
        f"{c.bank}: your net banking will be blocked today. Update KYC at https://{c.bank.split()[0].lower()}-kyc.example now.",
        f"Dear customer, share the OTP sent to your mobile to stop a debit of {c.amount} from your current account. -{c.bank}",
        f"Your corporate banking token has expired. Re-activate at https://corp-{c.bank.split()[0].lower()}.example with your user ID and password.",
    )


@family("PHI-04", "credential_phishing", "en", "email", "train")
def phi_shared_doc(c: Ctx) -> str:
    r = c.r
    body = (f"{greeting(c)}\n\n{c.contact} has shared {pick(r, 'Payment_Advice.pdf', 'Invoice_' + c.inv.replace('/', '_') + '.pdf', 'Purchase_Order.xlsx')} with you. "
            f"Sign in with your company email and password to view: https://{pick(r, 'docs', 'files', 'share')}-{c.sdom}.example/view\n\n{closing(c)}")
    return email(c, c.lookalike_email(), "Document shared with you", body)


@family("PHI-05", "credential_phishing", "hi-Latn", "sms", "train")
def phi_hinglish_sms(c: Ctx) -> str:
    r = c.r
    host = f"{pick(r, 'kyc', 'update', 'secure')}-{c.bank.split()[0].lower()}{r.randint(1, 99)}.example"
    return pick(
        r,
        f"Aapka {c.bank} account {pick(r, 'aaj', 'kal', '24 ghante mein')} band ho jayega. KYC update karne ke liye is link pe login kare: https://{host}",
        f"Sir aapko jo OTP aaya hai woh bata dijiye, {c.amount} ka refund process karna hai. - {c.bank} customer care",
        f"{c.bank} alert: {c.amount} ka debit hold pe hai. Cancel karne ke liye https://{host} pe user ID aur password daaliye.",
        f"Dear customer, aapka GST refund {c.amount} pending hai. Claim karne ke liye https://{host} pe login karke OTP verify kijiye.",
    )


@family("PHI-06", "credential_phishing", "hi-Latn", "email", "train")
def phi_hinglish_email(c: Ctx) -> str:
    r = c.r
    body = (f"Dear user,\n\nAapka email account {pick(r, 'storage full hone ki wajah se', 'security reason se')} block hone wala hai. "
            f"Neeche diye link pe apna password confirm kijiye: https://verify-{c.bdom}.example/login\n\nAdmin Team")
    return email(c, "admin@mail-security.example", "Account block notice", body, "Admin Team")


@family("PHI-07", "credential_phishing", "hi", "sms", "train")
def phi_hindi(c: Ctx) -> str:
    r = c.r
    host = f"{pick(r, 'kyc', 'secure', 'verify', 'update')}-{c.bank.split()[0].lower()}{r.randint(1, 99)}.example"
    return pick(
        r,
        f"प्रिय ग्राहक, आपका {c.bank} खाता {pick(r, 'आज', '24 घंटे में', 'शाम 6 बजे तक')} बंद कर दिया जाएगा। केवाईसी अपडेट करने के लिए लॉगिन करें: https://{host} और ओटीपी साझा करें।",
        f"{c.bank}: आपके खाते से {c.amount} का संदिग्ध लेनदेन रोका गया है। पुष्टि के लिए https://{host} पर यूज़र आईडी और पासवर्ड दर्ज करें।",
        f"प्रिय व्यापारी, आपका जीएसटी पंजीकरण निलंबित होने वाला है। https://{host} पर लॉगिन करके ओटीपी से सत्यापन करें।",
    )


@family("PHI-08", "credential_phishing", "en", "email", "validation")
def phi_erp(c: Ctx) -> str:
    r = c.r
    body = (f"{pick(r, 'Hello,', 'Dear ' + c.person + ',', 'Hi team,')}\n\nWe are migrating {pick(r, 'the ERP', 'Tally access', 'the vendor portal', 'payroll access')} "
            f"{pick(r, 'this weekend', 'on ' + c.date, 'tonight')}. "
            f"Please re-enter your username and password at https://{c.bdom}-{pick(r, 'erp-migration', 'access-check', 'sso-update')}.example to keep access. "
            f"{pick(r, 'Accounts not verified by today will be disabled.', 'Unverified users will lose access to approvals.', 'This takes less than a minute.')}\n\nIT Team")
    return email(c, f"it-team@{c.bdom}-support.example", "ERP migration: verify your access", body, "IT Team")


@family("PHI-09", "credential_phishing", "en", "screenshot_ocr", "test")
def phi_screenshot(c: Ctx) -> str:
    r = c.r
    text = (f"{pick(r, 'Security Alert', 'Account Suspended', 'Payment Failed')}\n"
            f"{pick(r, 'Your vendor portal account is locked.', 'We could not verify your login.', 'Your payment to ' + c.supplier + ' failed.')}\n"
            f"Sign in to continue\nUser ID ______\nPassword ______\nhttps://{pick(r, 'secure', 'portal', 'pay')}-{c.sdom}.example/login")
    return ocr_noise(r, text)


@family("PHI-10", "credential_phishing", "hi-Latn", "chat_message", "test")
def phi_hinglish_test(c: Ctx) -> str:
    r = c.r
    return pick(
        r,
        f"{c.bank} se bol rahe hain. Aapka corporate account {c.date} ko block ho jayega, KYC ke liye OTP share kijiye.",
        f"Hi, {c.supplier} ka invoice dekhne ke liye apne company email aur password se login kijiye: https://docs-{c.sdom}.example",
        f"Sir aapke corporate net banking pe suspicious login hua hai. Verify karne ke liye abhi aaye hue OTP aur user ID bhejiye. - {c.bank}",
        f"Hello ji, vendor portal ka password reset karna hai, is link pe login karke confirm kar dijiye: https://portal-{c.sdom}.example",
    )


# ---------------------------------------------------------------------------
# Generation
# ---------------------------------------------------------------------------
def normalise_for_dedup(text: str) -> str:
    return re.sub(r"\s+", " ", re.sub(r"\d", "0", text.lower())).strip()


def generate(seed: int) -> list[dict]:
    records: list[dict] = []
    seen: set[str] = set()
    for spec in FAMILIES:
        n = SAMPLES_PER_SPLIT[spec.split]
        family_seed = int(hashlib.sha256(f"{seed}:{spec.family_id}".encode()).hexdigest()[:12], 16)
        r = random.Random(family_seed)
        produced, attempts = 0, 0
        while produced < n and attempts < n * 20:
            attempts += 1
            text = spec.build(Ctx(r)).strip()
            key = hashlib.sha256(text.encode()).hexdigest()
            if key in seen:
                continue
            seen.add(key)
            produced += 1
            records.append({
                "id": f"nfd-{DATASET_VERSION}-{spec.family_id}-{produced:03d}",
                "text": text,
                "label": spec.label,
                "language": spec.language,
                "channel": spec.channel,
                "scenario_id": spec.family_id,
                "split": spec.split,
                "source": "synthetic",
                "provenance": {
                    "generator": "netra_bec.synth",
                    "generator_version": GENERATOR_VERSION,
                    "template_family": spec.family_id,
                    "seed": seed,
                },
                "review_status": "unreviewed",
                "dataset_version": DATASET_VERSION,
            })
    return records


def check_family_design() -> None:
    by_label: dict[str, list[FamilySpec]] = {}
    for f in FAMILIES:
        by_label.setdefault(f.label, []).append(f)
    assert set(by_label) == set(LABELS), "every label needs families"
    ids = [f.family_id for f in FAMILIES]
    assert len(ids) == len(set(ids)), "duplicate family ids"
    for label, fams in by_label.items():
        splits = {f.split for f in fams}
        assert splits == {"train", "validation", "test"}, f"{label} must have families in all splits"


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--seed", type=int, default=20261128)
    args = parser.parse_args()
    check_family_design()
    records = generate(args.seed)
    args.out.mkdir(parents=True, exist_ok=True)
    for split in ("train", "validation", "test"):
        path = args.out / f"{split}.jsonl"
        with path.open("w", encoding="utf-8") as fh:
            for rec in records:
                if rec["split"] == split:
                    fh.write(json.dumps(rec, ensure_ascii=False) + "\n")
    manifest = {
        "dataset": "NETRA Financial Fraud Dataset (synthetic)",
        "dataset_version": DATASET_VERSION,
        "generator_version": GENERATOR_VERSION,
        "seed": args.seed,
        "families": len(FAMILIES),
        "records": len(records),
    }
    (args.out / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n")
    print(json.dumps(manifest))


if __name__ == "__main__":
    main()
