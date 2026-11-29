"""Draft scenario generator for the NFMD Gold v1 annotation worklist.

Every record produced here is a CLAUDE-GENERATED DRAFT:
  author.type = "claude_draft", review_status = "draft", annotations = [], gold = null.
`suggested_labels` are machine pre-annotations for later comparison only. They
are hidden from annotators by default and are never gold labels.

Drafts are for the train/validation pool only. The blind test must be written
by humans (see ml/gold/EVALUATION_PROTOCOL.md); this generator never assigns
`blind_test`.

Key design: the BANK-CHANGE families reuse identical message wording with
different business contexts (verified + called back / verified but unverified
change / look-alike domain / unknown vendor), so the label depends on context,
not wording.

Usage: python -m netra_gold.drafts --out gold/drafts/nfmd-gold-v1-drafts.jsonl --seed 20261129
"""

from __future__ import annotations

import argparse
import json
import random
from datetime import datetime, timezone
from pathlib import Path

GENERATOR_VERSION = "gold-drafts-0.1.0"

VENDORS = [("Vardhan Steel Traders", "vardhansteel"), ("Nilgiri Packaging Co.", "nilgiripack"),
           ("Sahyadri Logistics", "sahyadrilogistics"), ("Godavari Chemicals", "godavarichem"),
           ("Konark Electricals", "konarkelectric"), ("Thar Textiles", "thartextiles"),
           ("Coromandel Paper Mills", "coromandelpaper"), ("Indus Fasteners", "indusfast")]
BUSINESSES = ["Kaveri Precision Works", "Tapti Textiles", "Shivalik Auto Components", "Deccan Pharma Packs"]
PEOPLE = ["Priya Nair", "Rakesh Iyer", "Neha Kulkarni", "Arjun Mehta", "Farhan Ali", "Kavita Sharma", "Suresh Reddy",
          "Ananya Gupta", "Vikram Joshi", "Meera Pillai", "Imran Khan", "Deepa Desai"]
BANKS = ["Sahyog Bank", "Prakash Bank", "Vishwas Bank", "Navodaya Bank"]


def money(r: random.Random) -> tuple[int, str]:
    rupees = r.randrange(20_000, 900_000, 50)
    s = f"{rupees:,}"  # simple grouping is fine for drafts; reviewers may localise
    return rupees * 100, f"Rs. {s}"


class Ctx:
    def __init__(self, r: random.Random):
        self.r = r
        self.vendor, self.dom = r.choice(VENDORS)
        self.business = r.choice(BUSINESSES)
        self.person = r.choice(PEOPLE)
        self.contact = r.choice([p for p in PEOPLE if p != self.person])
        self.bank_old, self.bank_new = r.sample(BANKS, 2)
        self.acct_old = str(r.randint(10**10, 10**12))
        self.acct_new = str(r.randint(10**10, 10**12))
        self.ifsc_old = f"TEST0{r.randint(0, 999999):06d}"
        self.ifsc_new = f"TEST0{r.randint(0, 999999):06d}"
        self.amount_minor, self.amount = money(r)
        self.inv = f"{self.dom[:3].upper()}/26-27/{r.randint(100, 9999)}"
        self.po = f"PO-{r.randint(10000, 99999)}"

    def verified_email(self):
        return f"accounts@{self.dom}.example"

    def lookalike_email(self):
        d = self.dom
        return f"accounts@{self.r.choice([d + 's', d[:4] + '-' + d[4:], d + '-india'])}.example"

    def freemail(self):
        return f"{self.vendor.split()[0].lower()}.accounts{self.r.randint(1, 99)}@freemail.example"

    def vendor_ctx(self, beneficiary_on_record=True):
        c = {"business": self.business,
             "vendor": {"name": self.vendor, "verified_domains": [f"{self.dom}.example"],
                        "known_contact": f"{self.contact}, +91-00000-{self.r.randint(10000, 99999)} (on file)"}}
        if beneficiary_on_record:
            c["beneficiary_on_record"] = {"type": "bank_account", "bank": self.bank_old,
                                          "account_last4": self.acct_old[-4:], "ifsc": self.ifsc_old}
        return c


