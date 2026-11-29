# CLAUDE.md — NETRA

Claude Code project instructions. The shared agent rules live in `AGENTS.md` and are imported below —
they are binding. This file adds only Claude Code–specific workflow. Do not duplicate rules here; edit
`AGENTS.md` instead.

@AGENTS.md

## Session start (every session)

1. Read `CONTEXT.md` — it is the authoritative snapshot of project state and the **exact next task**.
2. Run `git status` and `git log --oneline -10`; inspect relevant code and tests before editing.
3. Read the docs relevant to the task (index: `docs/README.md`). Check `docs/DECISIONS.md` before changing direction.
4. If code and docs disagree, investigate the code and resolve the discrepancy explicitly.

## While working

- Work incrementally: small, testable steps; keep the build green.
- Respect approved decisions; propose changes as new decisions instead of silently deviating.
- Avoid unnecessary dependencies; justify any new one.
- Write tests alongside code. Run them. Report real output.
- Keep `docs/API_SPECIFICATION.md` and `docs/DATABASE_SCHEMA.md` in sync with code in the same task that changes them.

## Session end (every substantial task)

1. Run relevant checks (`cargo fmt --check`, `cargo clippy`, `cargo test`, web lint/tests — whichever exist) and record **actual** results.
2. **Update `CONTEXT.md`** (mandatory): what changed and why, files created/modified, decisions, tests run + results,
   what remains incomplete, the single next task, and the last-updated timestamp. Keep it a concise snapshot — not a transcript.
3. Update other affected docs and `CHANGELOG.md` where significant.
4. Summarise modified files and remaining work to the user.
5. Do **not** commit or push unless explicitly asked in the current message.

Never claim implementation, verification or test success that did not actually happen.
