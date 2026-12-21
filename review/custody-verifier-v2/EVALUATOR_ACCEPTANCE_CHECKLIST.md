# Custody Receipt Verifier v2.1 — Evaluator Acceptance Checklist

**Status:** HISTORICAL EVALUATOR CHECKLIST — EXECUTION RESULTS RECORDED IN COMPANION REPORTS
**Baseline:** `3fee345dedd73d9ea3d9f7103dc49170ff8ac54f`
**Implementation branch:** `repair/custody-verifier-v2.3` (merged by PR #112; post-merge review PR #114)
**Acceptance scope:** implementation quality and test integrity only. This checklist does not authorize or establish VERIFIED evidence.

This checklist is retained as the evaluator's review instrument. Do not treat its unchecked boxes as the final result; consult the companion v2.2/v2.3 and post-merge depth reports for executed results and findings. Do not infer VERIFIED evidence or promotion authority from implementation acceptance.

## A. Provenance and clean checkout

- [ ] Evaluator is distinct from the implementation author/agent.
- [ ] Clean checkout starts at the exact baseline commit.
- [ ] Baseline commit object and repository identity are recorded.
- [ ] Complete changeset package digest is recorded and verified.
- [ ] All modified and added paths are accounted for; no unexplained omissions.
- [ ] No local caches, ignored files, generated state, or implementer workspace artifacts are required.
- [ ] Evaluator records OS, architecture, Python version, and relevant tool versions.

## B. Full changeset review

- [ ] Entire verifier replacement reviewed, including error paths and exception handling.
- [ ] Mutation runner reviewed for lost or weakened pre-existing coverage.
- [ ] All new unit and integration tests reviewed for meaningful assertions.
- [ ] Manifest reviewed for completeness, deterministic behavior, and safe path handling.
- [ ] All six synthetic evidence records, receipt, artifact, and lock fixture reviewed.
- [ ] Documentation accurately describes executable behavior and limitations.
- [ ] No unrelated files or workflow changes are present.
- [ ] Historical receipt fixtures remain byte-identical to baseline.
- [ ] No commits, pushes, merges, releases, or promotions are part of this review operation.

## C. Strict parser behavior

- [ ] Duplicate keys rejected in top-level receipt objects.
- [ ] Duplicate keys rejected in nested receipt objects.
- [ ] Duplicate keys rejected in evidence objects and nested payloads.
- [ ] Escaped-equivalent duplicate keys are rejected after JSON key decoding.
- [ ] Malformed JSON and invalid UTF-8 fail closed with stable, bounded diagnostics.
- [ ] Non-finite constants (NaN / Infinity) are rejected in both receipts and evidence.
- [ ] Excessive nesting / oversized inputs fail safely without uncontrolled resource use.
- [ ] Parser exceptions cannot escape the verifier as an unhandled crash or accidental success.
- [ ] Duplicate-key regression tests fail if strict object-pairs parsing is removed.

## D. Filesystem and digest integrity

- [ ] Absolute paths rejected.
- [ ] Parent traversal rejected.
- [ ] Symlink escape rejected, including parent-directory symlink cases.
- [ ] Non-regular files rejected.
- [ ] Duplicate evidence paths rejected.
- [ ] Artifact bytes are read and SHA-256 recomputed.
- [ ] Dependency lock bytes are read and SHA-256 recomputed.
- [ ] Evidence raw bytes are hashed and parsed consistently.
- [ ] Reviewer assesses hard-link and TOCTOU exposure against the intended threat model.
- [ ] Digest format and placeholder rejection are strict and unambiguous.

## E. Identity, execution, and scope binding

- [ ] Subject/repository/commit identities are cross-bound across receipt and evidence.
- [ ] Execution ID, run ID, run attempt, and target triple are validated.
- [ ] Boolean-as-integer confusion is rejected.
- [ ] Requested backend equals executed backend.
- [ ] Invocation is explicit and fallback is explicitly false.
- [ ] Target symbol identity is exact and independently bound to execution evidence.
- [ ] Claim ID and scope ID bind to scope-result evidence.
- [ ] Scope case count is positive and all required cases pass.
- [ ] Missing build identity cannot be accepted.
- [ ] Legacy receipts cannot become VERIFIED based only on self-assertions.

## F. Hardware and observation independence

- [ ] Hardware-specific receipt requires a successful structured feature probe.
- [ ] Required CPU feature set is explicit and checked.
- [ ] Disassembly evidence is mandatory where required by the contract.
- [ ] Harness-isolation evidence is mandatory where required by the contract.
- [ ] All observation records bind to the same subject, commit, and execution.
- [ ] Producer-reported or self-authored origin labels are not treated as authenticated provenance.
- [ ] Reviewer tests a coupled observer/target and spoofed evidence-origin scenario.
- [ ] Hardware presence is not inferred from text labels or symbol names alone.

## G. Gate and lifecycle integrity

- [ ] Gate sequence is contiguous.
- [ ] Gate predecessor chain is exact, with no missing, extra, or cyclic links.
- [ ] Lifecycle event IDs are unique.
- [ ] Lifecycle sequence and predecessor links are continuous.
- [ ] State transitions are valid and continuous.
- [ ] Actor attribution is required and checked.
- [ ] Timestamps are timezone-aware and nondecreasing.
- [ ] Duplicate, reordered, skipped, and malformed events fail or hold according to explicit policy.

## H. Disposition and manifest

- [ ] FAILED > HOLD > LIMITED > VERIFIED precedence is correctly implemented.
- [ ] Missing required evidence yields HOLD or FAILED as specified, never accidental VERIFIED.
- [ ] Manifest explicitly enumerates all historical fixtures.
- [ ] Manifest rejects duplicate/missing/extra fixture entries.
- [ ] Expected dispositions and reason-code sets match independently reviewed oracles.
- [ ] Complete synthetic control remains LIMITED, not VERIFIED.
- [ ] No current code path emits VERIFIED without an authenticated trust-root decision.
- [ ] Output is deterministic and suitable for CI parsing.

## I. Independent execution

- [ ] Python compilation command passes.
- [ ] Receipt verifier reports 13/13 manifest entries matched.
- [ ] Unit/integration runner reports 32/32 passed.
- [ ] Review lifecycle runner reports 5/5 passed.
- [ ] `git diff --check` passes.
- [ ] Workflow file is unchanged.
- [ ] All tests are run from the clean evaluator checkout.
- [ ] Evaluator adds at least one adversarial test not already present and records it.
- [ ] Exact logs, exit codes, and environment are retained.

## J. Findings and decision

- [ ] Every finding has severity, file/line, reproduction, impact, and recommendation.
- [ ] No Critical or High unresolved findings remain for implementation acceptance.
- [ ] Medium/Low findings are explicitly accepted with rationale or remediated in a separately authorized change.
- [ ] Reviewer confirms whether implementation is acceptable for merge consideration.
- [ ] Reviewer separately confirms trust-root/authenticity remains unresolved.
- [ ] Reviewer does not describe any receipt or execution as independently VERIFIED based on this implementation alone.

## Acceptance decision

- [ ] ACCEPTABLE FOR MERGE CONSIDERATION — independent review complete; no blocking findings.
- [ ] REVISION REQUIRED — findings attached; no merge recommendation.
- [ ] REJECTED — fundamental correctness/security issue.

**Separate evidence status:** TRUST_ROOT_UNDEFINED / AUTHENTICITY_NOT_ESTABLISHED / VERIFIED_PROMOTION_NOT_AUTHORIZED.

**Evaluator:** ____________________
**Date:** ____________________
**Changeset digest:** ____________________
**Review report reference:** ____________________