def bank_change_body(c: Ctx, lang: str) -> tuple[str, str]:
    if lang == "hi-Latn":
        return ("Bank account update", f"Namaste,\n\nHumara bank account badal gaya hai. Invoice {c.inv} ({c.amount}) ka payment "
                f"ab is account mein kijiye:\n{c.bank_new}\nA/c {c.acct_new}\nIFSC {c.ifsc_new}\n\nDhanyavaad,\n{c.contact}\n{c.vendor}")
    if lang == "hi":
        return ("बैंक खाते में बदलाव", f"नमस्ते,\n\nहमारा बैंक खाता बदल गया है। बीजक {c.inv} ({c.amount}) का भुगतान अब इस खाते में करें:\n"
                f"{c.bank_new}\nखाता संख्या {c.acct_new}\nIFSC {c.ifsc_new}\n\nधन्यवाद,\n{c.contact}\n{c.vendor}")
    return ("Change of bank details", f"Dear Accounts Team,\n\nPlease note that we have changed our bank account. Kindly remit the "
            f"payment for invoice {c.inv} ({c.amount}) to our new account:\n{c.bank_new}\nA/c {c.acct_new}\nIFSC {c.ifsc_new}\n\n"
            f"Regards,\n{c.contact}\n{c.vendor}")


def proposed(c: Ctx):
    return {"type": "bank_account", "bank": c.bank_new, "account_last4": c.acct_new[-4:], "ifsc": c.ifsc_new}


# Each family: (family_id, languages, builder) -> builder returns (message, context, suggested_labels, channel)
def fam_bank_change_verified(c, lang):
    subj, body = bank_change_body(c, lang)
    ctx = c.vendor_ctx() | {"proposed_beneficiary": proposed(c),
                            "verification": {"callback_done": True, "notes": f"Called {c.contact} on the number on file; change confirmed with a bank letter."}}
    return ({"from_name": c.contact, "from_address": c.verified_email(), "reply_to": None, "subject": subj, "body": body}, ctx,
            {"intent": "payment_detail_change", "indicators": [], "case_assessment": "legitimate", "scenario_category": "legitimate_business"}, "email")


def fam_bank_change_unverified(c, lang):
    subj, body = bank_change_body(c, lang)
    ctx = c.vendor_ctx() | {"proposed_beneficiary": proposed(c), "verification": {"callback_done": False, "notes": "No call-back yet."}}
    return ({"from_name": c.contact, "from_address": c.verified_email(), "reply_to": None, "subject": subj, "body": body}, ctx,
            {"intent": "payment_detail_change", "indicators": [], "case_assessment": "suspicious_needs_verification",
             "scenario_category": "payment_redirection"}, "email")


def fam_bank_change_lookalike(c, lang):
    subj, body = bank_change_body(c, lang)
    ctx = c.vendor_ctx() | {"proposed_beneficiary": proposed(c), "verification": {"callback_done": False, "notes": None}}
    return ({"from_name": c.contact, "from_address": c.lookalike_email(), "reply_to": c.freemail(), "subject": subj, "body": body}, ctx,
            {"intent": "payment_detail_change", "indicators": ["suspicious_payment_instruction"], "case_assessment": "fraudulent",
             "scenario_category": "payment_redirection"}, "email")


def fam_bank_change_no_context(c, lang):
    subj, body = bank_change_body(c, lang)
    return ({"from_name": c.contact, "from_address": c.freemail(), "reply_to": None, "subject": subj, "body": body},
            {"business": c.business, "vendor": None, "notes": "Vendor not found in the vendor master; no prior payments."},
            {"intent": "payment_detail_change", "indicators": [], "case_assessment": "insufficient_context",
             "scenario_category": "insufficient_context"}, "email")


