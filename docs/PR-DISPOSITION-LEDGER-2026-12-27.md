# PR Disposition Ledger — TSCP Evidence Admission

**Record date:** 2026-12-27  
**Disposition:** **HOLD — SOUNDNESS OPEN**  
**Scope:** Reconciles the live disposition of `Cartilage-Stairwells/tscp-anchor#134` and `Cartilage-Stairwells/canonical-algo-spec#10`. This is a documentation record, not a merge, promotion, or soundness certification.

## Executive disposition

Both pull requests remain **OPEN / DRAFT / UNMERGED**. Neither is authorized for merge or promotion. Exact-head GitHub Actions runs were read back for both current heads and completed successfully. Successful CI is evidence that the recorded workflows executed successfully; it is not proof of producer authenticity, measurement truth, collector identity, trust-root authority, independent observation, or overall TSCP soundness.

| PR | Current head (full SHA) | Live state | Exact-head workflow readback |
|---|---|---|---|
| [tscp-anchor#134](https://github.com/Cartilage-Stairwells/tscp-anchor/pull/134) | `3af6d82780eb510884f97473f3a2ba7df9811307` | Open, draft, unmerged | 5/5 listed PR-event workflow runs completed successfully; see below |
| [canonical-algo-spec#10](https://github.com/Cartilage-Stairwells/canonical-algo-spec/pull/10) | `90f2d0af843f5fc4b2573e73d1f284da2e4b2c9b` | Open, draft, unmerged | 1/1 listed PR-event workflow run completed successfully; see below |

## PR #134 — bounded telemetry admission

**Repository:** `Cartilage-Stairwells/tscp-anchor`  
**Branch:** `admission/algorithm-telemetry-bundle` → `master`  
**Current head:** `3af6d82780eb510884f97473f3a2ba7df9811307`  
**Live GitHub readback:** PR open; draft; unmerged. A subsequent metadata read returned `mergeable=false`; this flag is recorded as a live API value, not interpreted as a soundness or merge decision.  
**PR URL:** https://github.com/Cartilage-Stairwells/tscp-anchor/pull/134

### Exact-head CI evidence

GitHub Actions workflow-run readback for the exact current head returned:

| Workflow | Run | Run ID | Conclusion |
|---|---:|---:|---|
| TSCP Verification Predicate CI | #309 | `52078737956` | success |
| TSCP Acceptance | #258 | `52078736860` | success |
| Verify Receipts | #1206 | `52078736885` | success |
| WASM Smoke Test (JIT) | #314 | `52078736916` | success |
| Review Lifecycle Validation | #187 | `52078736855` | success |

The combined commit-status endpoint returned an empty status list. The five workflow-run records above are the positive CI evidence; no additional combined statuses are inferred.

The PR body reports executor-side results at this head: 53/53 telemetry tests, 86/86 unit tests, and 16/16 checks. These counts are retained as **PR-body / executor-reported evidence**, not independently rerun by this ledger update.

### Bounded owner dispositions

- **A14 — CLOSED, bounded.** Owner-accepted scope is verifier-enforced declared, digest-bound consistency between the telemetry bundle and its admitting parent receipt. It does not authenticate the producer or establish measurement truth, actual collection during the claimed execution, collector identity, or trust-root authority. Residual N13 remains admitted by design.
- **A11 — CLOSED, bounded (owner disposition reported 2026-12-27).** Closure is limited strictly to declared telemetry records being schema-conformant under the pinned canonical schema plus the A11 validation profile. A separate second-seat reproduction is reported as 40/40 case-identical adversarial harness results. This closure does not establish observation, authenticity, measurement truth, collector identity, trust-root authority, or overall TSCP soundness.
- **A11 evidence provenance:** The owner disposition and 40/40 second-seat result are recorded here as user-supplied / cross-seat reported evidence. They were not independently re-executed by the GitHub readback performed for this ledger. The current PR body still contains earlier wording that A11 owner closure and independent reproduction are open; that wording is superseded by the 2026-12-27 owner disposition above and should not be treated as current.
- **Open boundaries explicitly retained in the current PR body:** A12, B1, A7/A8, and A13; N14 receipt-path alias/test alignment remains a separately tracked regression-suite follow-up. R1–R5 remain labelled admissions in the A11 record. No closure is inferred for any of these items by the A11 disposition.
- **Identity-admission consistency review — OPEN / NOT RECONCILED.** A source-review comment remains in the PR conversation (comment ID `6508877609`, 2026-12-25) identifying malformed/missing manifest, bridge-subject, and record identity values that could compare equal. Later PR-body text reports consumer-side identity validation and negative tests, but this ledger does not treat that narrative alone as closure of the cross-repository consistency review. Required reconciliation: verify current-head enforcement against the canonical schema's required/nonempty/type/pattern constraints and record-role rules, with digest-rebound adversarial cases; record the exact tests and disposition before closing this item.
- Earlier adversarial transition counts (including the 26-gap / 10-enforced baseline and the later 13-closed / 13-open report at head `cc78e8c8d86ebfb554bb2e59cd6c59a0b6f2599d`) are historical head-specific evidence, not a substitute for a fresh adversarial run at `3af6d82780eb510884f97473f3a2ba7df9811307`.

### Authority boundary

The telemetry evidence class remains bounded. It does not become hardware evidence, independently observed evidence, or promotion evidence. The PR remains unmerged and unpromoted. **HOLD — SOUNDNESS OPEN.**

## PR #10 — custody receipt byte binding

**Repository:** `Cartilage-Stairwells/canonical-algo-spec`  
**Branch:** `hardening/v1.8.1-custody-receipt-binding` → `main`  
**Current head:** `90f2d0af843f5fc4b2573e73d1f284da2e4b2c9b`  
**Live GitHub readback:** PR open; draft; unmerged; mergeable reported true.  
**PR URL:** https://github.com/Cartilage-Stairwells/canonical-algo-spec/pull/10

### Exact-head CI evidence

GitHub Actions workflow-run readback for the exact current head returned:

| Workflow | Run | Run ID | Conclusion |
|---|---:|---:|---|
| conformance | #66 | `52060533030` | success |

The combined commit-status endpoint returned an empty status list. Earlier tracker material reported 2/2 conformance checks at an earlier head; that historical count is not carried forward as a current-head count. Current exact-head evidence is the one successful `conformance` workflow run listed above.

### Scope and boundary

The live PR description reports exact manifest-byte binding, bridge-emitter and verifier source-byte binding, verifier-derived receipt records, required reason codes, disposition/result agreement, FAILED-receipt constraints, removal of `INDEPENDENTLY_OBSERVED` from permitted origins, and adversarial schema/digest-binding checks.

The PR description also records optional `subject.parent_binding` fields and bridge emission support. A schema-valid standalone receipt without a binding is not thereby admitted by `tscp-anchor`; parent-bound admission is enforced by the consuming verifier. The binding establishes declared, digest-bound consistency, not producer authenticity, measurement truth, or proof of actual collection.

No independent cross-repository soundness claim is made. PR #10 remains unmerged and unpromoted. **HOLD — SOUNDNESS OPEN.**

## Cross-PR dependency and evidence separation

1. PR #10 defines and emits custody-receipt and parent-binding structures; PR #134 consumes and enforces the parent binding at the TSCP admission boundary. A schema-valid receipt is not equivalent to successful TSCP admission.
2. The two PRs are separate repositories, branches, commits, and workflow evidence. Passing CI in one repository does not establish the other repository's behavior.
3. The current-head CI records above are direct GitHub Actions readbacks. Test counts and owner/cross-seat dispositions copied from PR descriptions or user-supplied records retain those origins; they are not relabelled as this reviewer's independent execution.
4. No merge, promotion, trust-root authorization, or overall soundness closure is authorized or recorded here.

## Provenance footer

- **Actor:** ChatGPT, GitHub-connected documentation reviewer
- **Platform:** GitHub
- **Account / seat used:** Cartilage-Stairwells GitHub connection
- **Primary record repository:** `Cartilage-Stairwells/tscp-anchor`
- **Secondary repository reviewed:** `Cartilage-Stairwells/canonical-algo-spec`
- **Activity:** Read current PR metadata; read exact-head Actions workflow runs and combined commit statuses; create this documentation ledger
- **Work status:** Documentation commit only; no PR merge; no promotion; no security behavior changed
- **Evidence status:** Current PR metadata and workflow runs directly read back; A11 owner disposition and second-seat 40/40 result retained as user-supplied / cross-seat reported evidence; no independent adversarial rerun performed in this activity
