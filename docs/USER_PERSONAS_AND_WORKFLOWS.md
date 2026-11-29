# User Personas and Workflows

All personas and businesses below are **fictional**. They map to the roles in
[PRODUCT_REQUIREMENTS.md §8](PRODUCT_REQUIREMENTS.md#8-role-permission-matrix-initial).

## 1. Personas

### Priya — Accounts-Payable Executive (`finance_operator`)
- **Responsibilities:** processes supplier invoices, prepares payments, corresponds with suppliers by email and messaging.
- **Pain points:** high volume, pressure to pay on time, convincing look-alike emails, no quick way to confirm a "new bank account" notice.
- **Needs from NETRA:** a fast "is this safe?" check that explains *why* in plain language and tells her exactly what to do next.

### Rakesh — Finance Manager (`approver_auditor` or `admin`)
- **Responsibilities:** approves payments and vendor changes, owns financial controls.
- **Pain points:** approvals happen over chat without records; can't see what evidence a request was based on.
- **Needs:** a review queue with risk explanation, evidence, vendor history, and a recorded decision.

### Neha — Procurement Employee (`finance_operator`)
- **Responsibilities:** onboards suppliers, maintains supplier contact data.
- **Pain points:** supplier data scattered across spreadsheets; no history of changes.
- **Needs:** a single trusted vendor record with verification status and history.

### Arjun — Business Owner (`owner`)
- **Responsibilities:** overall business; final say on large payments.
- **Pain points:** fears a single diverted payment could seriously harm cash flow; limited security expertise.
- **Needs:** dashboard of risks and incidents; confidence that changes require verification.

### Farhan — IT / Security Administrator (`admin`)
- **Responsibilities:** user access, MFA, security settings, investigating incidents.
- **Needs:** user and role management, MFA enforcement, audit logs, incident timelines and exports.

## 2. End-to-end workflows

### W1 — Onboard a workspace (P0)
1. Arjun registers, verifies email, enables MFA, creates business workspace.
2. Arjun invites Priya (`finance_operator`), Rakesh (`approver_auditor`), Farhan (`admin`).
3. Neha/Priya add vendors with verified domains and payment details; initial payment details are recorded as `pending_verification` and are verified by Rakesh after a call-back to a known phone number.

### W2 — Check a suspicious "bank details changed" email (P0 — core demo)

```mermaid
sequenceDiagram
    actor Priya as Priya (finance_operator)
    participant Web as NETRA Web
    participant API as NETRA API
    participant Worker as Evidence Worker
    actor Rakesh as Rakesh (approver_auditor)

    Priya->>Web: Upload .eml + attached PDF invoice
    Web->>API: POST evidence (multipart)
    API-->>Web: 202 Accepted (status: scanning)
    API->>Worker: enqueue processing job
    Worker->>Worker: malware scan, parse EML/PDF, OCR/LLM extraction, schema validation
    Worker->>Worker: rule engine + AI signals → risk assessment
    Web->>API: poll / fetch assessment
    API-->>Web: CRITICAL risk - look-alike sender domain, unverified beneficiary, urgency language
    Priya->>Web: "Request vendor change review" (optional) or "Create incident"
    Web->>API: create change request (status pending)
    API-->>Rakesh: notification: review required
    Rakesh->>Web: review evidence + vendor history, call supplier on verified number
    Rakesh->>API: reject change request (reason recorded)
```

Outcome: verified payment details unchanged; decision and evidence recorded; audit log entries created.

### W3 — Legitimate payment-detail change (P0)
> **Implemented Day 3** with three distinct people (D-046). Neha (`finance_operator`) requests the change. Rakesh records verification
> through a contact verified *before* the request, after the vendor reads back the full number. A third authorised person (Arjun or an
> admin) approves. The UI hides the actions the server would refuse ("You requested this change…"). The steps below describe the
> original two-person design; step 4 is now always required.
1. Supplier genuinely changes banks; Neha records the new details manually or from evidence.
2. NETRA creates version *n+1* (`pending_verification`) and a change request; current verified version remains active.
3. Rakesh verifies via call-back to the previously known phone number and approves (records method + notes).
4. If two-person approval is configured (P1), Arjun must also approve.
5. New version becomes `verified`; previous version becomes `superseded`. Full history retained.

### W4 — Payment review before release (P0)
1. Priya records a payment instruction (vendor, invoice, amount, beneficiary).
2. NETRA runs a payment risk check against verified methods, invoice history and pending changes.
3. Rakesh approves or rejects with a reason. Priya executes the payment **outside NETRA** in their bank and may record the external reference.

### W5 — Incident response after a suspected fraud (P0)
1. Farhan creates an incident from a high-risk assessment (or manually).
2. Links evidence, entities, the transaction and financial impact.
3. Follows the response checklist (contact bank immediately, report through the appropriate national cybercrime channels, preserve evidence) and logs each action to the timeline.
4. Exports evidence bundle / report (P1) for the bank or authorities.

NETRA does not reverse payments or guarantee recovery; it organises information and actions.

### W6 — Browser extension quick check (P1)
1. Priya selects suspicious text in a webmail page → context menu "Check with NETRA".
2. Extension submits the selected text (only the selection, on explicit user action) to the API with a scoped token.
3. Extension shows the risk summary and a link to the full investigation in the web app.

### W7 — CLI batch scan (P2)
Farhan runs the CLI against a folder of saved `.eml`/PDF files or a list of URLs and receives a JSON report.
