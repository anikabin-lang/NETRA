"""NETRA-BEC label set (single-label, multiclass; see ml/DATASET_CARD.md for the labelling guide)."""

LABELS: tuple[str, ...] = (
    "legitimate_business",
    "supplier_impersonation",
    "payment_redirection",
    "invoice_fraud",
    "executive_impersonation",
    "credential_phishing",
)
LABEL2ID = {label: i for i, label in enumerate(LABELS)}
ID2LABEL = dict(enumerate(LABELS))

# When a message fits several classes, the first matching label in this order wins.
# Payment redirection is the costliest outcome for an MSME, so it takes precedence.
PRECEDENCE: tuple[str, ...] = (
    "payment_redirection",
    "executive_impersonation",
    "invoice_fraud",
    "credential_phishing",
    "supplier_impersonation",
    "legitimate_business",
)

LANGUAGES = ("en", "hi", "hi-Latn")  # English, Hindi (Devanagari), Hinglish (romanised Hindi-English)
CHANNELS = ("email", "chat_message", "sms", "invoice_ocr", "screenshot_ocr")
SPLITS = ("train", "validation", "test")
REVIEW_STATUSES = ("unreviewed", "reviewed", "rejected")