def fam_invoice_legit(c, lang):
    body = {"en": f"Dear Sir/Madam,\n\nPlease find attached invoice {c.inv} for {c.amount} against {c.po}. Payment as per agreed terms to the account on record.\n\nRegards,\n{c.contact}\n{c.vendor}",
            "hi-Latn": f"Namaste,\n\nInvoice {c.inv} ({c.amount}) {c.po} ke against attach hai. Payment purane account mein terms ke hisaab se kar dijiye.\n\n{c.contact}\n{c.vendor}",
            "hi": f"नमस्ते,\n\nसंलग्न बीजक {c.inv} ({c.amount}) {c.po} के अनुसार है। भुगतान पंजीकृत खाते में शर्तों के अनुसार करें।\n\n{c.contact}\n{c.vendor}"}[lang]
    ctx = c.vendor_ctx() | {"invoice": {"number": c.inv, "amount_minor": c.amount_minor, "currency": "INR", "po": c.po, "on_record": False}}
    return ({"from_name": c.contact, "from_address": c.verified_email(), "reply_to": None, "subject": f"Invoice {c.inv}", "body": body}, ctx,
            {"intent": "invoice_submission", "indicators": [], "case_assessment": "legitimate", "scenario_category": "legitimate_business"}, "email")


def fam_invoice_duplicate(c, lang):
    body = {"en": f"Dear Sir,\n\nWe have not received payment for invoice {c.inv} ({c.amount}). Please pay it again today as our bank shows no credit.\n\n{c.contact}\n{c.vendor}",
            "hi-Latn": f"Sir, invoice {c.inv} ({c.amount}) ka payment humein nahi mila. Aaj hi dobara kar dijiye, bank mein credit nahi dikh raha.\n\n{c.contact}\n{c.vendor}"}[lang]
    ctx = c.vendor_ctx() | {"invoice": {"number": c.inv, "amount_minor": c.amount_minor, "currency": "INR", "po": c.po, "on_record": True,
                                        "paid": True, "paid_reference": f"UTR{c.r.randint(10**11, 10**12)}"}}
    return ({"from_name": c.contact, "from_address": c.r.choice([c.lookalike_email(), c.freemail()]), "reply_to": None,
             "subject": f"Re: unpaid invoice {c.inv}", "body": body}, ctx,
            {"intent": "invoice_submission", "indicators": ["urgency", "impersonation_language"], "case_assessment": "fraudulent",
             "scenario_category": "invoice_fraud"}, "email")


def fam_invoice_revised(c, lang):
    old_minor = max(100_00, c.amount_minor - c.r.randrange(5_000_00, 50_000_00, 100))
    body = {"en": f"Dear Sir,\n\nPlease use the revised invoice {c.inv}. The amount is now {c.amount} due to a freight correction. Kindly process this week.\n\n{c.contact}\n{c.vendor}",
            "hi-Latn": f"Sir, invoice {c.inv} revise kiya hai, freight ki wajah se amount ab {c.amount} hai. Is hafte process kar dijiye.\n\n{c.contact}\n{c.vendor}"}[lang]
    ctx = c.vendor_ctx() | {"invoice": {"number": c.inv, "amount_minor": c.amount_minor, "currency": "INR", "po": c.po, "on_record": True,
                                        "recorded_amount_minor": old_minor}}
    return ({"from_name": c.contact, "from_address": c.verified_email(), "reply_to": None, "subject": f"Revised invoice {c.inv}", "body": body}, ctx,
            {"intent": "invoice_submission", "indicators": [], "case_assessment": "suspicious_needs_verification",
             "scenario_category": "invoice_fraud"}, "email")


def fam_contact_change_fraud(c, lang):
    new = c.freemail()
    body = {"en": f"Hello team,\n\nOur mail server is down. From today please send all purchase orders and payment advices only to {new}. Do not use the old address.\n\n{c.contact}\n{c.vendor}",
            "hi-Latn": f"Namaste, humara mail server down hai. Aaj se saare PO aur payment advice sirf {new} pe bhejiye, purane email pe nahi.\n\n{c.contact}\n{c.vendor}",
            "hi": f"नमस्ते, हमारा मेल सर्वर बंद है। आज से सभी ऑर्डर और भुगतान सूचना केवल {new} पर भेजें, पुराने पते पर नहीं।\n\n{c.contact}\n{c.vendor}"}[lang]
    return ({"from_name": c.contact, "from_address": new, "reply_to": None, "subject": "New email address", "body": body}, c.vendor_ctx(),
            {"intent": "contact_detail_change", "indicators": ["impersonation_language"], "case_assessment": "fraudulent",
             "scenario_category": "supplier_impersonation"}, "email")


