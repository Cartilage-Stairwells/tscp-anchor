# Custody Verifier v2.3 Changeset

**Status:** MERGED — IMPLEMENTATION REVIEWED; SEE PR #112 AND POST-MERGE PR #114  
**Date:** 2026-12-20  
**Base:** `5c440bd566804dde238eea01cb7fbc6c065ce318` (v2.2 branch tip)  
**Branch:** `repair/custody-verifier-v2.3` (merged to `master` by PR #112)

## Scope

This changeset addresses the residual hardware-ISA classifier gap identified during review of v2.2 and closes the CI execution gap for the Python custody verifier.

### C-1 — Complete SSE family recognition

The prior substring hints included `sse4` but missed `sse2`, `sse3`, and `ssse3`. The classifier now tokenizes backend labels and matches complete ISA-family tokens for AVX, SSE/SSSE3, NEON, SVE, and ASIMD. This catches concrete SSE variants without broad-prefix false positives such as “svelte.”

Regression coverage includes `sse`, `sse2`, `sse3`, `ssse3`, `sse4`, `sse4.1`, and `sse4.2`, plus negative controls (`passenger`, `message-queue`, `svelte`, `scalar`, `baseline`).

### C-2 — Execute the Python verifier in CI

The receipt workflow now provisions Python 3.12, compiles the verifier and unit-test module, runs the custody mutation/integration suite, and checks the immutable fixture manifest before running the existing Node classified-receipt gate.

**Merge commit:** `a2cf1e427cb1f84e2b71ffe2db8a8a612b03b064` (PR #112).

## Evidence boundary

- This is an implementation changeset, not an independent evaluator report.
- CI execution was independently confirmed by the v2.3 evaluation recorded in PR #112 (run `50671930581`); this changeset document is historical and the merged implementation is at `a2cf1e427cb1f84e2b71ffe2db8a8a612b03b064`.
- No receipt authenticity or trust-root claim is added.
- The verifier's LIMITED ceiling remains unchanged where authenticity is not established.
- No VERIFIED promotion, release, or formal TSCP Condition D closure is asserted or authorized by this changeset. The implementation merge is recorded above; this changeset document itself does not grant authority.
