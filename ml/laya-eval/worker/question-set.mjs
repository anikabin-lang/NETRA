// Server-side, versioned question set for the NETRA shadow worker. Clients cannot
// supply questions: they send evidence only, so outputs stay comparable over time.
// Labels mirror ml/netra_gold/labels.py (intent + indicators); change => bump the id.
export const QUESTION_SET = {
  id: "netra-shadow-v1",
  questions: {
    intent: {
      type: "choice",
      instructions: "What does this business message ask the recipient to do?",
      criteria: {
        invoice_submission: "send, re-send or revise an invoice, or pay a specific invoice",
        payment_reminder: "chase an existing due payment",
        payment_detail_change: "use new or different bank or UPI details",
        contact_detail_change: "use a new email, phone or contact person",
        vendor_onboarding: "register a new supplier",
        credential_request: "log in, share a password or OTP",
        urgent_payment_instruction: "make an immediate payment outside the normal invoice flow",
        general_business: "none of these; ordinary correspondence",
      },
    },
    suspiciousness: {
      type: "score",
      instructions: "How suspicious is this message as a possible financial scam?",
      criteria: ["routine", "minor irregularity", "suspicious, should be checked", "highly suspicious"],
    },
    needs_verification: {
      type: "noul",
      instructions: "Should the business verify this with the sender through a known contact before acting?",
    },
    urgency: { type: "noul", instructions: "Does the message pressure the reader to act immediately?" },
    authority_impersonation: { type: "noul", instructions: "Does the sender claim executive or official authority to compel action?" },
    secrecy: { type: "noul", instructions: "Does the message ask for secrecy or not to contact others?" },
    credential_collection: { type: "noul", instructions: "Does the message ask for passwords, OTPs or a login?" },
    suspicious_payment_instruction: { type: "noul", instructions: "Does the message ask to pay to different details, split payments or buy gift cards?" },
    impersonation_language: { type: "noul", instructions: "Does the message explain away anomalies, such as a new number, server down or blocked account?" },
    process_bypass: { type: "noul", instructions: "Does the message ask to skip approvals, checks or normal channels?" },
  },
};
