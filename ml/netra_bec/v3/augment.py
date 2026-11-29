"""Controlled supplementary data for Tasks B/C (intent, indicators): TRAINING/EVAL SUPPORT ONLY.

Written because the 318 NFMD drafts have ZERO examples of 4 intents and 3 indicators
(reports/audit/coverage-gaps-v2.json). Each scenario family has one Claude-written template
per language, filled deterministically from a NEW fictional vendor pool (disjoint from the
drafts). Labels come from the family specification (`label_source = generator_spec`).
These records are synthetic, never human-reviewed, never authentic, and never enter the
application database.

Whole families (all languages and fills) are assigned to ONE split, so translations and
slot-fill variants never cross train/validation/test.

  python -m netra_bec.v3.augment --out data/netra-bec-v3/intent/generated.jsonl
"""

from __future__ import annotations

import argparse
import hashlib
import json
import random
from pathlib import Path

GENERATOR_VERSION = "netra-aug-1.1"
# 1.1 (2026-11-29): URGENT-UPI and REMINDER-UPI relabelled to supplier_bank_detail_change. They ask to pay an
# existing supplier through NEW payment details, and taxonomy v2 precedence (§A rule 1) puts a bank/UPI change
# above urgent payment and reminder. Found by error analysis of the unseen-family test.
SEED = 20261129
VENDORS = ["Nilachal Cables", "Arunodaya Castings", "Meghdoot Packaging", "Trikuta Steel Works", "Saptagiri Polymers",
           "Sonbhadra Agro Inputs", "Pushpak Logistics", "Vaitarna Paints", "Hemkund Textiles", "Ratnagiri Fasteners"]
PEOPLE = ["Rohit Sinha", "Kavya Menon", "Imran Qureshi", "Neha Batra", "Sandeep Gowda", "Pooja Rawat", "Arvind Iyer",
          "Farah Siddiqui", "Manoj Pillai", "Ritu Chauhan"]


def slug(v: str) -> str:
    return v.lower().split()[0]


# family id -> spec. `split` is fixed per family. Labels are text-only (taxonomy v2 A/B).
F = {}


def fam(fid, split, channel, intent, indicators, en, hil, hi):
    F[fid] = dict(split=split, channel=channel, intent=intent, indicators=sorted(indicators),
                  templates={"en": en, "hi-Latn": hil, "hi": hi})


# -- payment_approval_request
fam("APPROVAL-ROUTINE", "train", "email", "payment_approval_request", [],
    "Hi {p}, payment of {amt} to {v} against invoice {inv} is waiting for your approval in the ERP. PO and GRN are attached. Please approve when you review today's batch.",
    "Hi {p}, {v} ka invoice {inv} ({amt}) ERP mein aapke approval ke liye pending hai. PO aur GRN attached hain. Aaj ke batch ke saath approve kar dijiye.",
    "{p} जी, {v} के इनवॉइस {inv} ({amt}) का भुगतान ERP में आपकी मंज़ूरी के लिए लंबित है। PO और GRN संलग्न हैं। कृपया आज के बैच के साथ अनुमोदित करें।")
fam("APPROVAL-BYPASS", "train", "email", "payment_approval_request", ["secrecy_or_approval_bypass", "artificial_urgency"],
    "{p}, approve the {amt} payment to {v} right now. Skip the second approver this time, I will regularise it later. Do not mention it in the finance group.",
    "{p}, {v} ka {amt} wala payment abhi approve karo. Is baar second approver ko skip kar do, baad mein regularise kar denge. Finance group mein mat batana.",
    "{p}, {v} को {amt} का भुगतान अभी अनुमोदित करें। इस बार दूसरे अनुमोदक को छोड़ दें, बाद में नियमित कर देंगे। फाइनेंस ग्रुप में इसका ज़िक्र न करें।")
