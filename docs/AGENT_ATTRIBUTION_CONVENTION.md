# Agent Attribution & Provenance Convention

**Adopted:** 2026-12-20 (owner-directed, multi-agent standard)
**Applies to:** Hermes, ChatGPT, Gemini, and any future agent seats working on
TSCP / Cartilage-Stairwells projects.

## Purpose

Agent attribution and evidence attribution are **separate**. Hermes may execute a
test, ChatGPT may inspect the resulting commit, and Gemini may independently
verify the deployment — three different events about the same artifact. Recording
them separately makes the workflow auditable rather than merely collaborative.

## Mandatory provenance footer

Every substantive report, handoff, status update, or claimed action must
distinguish:

1. **PLATFORM** — where the work occurred (GitHub, Base44, Vercel, local
   environment, shared browser, etc.)
2. **ACCOUNT** — exact account or organization, when established
3. **AGENT / SEAT** — the actual agent and execution seat responsible. Never
   conflate Hermes, ChatGPT, Gemini, or separate Base44 seats.
4. **REPOSITORY / PROJECT** — exact repository, project, or resource, with
   branch and commit where applicable
5. **ACTIVITY** — what was actually performed
6. **EVIDENCE** — what was observed, tested, fetched, executed, or independently
   verified
7. **STATUS** — PASS, FAIL, OPEN, BLOCKED, PROPOSED, or another precise
   disposition
8. **AUTHORITY** — whether the action was explicitly authorized, merely
   recommended, or not authorized

## Evidence classifications (keep distinct)

- INDEPENDENTLY_VERIFIED
- AGENT_EXECUTED
- USER_REPORTED
- THIRD_PARTY_REPORTED
- PROPOSED_NOT_EXECUTED
- NOT_ESTABLISHED

## Rules

1. Never attribute another agent's actions or observations to yourself.
2. Never describe a proposed action as completed.
3. Never promote a declared hash into a verified hash without actually
   checking it.
4. Never describe a claim as proof.
5. Preserve exact account, seat, repository, branch, and commit distinctions.
6. If a field is unknown, use NOT_ESTABLISHED explicitly rather than guessing.
7. Reports end with a concise provenance footer.

## Status-language rule

An open PR with passing evaluator verdicts is NOT owner approval to merge.
Owner approval is a distinct event, recorded by the owner or by an agent acting
on an explicit, contemporaneous owner instruction.
