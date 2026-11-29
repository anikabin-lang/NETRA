# NETRA Documentation Index

Start with [CONTEXT.md](../CONTEXT.md) for the current project state, then use this index.

## Project and product
| Document | Scope |
|---|---|
| [PROJECT_CHARTER.md](PROJECT_CHARTER.md) | Mission, problem, objectives, scope, out-of-scope, success criteria |
| [PRODUCT_REQUIREMENTS.md](PRODUCT_REQUIREMENTS.md) | Requirements per module with IDs and P0/P1/P2 priorities; role permission matrix |
| [USER_PERSONAS_AND_WORKFLOWS.md](USER_PERSONAS_AND_WORKFLOWS.md) | Personas, pain points, end-to-end workflows |
| [HACKATHON_COMPLIANCE.md](HACKATHON_COMPLIANCE.md) | Challenge statement, six-criterion audit, alignment matrix, security summary, risks |
| [SUBMISSION_READINESS.md](SUBMISSION_READINESS.md) | Submission rules, repo size, secret audit, Cloud Run readiness, checklists, owner actions, demo story |
| [DEMO_PLAN.md](DEMO_PLAN.md) | Fictional business, synthetic data, demo scenarios and expected outcomes |

## Architecture and design
| Document | Scope |
|---|---|
| [SYSTEM_ARCHITECTURE.md](SYSTEM_ARCHITECTURE.md) | Architecture, module boundaries, data flow, integrations, repo layout |
| [DATABASE_SCHEMA.md](DATABASE_SCHEMA.md) | Tables, columns, constraints, indexes, tenancy, RLS |
| [DATA_DICTIONARY.md](DATA_DICTIONARY.md) | Meaning of business, financial, evidence and intelligence terms; provenance vocabulary |
| [API_SPECIFICATION.md](API_SPECIFICATION.md) | API conventions, auth, errors, endpoint inventory, examples |
| [AI_ML_DESIGN.md](AI_ML_DESIGN.md) | Extraction pipeline, schemas, prompt-injection defences, rules, scoring, explainability, ML |
| [THREAT_MODEL_AND_SECURITY.md](THREAT_MODEL_AND_SECURITY.md) | Assets, trust boundaries, threats, mitigations, SSRF, sandboxing, auth design |

## Engineering process
| Document | Scope |
|---|---|
| [TESTING_AND_QUALITY.md](TESTING_AND_QUALITY.md) | Test strategy, mandatory security suites, quality gates, error handling |
| [DEVELOPMENT_SETUP.md](DEVELOPMENT_SETUP.md) | Environment, prerequisites, env vars, commands (Verified vs Pending) |
| [DEVELOPMENT_ROADMAP.md](DEVELOPMENT_ROADMAP.md) | Phases, milestones, dependencies, priorities |
| [DECISIONS.md](DECISIONS.md) | Decision log: approved, proposed, open decisions |
| [decisions/ADR-0001-modular-monolith.md](decisions/ADR-0001-modular-monolith.md) | ADR: Rust modular monolith |

## Root-level documents
| Document | Scope |
|---|---|
| [README.md](../README.md) | Public project overview |
| [CONTEXT.md](../CONTEXT.md) | Living snapshot of project state — read first every session |
| [CLAUDE.md](../CLAUDE.md) | Claude Code instructions (imports AGENTS.md) |
| [AGENTS.md](../AGENTS.md) | Canonical coding-agent rules |
| [CONTRIBUTING.md](../CONTRIBUTING.md) | Development standards, conventions, Git workflow |
| [SECURITY.md](../SECURITY.md) | Security policy and vulnerability reporting |
| [CHANGELOG.md](../CHANGELOG.md) | Notable changes |

## Source-of-truth map

| Question | Authoritative document |
|---|---|
| What is the current state / next task? | CONTEXT.md |
| What should the product do? | PRODUCT_REQUIREMENTS.md |
| How is it structured? | SYSTEM_ARCHITECTURE.md |
| What does the DB look like? | DATABASE_SCHEMA.md (must match migrations) |
| What does the API look like? | API_SPECIFICATION.md (must match code) |
| What has been decided? | DECISIONS.md + ADRs |
| What rules must agents follow? | AGENTS.md |