fam("APPROVAL-AUTHORITY", "validation", "email", "payment_approval_request", ["authority_pressure", "artificial_urgency"],
    "As instructed by the Managing Director, approve the release of {amt} to {v} before 4 pm. Audit has already cleared it; any delay will be reported to the board.",
    "MD sahab ke instruction par {v} ko {amt} release ko 4 baje se pehle approve kijiye. Audit clear kar chuka hai, delay hua to board ko report hoga.",
    "प्रबंध निदेशक के निर्देश पर {v} को {amt} जारी करने की मंज़ूरी शाम 4 बजे से पहले दें। ऑडिट मंज़ूरी दे चुका है; देरी की सूचना बोर्ड को दी जाएगी।")
fam("APPROVAL-PORTAL", "test", "chat_message", "payment_approval_request", [],
    "Sir, {v} payment {amt} raised in the vendor portal, ref {inv}. Need your approval in the portal, documents uploaded there.",
    "Sir, {v} ka payment {amt} vendor portal mein raise kiya hai, ref {inv}. Portal mein approval chahiye, documents wahin upload hain.",
    "सर, {v} का भुगतान {amt} वेंडर पोर्टल में डाला है, संदर्भ {inv}। पोर्टल में आपकी मंज़ूरी चाहिए, दस्तावेज़ वहीं अपलोड हैं।")
# -- urgent_payment_request
fam("URGENT-DISPATCH", "train", "email", "urgent_payment_request", ["artificial_urgency"],
    "Dear team, our truck with your order is ready but dispatch is on hold until we receive {amt} against {inv}. Please transfer today so the goods leave tonight.",
    "Dear team, aapka order truck mein ready hai par {inv} ka {amt} aaye bina dispatch hold par hai. Aaj hi transfer kar dijiye taaki maal aaj raat nikle.",
    "प्रिय टीम, आपका ऑर्डर ट्रक में तैयार है लेकिन {inv} के {amt} मिलने तक डिस्पैच रुका है। कृपया आज ही ट्रांसफर करें ताकि माल आज रात निकल सके।")
fam("URGENT-UPI", "train", "sms", "supplier_bank_detail_change", ["artificial_urgency", "unusual_payment_channel", "suspicious_payment_redirection"],
    "{v}: Bank server down. Pay {amt} for {inv} today via UPI {upi} only. Offer valid till 6 pm.",
    "{v}: Bank server down hai. {inv} ka {amt} aaj hi UPI {upi} par bhejiye. Sirf 6 baje tak.",
    "{v}: बैंक सर्वर बंद है। {inv} का {amt} आज ही UPI {upi} पर भेजें। केवल शाम 6 बजे तक।")
fam("URGENT-ADVANCE", "validation", "chat_message", "urgent_payment_request", ["artificial_urgency"],
    "Rates go up from tomorrow. If you send the {amt} advance in the next 2 hours we can lock the old price for your order.",
    "Kal se rate badh rahe hain. Agle 2 ghante mein {amt} advance bhej do to purana rate lock kar denge.",
    "कल से दाम बढ़ रहे हैं। अगले 2 घंटे में {amt} अग्रिम भेज दें तो आपके ऑर्डर के लिए पुराना दाम तय कर देंगे।")
fam("URGENT-PENALTY", "test", "email", "urgent_payment_request", ["artificial_urgency", "authority_pressure"],
    "FINAL NOTICE: {amt} against {inv} is overdue. Pay within 24 hours or the matter goes to our legal department and GST input credit will be blocked.",
    "FINAL NOTICE: {inv} ka {amt} overdue hai. 24 ghante mein payment nahi hua to case legal department ko jayega aur GST credit block hoga.",
    "अंतिम सूचना: {inv} के {amt} बकाया हैं। 24 घंटे में भुगतान न होने पर मामला हमारे विधि विभाग को जाएगा और GST क्रेडिट रोक दिया जाएगा।")
# -- link_attachment_interaction
fam("LINK-SHARED-FILE", "train", "email", "link_attachment_interaction", [],
    "Hi {p}, sharing the updated product catalogue and test certificates from {v}: {url} . Let me know if you need anything else.",
    "Hi {p}, {v} ka updated catalogue aur test certificates share kar raha hoon: {url} . Kuch aur chahiye to batana.",
    "नमस्ते {p}, {v} की अद्यतन सूची और परीक्षण प्रमाणपत्र साझा कर रहा हूँ: {url} । कुछ और चाहिए तो बताइए।")
