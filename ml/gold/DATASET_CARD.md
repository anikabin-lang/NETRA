# NFMD Gold v1: dataset card

| Field | Value |
|---|---|
| Name | NFMD Gold v1 (NETRA Financial Message Dataset, gold) |
| Purpose | Human-reviewed evaluation (and later training) data for intent, manipulation indicators and context-dependent case assessment |
| Status | **No gold labels yet.** 318 Claude-generated drafts awaiting human review; blind test not yet written |
| Contents | Fictional messages (email, chat), each with business context: trusted vendor domains, beneficiary on record (last 4 digits only), proposed beneficiary, invoice record, verification notes |
| Languages | en, hi-Latn (Hinglish), hi (Devanagari). Draft pool: 125 / 122 / 71. Suggested case mix: 134 legitimate / 110 fraudulent / 56 suspicious / 18 insufficient context |
| Data protection | `synthetic_only: true` is required on every record (schema-enforced). `.example` domains, `TEST` IFSC prefix, fictional people and companies. No real customer data may ever be added |
| Schema | `netra_gold/schema.py` (validator) and `netra_gold/labels.py` (vocabulary) |
| Licence | Created for NETRA; licence for publication TBD with the project licence (OD-12) |

**v2 copy (2026-11-29):** `drafts/nfmd-v2-drafts.jsonl` holds the same 318 texts converted to taxonomy v2 by
`netra_gold.migrate_v2`. It adds `origin`, `groups` (for leakage-free splits) and `proposed_labels`
(`verified: false`; context anomalies from `context_checks.py`). The v1 file is unchanged. Gaps and targets:
[../GOLD_DATASET_PLAN.md](../GOLD_DATASET_PLAN.md).

## Provenance and review vocabulary

| Term | Meaning in this dataset |
|---|---|
| `author.type = claude_draft` | Text written by Claude's draft generator. **Never human-written**, even after human edits |
| `author.type = human` | Written by a person (required for the blind test) |
| `author.type = synthetic_generator` | Template generator output (e.g. legacy `netra_bec.synth`) |
| `review_status = draft` | No human has labelled it |
| `single_reviewed` | One human annotation; gold `decided_by = single` |
| `double_reviewed` | Two independent annotators agreed on every head (`decided_by = agreement`) |
| `adjudicated` | Two annotators disagreed; a third person decided (`decided_by = adjudication`) |
| `suggested_labels` | Machine pre-annotation by the draft generator; hidden from annotators by default; **never gold** |

## Draft worklist design

16 scenario families (318 drafts) covering legitimate invoices, reminders, legitimate bank and contact changes,
vendor onboarding, legitimate urgent CFO requests, benign IT notices, supplier impersonation, payment redirection,
duplicate and revised invoices, executive impersonation and credential phishing. The four `BANKCHG-*` families
reuse **identical wording** with different contexts (verified + call-back / verified without call-back / look-alike
domain / unknown vendor), so the case label depends on context, not text.

## Known limitations

- Drafts come from one author (Claude) and share style. The blind test must come from different (human) authors.
- Drafts have no OCR noise and only email and chat channels. Invoice OCR and screenshot items should be added by
  human authors, using NETRA-Vision or OCR output where relevant.
- Machine-suggested labels may be wrong; measuring how often humans change them is itself useful.
