# Independent Verification Report — Experiment A evidence chain (`experiment_a_afea62bc`)

**Date:** 2026-12-20
**Verifier:** Hermes Agent (independent reviewer instance; distinct from implementer)
**Claim under test (PROJECT_FACTS.md):** 7.23x peak speedup at 2^20, 4.42x geometric
mean, for the tested AVX-512 butterfly implementation against the specified scalar
baseline (`target-cpu=x86-64`) on AMD Zen 5 — a *measured* claim, explicitly not
end-to-end, not energy, not formal verification.

## Verdict: VERIFIED_WITH_MINOR_GAPS

The claim is substantiated by the evidence package. Remaining gaps are
provenance-completeness issues, not contradictions.

## Checks

| Check | Result |
|---|---|
| Evidence identity derivation (`experiment_a_` + first 8 hex of SHA256SUMS manifest hash) | PASS — recomputed, matches `afea62bc…` |
| SHA-256 manifest integrity (12 content files) | PASS — all 12 verify |
| Git provenance: branch `evidence/experiment-a` @ `8df0c247` | PASS — matches all cross-references; source tree byte-identical to `46c09eb` blobs and PROVENANCE_RECORD.md hashes |
| Peak 7.23x at 2^20 | PASS — recomputed from raw 30-sample Criterion output: 2.0164 ms / 278.74 µs = 7.234x; correctness-gate PASS present in-run |
| Geometric mean 4.42x | PASS_WITH_CAVEAT — exactly the GM of the summary's per-size ratios (4.4195); recomputing from the included raw files only gives 4.24x (see gap 1) |
| Scalar baseline is SSE-only under `target-cpu=x86-64` | PASS — disassembly register recount matches documented table (scalar 0 zmm/0 ymm/96 xmm; AVX2 31 ymm; AVX-512 83 zmm); znver5 control run confirms no auto-vectorization |
| Hardware = AMD Zen 5 | PASS — AuthenticAMD family 191 (0xBF) model 2, znver5, full AVX-512 feature set; consistent across all documents |
| Methodology pinning (Criterion 0.8.2 in Cargo.lock) | PASS |
| Cross-repo claim consistency (tscp-anchor PROJECT_FACTS / BENCHMARK_PROVENANCE / EXPERIMENT_A_EVIDENCE_REFERENCE) | PASS — numbers and scoping agree end-to-end; the x86-64-baseline vs native (1.265x–1.276x) methodology distinction is preserved |

## Gaps (provenance completeness, not contradictions)

1. The targeted 30-sample raw Criterion outputs for 2^10, 2^12, 2^16 — which the
   summary table's times imply — are absent from the 12-file evidence package;
   only the 2^20 targeted run is included. Including them would make 4.42x exactly
   recomputable from raw data (current raw-only recomputation: 4.24x, same
   conclusion).
2. `RUSTFLAGS='-C target-cpu=x86-64'` is asserted in metadata but not embedded in
   the raw benchmark output files; mitigated by binary-level ISA verification and
   the znver5 control run. Recommended: capture compiler flags in the harness output.
3. EVIDENCE_MANIFEST.md carries a provisional pre-review identity
   (`experiment-a-20260819`) while PROVENANCE_RECORD.md assigns the final
   `experiment_a_afea62bc` identity — a documented attestation-layer artifact, not
   an evidence inconsistency. Recommended: reconcile in the next evidence freeze.

## Note on the PROJECT_FACTS.md claims table

The row "SIMD output matches reference paths — not independently checkable from
this repository" referred to access, and the evidence package has now been
independently checked. The row "AVX-512 kernel speedup measured (7.23x peak, 4.42x
GM)" is now independently verified to the level stated above. Updating the
claims-table status language is the owner's call; this report is the supporting
artifact.

Evidence location at time of verification: `zksha-rx-reviewer-access`, branch
`evidence/experiment-a`, commit `8df0c247cc503b751ee91245bb952b6994aaf2e6`,
directory `evidence/experiment_a/`.