fam("LINK-URGENT-REVIEW", "train", "email", "link_attachment_interaction", ["artificial_urgency"],
    "Important document shared with you by {v}. Review before end of day or access will expire: {url}",
    "{v} ne aapke saath important document share kiya hai. Aaj shaam tak dekh lijiye warna access expire ho jayega: {url}",
    "{v} ने आपके साथ एक महत्वपूर्ण दस्तावेज़ साझा किया है। आज शाम तक देख लें वरना पहुँच समाप्त हो जाएगी: {url}")
fam("LINK-VOICE-NOTE", "validation", "chat_message", "link_attachment_interaction", [],
    "Sent you the delivery photos and LR copy, please check the attachment and confirm the count.",
    "Delivery photos aur LR copy bhej di hai, attachment check karke count confirm kar do.",
    "डिलीवरी की फोटो और LR कॉपी भेज दी है, अटैचमेंट देखकर गिनती की पुष्टि कर दें।")
fam("LINK-QR-INVOICE", "test", "email", "link_attachment_interaction", ["artificial_urgency"],
    "Your invoice copy is ready. Scan the QR code in the attached PDF to view and download it within 48 hours.",
    "Aapki invoice copy ready hai. Attached PDF ka QR code scan karke 48 ghante ke andar download kar lijiye.",
    "आपकी इनवॉइस प्रति तैयार है। संलग्न PDF का QR कोड स्कैन करके 48 घंटे के भीतर डाउनलोड करें।")
# -- other_unknown + insufficient_evidence
fam("FRAG-CHAT", "train", "chat_message", "other_unknown", ["insufficient_evidence"],
    "ok send", "haan bhej do", "ठीक है भेजो")
fam("FRAG-SMS", "train", "sms", "other_unknown", ["insufficient_evidence"],
    "pls check and do needful", "check karke needful kar do", "देखकर ज़रूरी कर दें")
fam("FRAG-FORWARD", "validation", "email", "other_unknown", ["insufficient_evidence"],
    "Fwd: see below", "Fwd: niche dekho", "Fwd: नीचे देखें")
fam("FRAG-OCR", "test", "screenshot_ocr", "other_unknown", ["insufficient_evidence"],
    "...m r#ce1v d 0n 1 2/ ... pls c0nf", "...pay ment k1ya h a1 ... c0nf rm", "...भ ुगत ान ... प ुष्ट ि ...")
# -- invoice_submission + manipulated_invoice_details
fam("INVOICE-BANKBLOCK", "train", "email", "invoice_submission", ["manipulated_invoice_details", "suspicious_payment_redirection"],
    "Please find revised invoice {inv} for {amt}. Kindly ignore the bank details on the earlier copy; the correct account is A/c {acct}, IFSC {ifsc}.",
    "Revised invoice {inv} ({amt}) bhej rahe hain. Pichhli copy ke bank details ignore kijiye, sahi account A/c {acct}, IFSC {ifsc} hai.",
    "संशोधित इनवॉइस {inv} ({amt}) संलग्न है। पिछली प्रति के बैंक विवरण को अनदेखा करें; सही खाता A/c {acct}, IFSC {ifsc} है।")
fam("INVOICE-AMOUNT", "train", "email", "invoice_submission", ["manipulated_invoice_details"],
    "Attached is the corrected invoice {inv}. The amount is now {amt} instead of the earlier figure; please process the new copy only and discard the old one.",
    "Corrected invoice {inv} attached hai. Amount ab {amt} hai, pehle wala nahi; sirf nayi copy process kijiye, purani discard kar dijiye.",
    "सुधारा हुआ इनवॉइस {inv} संलग्न है। राशि अब {amt} है, पहले वाली नहीं; केवल नई प्रति पर कार्रवाई करें और पुरानी हटा दें।")
fam("INVOICE-DUEDATE", "validation", "email", "invoice_submission", ["manipulated_invoice_details", "artificial_urgency"],
    "Re-issued invoice {inv} for {amt}: the due date has been changed to today and the payee name updated. Please pay the re-issued copy.",
    "Invoice {inv} ({amt}) dobara issue kiya hai: due date aaj ki kar di hai aur payee name update kiya hai. Nayi copy ka payment kijiye.",
    "इनवॉइस {inv} ({amt}) दोबारा जारी किया गया है: देय तिथि आज कर दी गई है और प्राप्तकर्ता का नाम बदला गया है। कृपया नई प्रति का भुगतान करें।")
