# DEEP-ALI Formal Baseline — 2026-12-31

## Baseline identity

- Repository: `Cartilage-Stairwells/tscp-anchor`
- Branch: `staging/proving-system-completion-2026-12-31`
- Reference commit: `c255477c2e79a2c6ff8926dfa7c5af0fa328083e`
- Parent: `6c244398c256bc2a9fa3f54e7233046682621e81`
- Commit message: `Correct sign in synthetic division remainder proof`
- Disposition: reference baseline only; no tag or promotion created by this note.

## CI matrix — exact reference commit

All four runs below were freshly read from the push-event workflow-runs endpoint for the exact reference commit. Each returned `status=completed`, `conclusion=success`.

| Workflow | Run ID | Result |
|---|---:|---|
| TSCP Verification Attestation | 52993491592 | completed / success |
| Rust Prover Server | 52993491580 | completed / success |
| DEEP-ALI Staging Verification | 52993491623 | completed / success |
| Verify Receipts | 52993491551 | completed / success |

## Formal receipt artifact

- Artifact ID: `18342006200`
- Name: `tscp-verification-receipt-c255477c2e79a2c6ff8926dfa7c5af0fa328083e`
- Produced by run: `52993491592`
- Artifact size: 12,584 bytes
- Created: `2026-12-31T15:52:05Z`
- Expires: `2027-03-31T15:47:03Z`
- GitHub artifact digest: `sha256:5e4fb37027127185fcfec50509fa5a31edb1ec80435b1283b69cdcb4dc8771ac`
- Independently downloaded ZIP SHA-256: `5e4fb37027127185fcfec50509fa5a31edb1ec80435b1283b69cdcb4dc8771ac`
- Digest comparison: MATCH.

The three other workflow runs returned no attached artifacts. Their successful run records are evidence of workflow conclusions, not separate artifact digests. Do not manufacture or infer per-workflow artifact hashes.

## Formal build and audit scope

- Lean: `4.33.0-rc2` (`d8b18978322de05a8f3dba51ef03cf5461676c17`)
- Mathlib: `51e6992efd06126df61a496bebf8f49482a4e129` (`v4.33.0-rc2`)
- Declared build roots: 12/12 passed.
- Source theorem declarations: 116.
- Classification: 50 clean + 46 foundational-only + 20 classical = 116.
- Project axioms: 0.
- Sorry-dependent declarations: 0.
- Environment constants audited: 964.
- Kernel-level dependency audit and expected-gaps gate: passed.

This is a kernel/build hygiene checkpoint. It does not establish universal Rust/Lean implementation equivalence, full DEEP-ALI/FRI protocol soundness, or production readiness. The classical and foundational-only classifications remain explicit dependencies.

## Evidence handling and current disposition

- Preserve artifact `18342006200` and its digest as immutable historical evidence.
- This note records the baseline and run matrix; it does not replace, rewrite, or reclassify the original receipt.
- App-Seat: `NOT_ESTABLISHED`.
- Promotion: `NONE`.
- PR / merge: `NONE`.
- Governing status: **HOLD — SOUNDNESS OPEN**.

## Next proof obligations

Proceed on the same isolated staging branch in this order:

1. Horner-list evaluation correspondence, including empty/singleton cases and coefficient order.
2. Ordered two-adic subgroup inverse-FFT interpolation correspondence, including root-of-unity order, row-index mapping, inverse normalization, and bit-reversal conventions.
3. DEEP quotient-vector binding and differential replay.
4. Random-combination cancellation bound with explicit field and sampling assumptions.
5. FRI proximity theorem and soundness-error composition.

For every new formal result, record changes to Classical / foundational dependency classifications. Differential boundary-witness replay is required before any PR or promotion gate is considered.