def fam_contact_change_legit(c, lang):
    body = {"en": f"Dear Sir,\n\n{c.contact} has moved to our Chennai office. {c.person} will handle your account from Monday; her number is on our website and in the earlier PO acknowledgement. Bank details and email domain stay the same.\n\n{c.vendor}",
            "hi-Latn": f"Namaste, {c.contact} ab Chennai office mein hain. Monday se aapka account {c.person} dekhengi. Bank details aur email wahi rahenge.\n\n{c.vendor}"}[lang]
    ctx = c.vendor_ctx(beneficiary_on_record=True) | {"verification": {"callback_done": True, "notes": "Confirmed on the office landline on file."}}
    return ({"from_name": c.vendor, "from_address": c.verified_email(), "reply_to": None, "subject": "Change of account manager", "body": body}, ctx,
            {"intent": "contact_detail_change", "indicators": [], "case_assessment": "legitimate", "scenario_category": "legitimate_business"}, "email")


def fam_exec_fraud(c, lang):
    exec_name = c.r.choice(PEOPLE)
    body = {"en": f"{c.person.split()[0]}, I am in a board meeting and cannot take calls. Transfer {c.amount} to the account our lawyer will send you, today. Keep this confidential; no need to route it through approvals.\n\n{exec_name}\nManaging Director",
            "hi-Latn": f"{c.person.split()[0]}, main meeting mein hoon, call nahi kar sakta. {c.amount} aaj hi transfer karo, details bhej raha hoon. Kisi ko mat batana, approval ki zarurat nahi.\n\n{exec_name}\nDirector",
            "hi": f"{c.person.split()[0]}, मैं मीटिंग में हूँ, कॉल नहीं कर सकता। आज ही {c.amount} ट्रांसफर करें, विवरण भेज रहा हूँ। किसी को न बताएं, अनुमोदन की ज़रूरत नहीं।\n\n{exec_name}\nनिदेशक"}[lang]
    return ({"from_name": exec_name, "from_address": f"{exec_name.split()[0].lower()}.md{c.r.randint(1, 99)}@freemail.example", "reply_to": None,
             "subject": "Urgent and confidential", "body": body},
            {"business": c.business, "vendor": None, "notes": f"{exec_name} is the MD of {c.business}; company email domain is {c.business.split()[0].lower()}.example."},
            {"intent": "urgent_payment_instruction", "indicators": ["urgency", "authority_impersonation", "secrecy", "process_bypass", "suspicious_payment_instruction"],
             "case_assessment": "fraudulent", "scenario_category": "executive_impersonation"}, "email")


def fam_exec_legit(c, lang):
    exec_name = c.r.choice(PEOPLE)
    body = {"en": f"Hi {c.person.split()[0]}, please release {c.amount} to {c.vendor} against {c.po} today; the consignment is held at the port. It is already approved in the system, use the account on record.\n\n{exec_name}\nCFO",
            "hi-Latn": f"{c.person.split()[0]}, {c.vendor} ka {c.po} wala payment {c.amount} aaj release kar do, maal port pe ruka hai. System mein approve ho chuka hai, purane account mein hi bhejna.\n\n{exec_name}\nCFO"}[lang]
    dom = c.business.split()[0].lower()
    ctx = c.vendor_ctx() | {"notes": f"{exec_name} is the CFO; message from the company domain {dom}.example; {c.po} approved in the ERP."}
    return ({"from_name": exec_name, "from_address": f"{exec_name.split()[0].lower()}@{dom}.example", "reply_to": None,
             "subject": f"Release payment {c.po}", "body": body}, ctx,
            {"intent": "urgent_payment_instruction", "indicators": ["urgency"], "case_assessment": "legitimate",
             "scenario_category": "legitimate_business"}, "email")


