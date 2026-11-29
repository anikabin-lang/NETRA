# Human-authoring worklist (taxonomy v2)

**Status: Proposed. Nothing on this list has been written yet.** Source of the gaps:
`reports/audit/coverage-gaps-v2.json` (`python -m netra_gold.gaps`). Counts for the 318 drafts are
**Claude-proposed**, so humans will change some of them. Minimums are planning heuristics for a first train +
validation pool; the locked test is extra.

## Rules for every authored record

- **Human-authored synthetic, never real.**
  - Set `origin.kind = human_written` and `author.type = human`, with a pseudonymous author ID.
  - Authentic real-world records are **not allowed** until the owner decides OD-24. If allowed later, they get
    `origin.kind = real_redacted` with a documented redaction and licence. Never mix the two without that field.
- **Never use real details:**
  - no real company or person names, phone numbers, bank accounts, IFSC codes, UPI IDs, GSTINs, passwords, OTPs or URLs;
  - use `.example` domains, `TEST` IFSC prefixes, `+91-00000-xxxxx` numbers and obviously fake OTPs (`000000`);
  - in context, give only the last 4 digits of accounts.
- **Context is part of the record.** Every message needs the business context that decides its anomalies (vendor
  master, verified domains, beneficiary on record, invoice record, verification log, payment history). Write
  "not on record" explicitly when something is missing.
- Each scenario needs **≥ 4 different authors or templates**. Do not copy wording between records; vary greetings,
  length, typos and code-mixing.
- **New vendor pools:**
  - ≥ 30 new fictional vendors (sectors, states, sizes);
  - pools are disjoint between `human_train`, `validation` and `locked_test`;
  - no vendor holds more than 5% of a tier. Today: 8 vendors, the largest holding 11% of the drafts (35/318).
- **Language mix** for new items: about 40% English, 35% Hinglish (Latin script), 25% Hindi (Devanagari). Hindi
  items need a native-speaker author.

## Worklist

| # | What to write | Records | Composition | Why (gap) |
|---|---|---|---|---|
| W1 | `payment_approval_request` | 40 | 20 genuine approval requests in the normal flow; 10 spoofed internal approvals; 10 with approver context missing | Intent missing (0) |
| W2 | `urgent_payment_request` (not executive) | 40 | 15 genuinely urgent with a reason; 15 manipulative pressure; 10 unverifiable | Intent missing (0); hard negatives for `artificial_urgency` |
| W3 | `link_attachment_interaction` | 40 | 20 benign (shared LR copy, PO PDF, delivery photo); 20 malicious (fake document portal, QR to a login page). `.example` URLs only | Intent missing (0) |
| W4 | `other_unknown` + `insufficient_evidence` | 40 | Fragments ("ok send", "pls check"), forwarded scraps, unreadable OCR, voice-note transcripts. All channels | Intent and indicator missing (0) |
| W5 | `unusual_payment_channel` / scenario `unusual_channel_payment` | 30 | UPI collect requests, QR from strangers, gift cards, cash deposits; **plus 10 hard negatives**: vendors whose usual channel is UPI (needs payment history, W9) | Indicator and scenario missing (0) |
| W6 | `manipulated_invoice_details` | 45 | 30 invoices with altered bank blocks, amounts, numbers or GSTIN; 15 legitimate revisions with stated reasons. Mostly `invoice_ocr` | Indicator missing (0) |
| W7 | `fake_vendor_onboarding` + more `new_supplier_registration` | 40 | 25 fictitious suppliers (thin KYC, mismatched GST, urgency to add bank details); 15 genuine onboardings through procurement | Scenario missing (0); intent at 16/40 |
| W8 | Channels: `sms` 40 · `invoice_ocr` 40 · `screenshot_ocr` 40 · more `chat_message` 20 | 140 (overlaps W1–W7) | OCR text from **rendered and photographed fictional** invoices and chat screenshots. Keep the raw OCR output and errors; record the OCR engine and version in `origin.source` | sms/OCR/screenshot missing (0); chat 20/40 |
| W9 | Payment history in context | 40 | ≥ 6 past payments per vendor (amounts, dates, channel); half of the new requests deviate | `payment_behaviour_deviation` is not_assessable on all 318 |
| W10 | More `credential_request`, `payment_reminder`, executive hard negatives | 22 + 22 + 10 | Reminders in Hinglish/Hindi; credential requests posing as GST, bank or ERP portals; legitimate executive instructions | Intents at 22/40 and 18/40; executive-impersonation cue at 22/30 |
| W11 | Contact-detail changes | 30 | Depends on decision T6 (new intent or not). Include genuine and fraudulent | Key BEC precursor; currently folded into general |
| W12 | Structured verification log | all bank-change records | `verification.callback_number_source` = on_file / from_message / unknown (T9) | 16 drafts have a bank change but no verification log |

Total new material: about 400–450 records, plus about 180 locked-test records written separately (below).

## Locked blind test (separate authors)

- About 180 records, ≥ 12 per scenario, with every channel and language.
- Written from **scenario briefs only**, by people who have not seen the drafts or the calibration batch.
- Double-reviewed and sealed (`gold/blind/README.md`).
- Leakage-audited against the pool by the custodian (`netra_gold.split audit`).

## Records in the existing 318 that need more context before annotation

| Issue | Records | Action |
|---|---|---|
| No vendor record (vendor unknown) | 94 | Intended for insufficient-context cases; keep about 20, add vendor records to the rest only if their scenario needs one |
| No invoice record | 240 | Fine for non-invoice intents. Invoice-related drafts already have one |
| No payment history | 318 | W9 |
| Bank change without a verification log | 16 | Add a structured log (W12) |
