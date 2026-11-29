"""NFMD Gold v1 label vocabulary (see ml/gold/ANNOTATION_GUIDELINES.md).

The task is split into separate questions so that a text-only model is never
asked to decide something only business context can decide:

  intent             what the message asks for (text-only; single label)
  indicators         manipulation cues present in the text (text-only; multi-label)
  case_assessment    legitimate / fraudulent / needs verification / insufficient
                     context, decided by HUMANS with business context. Used to
                     evaluate NETRA end-to-end (rules + signals), never as a
                     text-classifier training target
  scenario_category  the six legacy NETRA-BEC classes (+ insufficient_context),
                     kept only to evaluate older models on the gold data
"""

INTENTS: tuple[str, ...] = (
    "invoice_submission",          # sends, re-sends or revises an invoice / asks to pay a specific invoice
    "payment_reminder",            # chases an existing due payment, no new instructions
    "payment_detail_change",       # announces new/different bank or UPI details for payment
    "contact_detail_change",       # announces a new email address, phone or contact person
    "vendor_onboarding",           # a new supplier sharing registration / KYC / first bank details
    "credential_request",          # asks to log in, share a password/OTP, or "verify" an account
    "urgent_payment_instruction",  # instructs an immediate payment outside a normal invoice flow
    "general_business",            # anything else: dispatch, quality, meetings, confirmations, notices
)

INDICATORS: tuple[str, ...] = (
    "urgency",                         # time pressure: today, within hours, final notice
    "authority_impersonation",         # claims to be an executive, official or authority to compel action
    "secrecy",                         # asks not to tell others, not to call, keep confidential
    "credential_collection",           # asks for passwords, OTPs, logins, or links to a login page
    "suspicious_payment_instruction",  # pay to different details, split payments, gift cards, advance "today only"
    "impersonation_language",          # explains away anomalies: "new number", "server down", "old account blocked"
    "process_bypass",                  # asks to skip approvals, checks or normal channels
)

CASE_ASSESSMENTS: tuple[str, ...] = (
    "legitimate",                      # context shows the request is genuine (e.g. verified domain + callback done)
    "fraudulent",                      # context shows it is not genuine (e.g. look-alike domain + unknown beneficiary)
    "suspicious_needs_verification",   # plausible but unverified: NOT automatically fraud
    "insufficient_context",            # cannot be judged with the information given
)

SCENARIO_CATEGORIES: tuple[str, ...] = (
    "legitimate_business", "supplier_impersonation", "payment_redirection", "invoice_fraud",
    "executive_impersonation", "credential_phishing", "insufficient_context",
)

LANGUAGES = ("en", "hi", "hi-Latn")
CHANNELS = ("email", "chat_message", "sms", "invoice_ocr", "screenshot_ocr")
SPLITS = ("unassigned", "train", "validation", "blind_test")
AUTHOR_TYPES = ("human", "claude_draft", "synthetic_generator")
REVIEW_STATUSES = ("draft", "in_annotation", "single_reviewed", "double_reviewed", "adjudicated", "rejected")
DECIDED_BY = ("single", "agreement", "adjudication")