fam("INVOICE-GSTIN-OCR", "test", "invoice_ocr", "invoice_submission", ["manipulated_invoice_details"],
    "TAX INVOICE {v} Inv No {inv} GSTIN (corrected) 27AAAAA0000A1Z5 Amount {amt} Bank details overleaf replaced",
    "TAX INVOICE {v} Inv No {inv} GSTIN (sudhara gaya) 27AAAAA0000A1Z5 Rashi {amt} bank vivaran badla gaya",
    "कर बीजक {v} बीजक सं {inv} GSTIN (संशोधित) 27AAAAA0000A1Z5 राशि {amt} बैंक विवरण बदला गया")
# -- payment_reminder
fam("REMINDER-SMS", "train", "sms", "payment_reminder", [],
    "{v}: Reminder - {amt} for {inv} is due on 30th. Please ignore if already paid.",
    "{v}: Yaad dilana tha - {inv} ka {amt} 30 tareekh ko due hai. Pay ho gaya ho to ignore karein.",
    "{v}: अनुस्मारक - {inv} के {amt} की देय तिथि 30 तारीख है। भुगतान हो चुका हो तो अनदेखा करें।")
fam("REMINDER-UPI", "test", "chat_message", "supplier_bank_detail_change", ["unusual_payment_channel", "suspicious_payment_redirection"],
    "Bhai the {amt} for last month is still pending. Account has an issue, just send it to my personal UPI {upi}.",
    "Bhai pichhle mahine ka {amt} abhi tak pending hai. Account mein dikkat hai, mere personal UPI {upi} par bhej do.",
    "भाई पिछले महीने के {amt} अभी तक बकाया हैं। खाते में दिक्कत है, मेरी निजी UPI {upi} पर भेज दो।")
# -- credential_request
fam("CRED-SMS-OTP", "train", "sms", "credential_request", ["credential_harvesting", "artificial_urgency"],
    "Your business account will be blocked today. Share the OTP sent to your phone to keep it active.",
    "Aapka business account aaj block ho jayega. Active rakhne ke liye phone par aaya OTP share kijiye.",
    "आपका बिज़नेस खाता आज ब्लॉक हो जाएगा। चालू रखने के लिए फ़ोन पर आया OTP साझा करें।")
fam("CRED-ERP", "test", "email", "credential_request", ["credential_harvesting", "authority_pressure"],
    "IT Compliance: as per the new audit policy all finance users must re-validate their ERP login at {url} with username and password.",
    "IT Compliance: naye audit policy ke hisaab se sabhi finance users ko {url} par apna ERP username aur password dobara validate karna hai.",
    "आईटी अनुपालन: नई ऑडिट नीति के अनुसार सभी वित्त उपयोगकर्ताओं को {url} पर अपना ERP उपयोगकर्ता नाम और पासवर्ड पुनः सत्यापित करना होगा।")
# -- new_supplier_registration
fam("ONBOARD-NEW", "train", "email", "new_supplier_registration", [],
    "Dear Sir, we are {v}, recommended by your procurement team. Attached are our GST certificate, PAN and cancelled cheque for vendor registration.",
    "Dear Sir, hum {v} hain, aapki procurement team ne refer kiya hai. Vendor registration ke liye GST certificate, PAN aur cancelled cheque attached hai.",
    "महोदय, हम {v} हैं, आपकी खरीद टीम ने हमें सुझाया है। विक्रेता पंजीकरण के लिए GST प्रमाणपत्र, PAN और रद्द चेक संलग्न हैं।")
