# Annotator instructions (taxonomy v2, calibration round)

For reviewers. Read fully before the first record. Definitions, examples and edge cases are in `NETRA_ML_TAXONOMY.md`
(a copy is in your packet); keep it open while you work.

## Ground rules

1. **Work alone.** Do not discuss any record, label or impression with the other reviewer, the adjudicator or anyone
   else until both reviews are submitted. Don't share screens or files.
2. **Use only your packet.** You receive `packets/<YOUR_ID>/`. Do not open the NETRA repository, other packets,
   draft files or reports. They contain machine-proposed labels you must not see.
3. **Fictional data only.** Every company, person, account and domain is invented. Never type real names, real bank
   details, passwords, OTPs or phone numbers into notes.
4. **No machine help.** Do not paste records into chatbots or translators. If you cannot read a language, flag the
   record as unclear rather than guessing.
5. Your ID is pseudonymous (e.g. `REVIEWER_01`). Don't add your real name anywhere.

## For each record

| Step | Answer | Look at |
|---|---|---|
| 1 | **Intent**: exactly one. If two apply, choose the one that moves money or credentials (precedence in taxonomy §A) | Message only |
| 2 | **Indicators**: tick every cue visible in the message. None is a valid answer. `insufficient_evidence` only alone | Message only |
| 3 | **Context anomalies**: one value for each of the 7. `present` = the records show the problem; `absent` = records checked and fine; `not_assessable` = the needed record is not shown. *Provisional (pending owner decision T1):* if the message makes no request the anomaly concerns, mark `absent` **and tick Unclear** the first time you apply this | Business context |
| 4 | **Case assessment**: an unverified change of payment details is `suspicious_needs_verification`, **not** fraud. Use `fraudulent` only for a hard contradiction in the records. `insufficient_context` when you cannot judge | Message + context |
| 5 | **Scenario**: the best-fitting pattern (legitimate traffic is `legitimate_business`) | Message + context |
| 6 | **Context sufficient?** yes/no | — |
| 7 | **Rationale**: one short sentence (why this case assessment) | — |
| 8 | **Unclear?** Tick it whenever the instructions did not let you decide, and write what was unclear. This is the main purpose of calibration; flags are welcome | — |

The same message text can appear under different business contexts. Label indicators from the text (they should be
the same), and the anomalies and case from the context (they may differ).

## Submitting

- **HTML:** open `annotate.html` (offline; progress is saved in your browser). The record numbers turn green when
  complete. "Download submission" only works when all records are complete. Send `submission-<YOUR_ID>.jsonl` to the
  coordinator.
- **CSV alternative:** fill `tasks.csv`.
  - `indicators`: separate with `;`.
  - Every `ctx:` column: `present` / `absent` / `not_assessable`.
  - `context_sufficient` and `unclear_flag`: `yes` / `no`.
- You submit **once**. Resubmissions are refused. If you made a mistake, tell the coordinator.

## Adjudicator

The adjudicator works only after both reviews are in. They see only the records where the reviewers disagreed, with
the two reviews shown anonymously as Review A and Review B, and give a final decision with a rationale. Original
reviews are never changed.
