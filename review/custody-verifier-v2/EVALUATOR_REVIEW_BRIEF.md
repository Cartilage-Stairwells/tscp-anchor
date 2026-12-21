# Independent Evaluator Review Brief — Custody Receipt Verifier v2.1

**Status:** REVIEW COMPLETED — HISTORICAL REVIEW BRIEF; NOT AN APPROVAL OR PROMOTION RECORD
**Repository:** `Cartilage-Stairwells/tscp-anchor`
**Implementation branch:** `repair/custody-verifier-v2.3` (merged via PR #112)
**Baseline commit:** `3fee345dedd73d9ea3d9f7103dc49170ff8ac54f`
**Implementation status:** merged to `master` by PR #112 at `a2cf1e427cb1f84e2b71ffe2db8a8a612b03b064`; post-merge depth hardening review documented by PR #114 at `b277e7a5c474c4218fc7b640e58e3b60ee24c591`
**Requested review:** independent technical review of the complete changeset, including strict JSON parser hardening and regression tests.

## 1. Review objective

Determine whether the proposed custody-receipt verifier v2.1 implementation is internally coherent, fail-closed where required, correctly bound to its referenced bytes and execution identities, adequately tested, and safe to merge as an implementation change.

This is not a request to certify any historical execution, establish hardware provenance, approve a release, or promote a receipt to VERIFIED. The verifier intentionally does not emit VERIFIED because the current design has no cryptographically verifiable evidence-origin trust root. A matching digest proves byte consistency relative to the supplied reference; it does not authenticate who produced the bytes or whether the observation is true.

## 2. Required evaluator independence

The evaluator must be a distinct reviewer/agent and must begin from a clean checkout at the exact baseline above. Do not treat the implementer's self-review or the local test results as independent review.

The evaluator should:
1. Obtain the complete review changeset package and verify its recorded baseline.
2. Create a fresh checkout of the baseline commit.
3. Apply the complete changeset without relying on the implementer's working directory, caches, generated files, or untracked state.
4. Inspect the entire diff, not only the summary or selected files.
5. Run the commands in §5 and record exact outputs, environment, Python version, and checkout identity.
6. Attempt adversarial mutations beyond the existing tests.
7. Return findings with severity, file/line, reproduction, impact, and a concrete remediation recommendation.

## 3. Changeset scope

Expected changed/added paths:

### Modified
- `EXECUTION_TRACE_RECEIPT.md`
- `IMPLEMENTATION_TARGET_BINDING.md`
- `VERIFICATION_INVARIANTS.md`
- `tests/custody/mutation_tests.py`
- `tests/custody/verify_custody_receipts.py`

### Added
- `tests/custody/receipt-fixtures.toml`
- `tests/custody/unit/__init__.py`
- `tests/custody/unit/test_verifier_v2.py`
- `tests/custody/integration/__init__.py`
- `tests/custody/integration/test_manifest_integrity.py`
- `tests/custody/fixtures/v2/receipts/synthetic_limited.json`
- `tests/custody/fixtures/v2/evidence/0-build_identity.json`
- `tests/custody/fixtures/v2/evidence/1-execution_record.json`
- `tests/custody/fixtures/v2/evidence/2-target_binding.json`
- `tests/custody/fixtures/v2/evidence/3-scope_result.json`
- `tests/custody/fixtures/v2/evidence/4-gate_record.json`
- `tests/custody/fixtures/v2/evidence/5-lifecycle_history.json`
- `tests/custody/fixtures/v2/artifacts/kernel.bin`
- `tests/custody/fixtures/v2/locks/Cargo.lock`
- This review brief and the acceptance checklist.

The original twelve historical receipt fixtures are intended to remain byte-identical to the baseline. The existing workflow `.github/workflows/review-lifecycle.yml` is intentionally unchanged.

## 4. Design claims to challenge

The implementation claims to enforce:
- Explicit manifest-based fixture enumeration and exact expected disposition/reason-code matching.
- Strict receipt/evidence schema and type checks, including rejection of Boolean values where integers are required.
- Recursive duplicate JSON object-key rejection and non-finite numeric constant rejection in receipts and evidence. Default last-key-wins parsing and NaN/Infinity acceptance must not be possible.
- Evidence, artifact, and dependency-lock SHA-256 recomputation from actual bytes.
- Relative-path confinement to the fixture root; rejection of absolute paths, traversal, symlink escape, and non-regular files.
- Unique evidence references and subject/commit/execution identity consistency.
- Exact target/backend/symbol binding and a separately referenced execution record.
- Hardware-specific evidence requiring all required evidence classes: hardware feature probe, disassembly, and harness isolation, bound to the same execution.
- Explicit no-fallback and backend agreement.
- Positive, fully passing scope case counts.
- Contiguous gate sequence and exact predecessor links.
- Attributable, ordered, continuous lifecycle transitions with unique IDs and timezone-aware nondecreasing timestamps.
- Receipts cannot grant authority or promote themselves.
- Legacy inputs are migration-only; self-asserted legacy evidence cannot become VERIFIED.
- Disposition precedence FAILED > HOLD > LIMITED > VERIFIED.
- No VERIFIED disposition until a cryptographically verifiable evidence-origin trust root is specified and implemented.

Treat each item as a claim to verify against code and adversarial tests, not as an established fact.

## 5. Reproduction commands

From the repository root, using Python 3:

```bash
python3 -m py_compile   tests/custody/verify_custody_receipts.py   tests/custody/unit/test_verifier_v2.py   tests/custody/integration/test_manifest_integrity.py   tests/custody/mutation_tests.py

python3 tests/custody/verify_custody_receipts.py
python3 tests/custody/mutation_tests.py
python3 scripts/run_review_lifecycle_tests.py
git diff --check
```

The implementation workspace previously reported:
- Manifest oracle: 13/13 entries matched.
- Unit/integration suite: 32/32 passed after duplicate-key and non-finite-constant hardening.
- Review lifecycle suite: 5/5 passed.
- Historical fixture baseline blob identities: 12/12 unchanged.
- Workflow file unchanged.

These are implementer-reported local results. The evaluator must independently reproduce them and report any environmental differences. No GitHub Actions run has been performed for this changeset.

## 6. Priority adversarial review areas

1. **JSON ambiguity:** duplicate keys at every nesting depth, escaped-equivalent keys, malformed UTF-8, rejection of NaN/Infinity constants, huge/deep inputs, and parser exception handling.
2. **Filesystem boundary:** symlink swaps, symlinked parent directories, path normalization, hard links, TOCTOU windows, special files, and paths with platform-specific separators.
3. **Digest binding:** ensure the exact bytes consumed are the bytes hashed; test mutation between read/hash/use if relevant to the execution model.
4. **Identity binding:** receipt/evidence cross-substitution across repository, commit, execution, run attempt, target, symbol, backend, claim, and scope.
5. **Hardware claims:** verify required feature sets and evidence class completeness; challenge whether supplied probe/disassembly/isolation records can be self-authored or spoofed.
6. **Lifecycle and gates:** duplicate/reordered IDs, cycles, missing/extra predecessors, timestamp edge cases, state skips, and actor attribution.
7. **Disposition logic:** prove precedence and ensure missing/unknown evidence cannot become LIMITED or VERIFIED accidentally.
8. **Manifest integrity:** duplicate entries, omitted files, path traversal in manifest, incorrect expected reason codes, and deterministic output.
9. **Compatibility:** determine whether replacing the prior mutation runner removes any meaningful prior coverage or changes CI assumptions.
10. **Documentation/code agreement:** ensure every claimed invariant maps to executable enforcement and tests; distinguish validation from authenticity.

## 7. Required review output

Return:
- Evaluator identity and separation from implementer.
- Exact baseline and changeset/package digest.
- Clean-checkout procedure and commands.
- Test results, including exact counts and any skipped tests.
- Findings ranked Critical / High / Medium / Low / Informational, with reproduction evidence.
- A table mapping each invariant to implementation location, test coverage, and residual risk.
- Explicit determination whether the implementation is acceptable for merge consideration, needs revision, or is rejected.
- Separate determination that evidence authenticity / VERIFIED promotion remains unresolved unless the trust-root design is independently addressed.

## 8. Authority boundary

This brief authorizes review only. It does not authorize edits to frozen artifacts, commits, pushes, merges, releases, or promotion. Any requested remediation must be returned as findings for separate authorization.

**Disposition at dispatch (historical):** REVIEW_REQUESTED / IMPLEMENTATION_NOT_INDEPENDENTLY_VERIFIED / PROMOTION_NOT_AUTHORIZED.

**Outcome:** Independent v2.2/v2.3 review and post-merge depth-limit review are recorded in the companion evaluator reports. PR #112 merged the implementation; PR #114 added the post-merge depth review. Trust-root authenticity remains NOT_ESTABLISHED and VERIFIED promotion remains NOT_AUTHORIZED.