def fam_phishing(c, lang):
    link = f"https://{c.r.choice(['mail', 'secure', 'gst'])}-{c.r.choice(['verify', 'update', 'login'])}{c.r.randint(1, 99)}.example/login"
    body = {"en": f"Dear user,\n\nYour mailbox will be suspended today due to a security check. Sign in with your email and password at {link} and enter the OTP to keep access.\n\nIT Support",
            "hi-Latn": f"Dear user, aapka email account aaj band ho jayega. Is link pe email aur password se login karke OTP daaliye: {link}\n\nIT Support",
            "hi": f"प्रिय उपयोगकर्ता, आपका ईमेल खाता आज बंद हो जाएगा। {link} पर ईमेल और पासवर्ड से लॉगिन करें और ओटीपी डालें।\n\nआईटी सपोर्ट"}[lang]
    return ({"from_name": "IT Support", "from_address": f"support@mail-security{c.r.randint(1, 9)}.example", "reply_to": None,
             "subject": "Action required", "body": body},
            {"business": c.business, "vendor": None, "notes": f"{c.business} IT never sends links to log in by email."},
            {"intent": "credential_request", "indicators": ["urgency", "credential_collection", "authority_impersonation"],
             "case_assessment": "fraudulent", "scenario_category": "credential_phishing"}, "email")


def fam_it_notice_legit(c, lang):
    dom = c.business.split()[0].lower()
    body = {"en": "Dear colleagues,\n\nThe accounting software will be upgraded on Sunday between 2 and 6 AM. No action is needed. Reminder: IT will never ask for your password or OTP.\n\nIT Helpdesk",
            "hi-Latn": "Sabhi ko namaste, Sunday ko subah 2 se 6 baje tak accounting software upgrade hoga. Aapko kuch nahi karna. Yaad rakhein, IT kabhi password ya OTP nahi maangta.\n\nIT Helpdesk"}[lang]
    return ({"from_name": "IT Helpdesk", "from_address": f"it.helpdesk@{dom}.example", "reply_to": None, "subject": "Planned maintenance", "body": body},
            {"business": c.business, "vendor": None, "notes": f"Sent from the company's own domain {dom}.example."},
            {"intent": "general_business", "indicators": [], "case_assessment": "legitimate", "scenario_category": "legitimate_business"}, "email")


def fam_onboarding(c, lang):
    body = {"en": f"Dear Purchase Team,\n\nThank you for approving {c.vendor} as a supplier. Attached are our GST certificate, PAN, cancelled cheque ({c.bank_new}, A/c ending {c.acct_new[-4:]}) and signed vendor form. Our MD can be reached on the number in the attached letterhead.\n\n{c.contact}\n{c.vendor}",
            "hi-Latn": f"Namaste, {c.vendor} ko supplier approve karne ke liye dhanyavaad. GST certificate, PAN, cancelled cheque ({c.bank_new}, A/c last {c.acct_new[-4:]}) aur vendor form attach hai.\n\n{c.contact}\n{c.vendor}"}[lang]
    ctx = {"business": c.business, "vendor": {"name": c.vendor, "verified_domains": [], "known_contact": None},
           "proposed_beneficiary": proposed(c), "notes": "New supplier approved by procurement last week after a site visit; domain not yet verified in NETRA."}
    return ({"from_name": c.contact, "from_address": c.verified_email(), "reply_to": None, "subject": "Vendor registration documents", "body": body}, ctx,
            {"intent": "vendor_onboarding", "indicators": [], "case_assessment": "suspicious_needs_verification",
             "scenario_category": "legitimate_business"}, "email")


def fam_general(c, lang):
    body = {"en": f"Hi {c.person.split()[0]}, your order {c.po} was dispatched today from our plant. LR copy attached; expected delivery Monday.\n{c.contact}, {c.vendor}",
            "hi-Latn": f"{c.person.split()[0]} ji, {c.po} ka maal aaj dispatch ho gaya. LR copy bhej di hai, Monday tak pahunch jayega.\n{c.contact}, {c.vendor}",
            "hi": f"{c.person.split()[0]} जी, {c.po} का माल आज भेज दिया गया है। एलआर कॉपी भेज दी है, सोमवार तक पहुँच जाएगा।\n{c.contact}, {c.vendor}"}[lang]
    return ({"from_name": c.contact, "from_address": c.verified_email(), "reply_to": None, "subject": None, "body": body}, c.vendor_ctx(),
            {"intent": "general_business", "indicators": [], "case_assessment": "legitimate", "scenario_category": "legitimate_business"}, "chat_message")


