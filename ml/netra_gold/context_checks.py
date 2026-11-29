"""Reference deterministic business-context checks (taxonomy v2, part C).

Context anomalies are decided from business records, never from text by a model.
This Python reference produces PROPOSED values for annotation and documents the
rules the Rust risk engine must implement. It only uses fields that actually exist
in a record's `context`; anything it cannot decide is `not_assessable` (never guessed).
"""

from __future__ import annotations


def _domain(addr: str | None) -> str | None:
    return addr.rsplit("@", 1)[1].lower() if addr and "@" in addr else None


def _same_beneficiary(a: dict, b: dict) -> bool:
    return (a.get("account_last4"), a.get("ifsc"), a.get("upi_id")) == (b.get("account_last4"), b.get("ifsc"), b.get("upi_id"))


def check(message: dict, ctx: dict) -> dict[str, str]:
    vendor = ctx.get("vendor") or {}
    domains = [d.lower() for d in vendor.get("verified_domains", [])]
    sender = _domain(message.get("from_address"))
    rec = ctx.get("beneficiary_on_record")
    prop = ctx.get("proposed_beneficiary")
    verified = (ctx.get("verification") or {}).get("callback_done") is True
    inv = ctx.get("invoice")
    out: dict[str, str] = {}

    out["unusual_sender_domain"] = ("not_assessable" if not domains or not sender
                                    else "absent" if sender in domains else "present")
    if prop:
        new = rec is None or not _same_beneficiary(rec, prop)
        out["unknown_beneficiary"] = "present" if new else "absent"
        out["unverified_payment_method_change"] = "present" if new and not verified else "absent"
    else:
        out["unknown_beneficiary"] = "absent" if rec else "not_assessable"
        out["unverified_payment_method_change"] = "absent" if rec else "not_assessable"
    contact = vendor.get("known_contact")
    name = (message.get("from_name") or "").strip().lower()
    out["vendor_record_mismatch"] = ("not_assessable" if not contact or not name
                                     else "absent" if contact.lower().startswith(name) else "present")
    if inv:
        out["duplicate_invoice"] = "present" if inv.get("paid") is True else "absent"
        rec_amt = inv.get("recorded_amount_minor")
        if rec_amt is not None:
            out["unusual_invoice_or_amount"] = "present" if rec_amt != inv.get("amount_minor") else "absent"
        else:
            out["unusual_invoice_or_amount"] = "absent" if inv.get("on_record") else "not_assessable"
    else:
        out["duplicate_invoice"] = out["unusual_invoice_or_amount"] = "not_assessable"
    # No record in any current dataset carries payment history: never guessed.
    out["payment_behaviour_deviation"] = "not_assessable" if not ctx.get("payment_history") else "not_assessable"
    return out
