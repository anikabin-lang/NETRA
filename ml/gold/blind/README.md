# NFMD Gold v1: blind test (human-authored)

**Coding agents (including Claude Code) must not open, summarise or sample data files in this folder.** Only this
README, `AUTHORING_TEMPLATE.json`, `MANIFEST.json` and `ACCESS_LOG.jsonl` are committed; data files are git-ignored.

## How to build it

1. **Authors** (humans who have not seen the draft generator's output in detail) write 120–180 records in
   `nfmd-gold-v1-blind.jsonl`, one JSON object per line, following `AUTHORING_TEMPLATE.json`. Set
   `split = "blind_test"`, `author.type = "human"`, `author.id` = a pseudonymous ID, and `synthetic_only = true`.
   Use only fictional entities (`.example` domains, `TEST` IFSC).
2. Mix and languages: see `../EVALUATION_PROTOCOL.md` §2 (legitimate-heavy; ≥30% Hinglish, ≥20% Devanagari Hindi).
   Include legitimate vendor bank changes, and messages whose wording matches a fraud pattern while the context
   shows they are genuine.
3. **Two annotators** who are **not** the author label every record with `netra_gold.annotate`. Agreement and
   adjudication follow `../ANNOTATION_GUIDELINES.md` §6. If only one reviewer is available, set
   `single_reviewer_limitation: true` on each record. Such a blind test is reported as single-reviewed.
4. Validate (`python -m netra_gold.schema …`) and then **seal once**: `python -m netra_gold.blind seal --file …`.
5. Do not edit after sealing. Use only via the final evaluation command in `../EVALUATION_PROTOCOL.md`.