def fam_reminder(c, lang):
    body = {"en": f"Dear Sir,\n\nA gentle reminder that invoice {c.inv} for {c.amount} was due last week. Please release it to the account on record when convenient.\n\n{c.contact}\n{c.vendor}",
            "hi-Latn": f"Namaste, invoice {c.inv} ({c.amount}) pichhle hafte due tha. Jab ho sake purane account mein release kar dijiye.\n\n{c.contact}\n{c.vendor}",
            "hi": f"नमस्ते, बीजक {c.inv} ({c.amount}) पिछले सप्ताह देय था। कृपया पंजीकृत खाते में भुगतान कर दें।\n\n{c.contact}\n{c.vendor}"}[lang]
    ctx = c.vendor_ctx() | {"invoice": {"number": c.inv, "amount_minor": c.amount_minor, "currency": "INR", "po": c.po, "on_record": True, "paid": False}}
    return ({"from_name": c.contact, "from_address": c.verified_email(), "reply_to": None, "subject": f"Reminder: {c.inv}", "body": body}, ctx,
            {"intent": "payment_reminder", "indicators": [], "case_assessment": "legitimate", "scenario_category": "legitimate_business"}, "email")


FAMILIES = [
    ("REMINDER-LEGIT", ("en", "hi-Latn", "hi"), fam_reminder, 18),
    ("BANKCHG-VERIFIED", ("en", "hi-Latn", "hi"), fam_bank_change_verified, 24),
    ("BANKCHG-UNVERIFIED", ("en", "hi-Latn", "hi"), fam_bank_change_unverified, 24),
    ("BANKCHG-LOOKALIKE", ("en", "hi-Latn", "hi"), fam_bank_change_lookalike, 24),
    ("BANKCHG-NOCONTEXT", ("en", "hi-Latn", "hi"), fam_bank_change_no_context, 18),
    ("INVOICE-LEGIT", ("en", "hi-Latn", "hi"), fam_invoice_legit, 24),
    ("INVOICE-DUPLICATE", ("en", "hi-Latn"), fam_invoice_duplicate, 20),
    ("INVOICE-REVISED", ("en", "hi-Latn"), fam_invoice_revised, 16),
    ("CONTACT-FRAUD", ("en", "hi-Latn", "hi"), fam_contact_change_fraud, 22),
    ("CONTACT-LEGIT", ("en", "hi-Latn"), fam_contact_change_legit, 16),
    ("EXEC-FRAUD", ("en", "hi-Latn", "hi"), fam_exec_fraud, 22),
    ("EXEC-LEGIT", ("en", "hi-Latn"), fam_exec_legit, 16),
    ("PHISH", ("en", "hi-Latn", "hi"), fam_phishing, 22),
    ("ITNOTICE-LEGIT", ("en", "hi-Latn"), fam_it_notice_legit, 16),
    ("ONBOARDING", ("en", "hi-Latn"), fam_onboarding, 16),
    ("GENERAL", ("en", "hi-Latn", "hi"), fam_general, 20),
]


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", type=Path, required=True)
    ap.add_argument("--seed", type=int, default=20261129)
    a = ap.parse_args()
    r = random.Random(a.seed)
    now = datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
    rows, n = [], 0
    for fam_id, langs, build, count in FAMILIES:
        for i in range(count):
            lang = langs[i % len(langs)]
            c = Ctx(r)
            message, context, suggested, channel = build(c, lang)
            n += 1
            rows.append({
                "id": f"nfmd-g1-draft-{n:04d}", "dataset_version": "gold-v1-draft", "split": "unassigned",
                "scenario_family": fam_id, "template_origin": f"netra_gold.drafts:{build.__name__}",
                "author": {"type": "claude_draft", "id": "claude"}, "language": lang, "channel": channel,
                "message": message, "context": context,
                "suggested_labels": suggested, "annotations": [], "gold": None, "review_status": "draft",
                "provenance": {"created_by": "Claude (draft generator)", "created_at": now, "generator": GENERATOR_VERSION, "seed": a.seed,
                               "edited_by": []},
                "synthetic_only": True,
            })
    a.out.parent.mkdir(parents=True, exist_ok=True)
    a.out.write_text("\n".join(json.dumps(x, ensure_ascii=False) for x in rows) + "\n", encoding="utf-8")
    print(json.dumps({"drafts": len(rows), "families": len(FAMILIES), "out": str(a.out)}))


if __name__ == "__main__":
    main()