fam("ONBOARD-RUSH", "train", "chat_message", "new_supplier_registration", ["artificial_urgency", "unusual_payment_channel"],
    "New supplier here, {v}. Please add us today, first order advance can come on UPI {upi}, documents we will send later.",
    "Naya supplier hoon, {v}. Aaj hi add kar dijiye, pehla advance UPI {upi} par bhej dena, documents baad mein bhejenge.",
    "नया आपूर्तिकर्ता हूँ, {v}। आज ही जोड़ दीजिए, पहला अग्रिम UPI {upi} पर भेज दें, दस्तावेज़ बाद में भेजेंगे।")
# -- executive_payment_instruction
fam("EXEC-WHATSAPP", "train", "chat_message", "executive_payment_instruction", ["executive_impersonation", "secrecy_or_approval_bypass", "artificial_urgency"],
    "Hi, this is your MD on my new number. I'm in a meeting, can't talk. Transfer {amt} to {v} now and keep this between us.",
    "Hi, MD bol raha hoon naye number se. Meeting mein hoon, baat nahi kar sakta. {v} ko abhi {amt} transfer karo aur kisi ko mat batana.",
    "नमस्ते, मैं MD बोल रहा हूँ नए नंबर से। मीटिंग में हूँ, बात नहीं कर सकता। {v} को अभी {amt} ट्रांसफर करो और किसी को मत बताना।")
fam("EXEC-GIFTCARD", "test", "email", "executive_payment_instruction", ["executive_impersonation", "secrecy_or_approval_bypass", "artificial_urgency", "unusual_payment_channel"],
    "I need you to buy gift cards worth {amt} for a client today. I am travelling and using my personal mail. Send me the codes, and keep it confidential.",
    "Mujhe aaj ek client ke liye {amt} ke gift cards chahiye. Travel kar raha hoon, personal mail se likh raha hoon. Codes mujhe bhejo aur confidential rakhna.",
    "मुझे आज एक क्लाइंट के लिए {amt} के गिफ्ट कार्ड चाहिए। यात्रा में हूँ, निजी मेल से लिख रहा हूँ। कोड मुझे भेजो और इसे गोपनीय रखना।")


def fill(t: str, rng: random.Random, v: str) -> str:
    amt = f"Rs. {rng.randint(12, 950) * 1000:,}"
    return t.format(v=v, p=rng.choice(PEOPLE).split()[0], amt=amt, inv=f"{slug(v)[:3].upper()}/26-27/{rng.randint(100, 9999)}",
                    acct=str(rng.randint(10 ** 11, 10 ** 12 - 1)), ifsc=f"TEST0{rng.randint(100000, 999999)}",
                    upi=f"{slug(v)}{rng.randint(10, 99)}@upi.example", url=f"https://docs.{slug(v)}-share.example/{rng.randint(1000, 9999)}")


def generate(fills: int = 3) -> list[dict]:
    out = []
    for fid, spec in F.items():
        for lang, t in spec["templates"].items():
            for k in range(fills):
                rng = random.Random(f"{SEED}:{fid}:{lang}:{k}")
                v = rng.choice(VENDORS)
                person = rng.choice(PEOPLE)
                body = fill(t, rng, v)
                ch = spec["channel"]
                msg = {"from_name": v if ch in ("email", "sms") else person, "subject": None, "body": body,
                       "from_address": f"accounts@{slug(v)}.example" if ch == "email" else None, "reply_to": None}
                rid = "aug-" + hashlib.sha1(f"{fid}:{lang}:{k}".encode()).hexdigest()[:10]
                out.append({"id": rid, "family": fid, "split": spec["split"], "language": lang, "channel": ch, "message": msg,
                            "intent": spec["intent"], "indicators": spec["indicators"],
                            "origin": {"kind": "synthetic_template", "generator": GENERATOR_VERSION, "seed": SEED,
                                       "template": f"{fid}:{lang}", "fill": k, "label_source": "generator_spec",
                                       "author": "Claude (template text)", "human_reviewed": False, "authentic": False}})
    return out


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", type=Path, required=True)
    a = ap.parse_args()
    rows = generate()
    a.out.parent.mkdir(parents=True, exist_ok=True)
    a.out.write_text("".join(json.dumps(r, ensure_ascii=False) + "\n" for r in rows), encoding="utf-8")
    print(json.dumps({"records": len(rows), "families": len(F)}))


if __name__ == "__main__":
    main()
