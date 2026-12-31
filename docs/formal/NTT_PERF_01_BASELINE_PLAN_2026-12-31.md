# NTT-PERF-01 — Baseline Measurement Plan

**Date:** 2026-12-31  
**Status:** PLAN ONLY — no benchmark has been run  
**Scope:** Read-only performance investigation of the live BabyBear DEEP quotient interpolation path.  
**Protocol disposition:** No protocol, transcript, commitment, verifier, or cryptographic behavior changes are authorized by this plan.

## 1. Purpose

Establish reproducible measurements before optimizing the live subgroup interpolation and DEEP quotient path. The immediate questions are:

1. How much time is spent extracting trace columns?
2. How much time is spent in inverse FFT?
3. How much additional cost comes from allocation and copying?
4. How much time is spent in Horner evaluation and synthetic division?
5. Does repeated interpolation of the same column occur for multiple queries, and if so, what is the measurable cost?

This document records a benchmark design, not measured results or an implementation authorization.

## 2. Source observations

The following source files were inspected on branch `staging/proving-system-completion-2026-12-31`:

| File | Blob SHA | Observation |
|---|---|---|
| `crates/prover-server/src/deep_ali.rs` | `8ebffd3d9bb1108908451d6001fcb02603be1202` | `compute_single_quotient` extracts a trace column, calls `interpolate_subgroup`, evaluates by Horner, and performs synthetic division. |
| `crates/prover-server/src/deep_ali.rs` | same blob | `interpolate_subgroup` rejects empty, singleton, and non-power-of-two heights; it obtains `primitive_root(h)` and calls `Radix2Interpolator::interpolate_column`. |
| `crates/oracle-layer/src/fft.rs` | `c34b70e43ca775d09bc8e7bd92c6af4420b3ee28` | `ifft` clones the evaluation slice, runs the inverse radix-2 transform, then scales by the inverse domain size. The internal transform operates in place on its owned vector. |
| `crates/tscp-backends/src/avx512.rs` | `1aed482c1660f5902ee3d32df1c249e6b3e7b39d` | Explicitly documented placeholder; delegates to generic `Radix2Dit`, contains no AVX-512 intrinsics. |
| `crates/tscp-backends/src/scalar.rs` | `08b6922c2a1d868f6aa3c887f86cd1d6cd97e6c3` | Also delegates to `Radix2Dit`; both backend wrappers allocate an owned vector and copy results back. |

The live `prover-server` manifest depends directly on `p3-dft` and `oracle-layer`; it does not declare `tscp-backends` as a dependency. Therefore, changing the placeholder backend alone would not accelerate the inspected DEEP interpolation path.

The `TraceEvaluator` / naive Lagrange interpolation code in `deep_ali.rs` is documented as dormant scaffolding and must not be mistaken for the live `compute_single_quotient` path.

## 3. Benchmark matrix

Use deterministic, pre-generated BabyBear inputs and release-mode benchmarks. Initial dimensions:

- Trace heights: 256, 1,024, 4,096, and 16,384 rows.
- Trace widths: 1, 4, and 16 columns.
- Query counts: 1, 2, 4, and 8.
- Query patterns: all queries target one column; queries target distinct columns; mixed repeated/distinct columns.

Before benchmarking, confirm that every selected height is accepted by the current subgroup interpolation implementation and that generated values are identical across compared cases.

## 4. Measurements

Measure separately, where the harness permits:

1. Trace-column extraction into an owned vector.
2. Inverse FFT including its current clone/allocation.
3. Inverse FFT with a pre-owned mutable buffer, as a benchmark-only prototype if it can be isolated without changing production code.
4. Horner evaluation at the DEEP point.
5. Synthetic division.
6. End-to-end single quotient construction.
7. End-to-end batch quotient construction for the query patterns above.

Record elapsed time, throughput, allocation count/bytes if a reliable allocator instrument is available, and peak memory if available. Do not infer allocation counts from elapsed time.

## 5. Controls and evidence

Every benchmark report must include:

- Repository, branch, exact commit SHA, and dirty/clean state.
- Rust toolchain, Cargo profile, dependency lockfile identity.
- CPU model, enabled instruction features, operating system, and relevant runtime settings.
- Benchmark source revision and exact command.
- Warm-up, sample count, measurement duration, and raw Criterion output.
- Input-generation seed and dimensions.
- Correctness comparison against the unchanged scalar/reference path.

Run repeated samples on an otherwise idle machine. Do not compare results from materially different hardware or compiler settings as if they were a controlled A/B experiment.

## 6. Candidate optimization hypotheses — not approved changes

### H1: Owned-buffer IFFT entry point

The current IFFT copies a slice into a new vector before performing an in-place transform. A separate owned-buffer entry point may remove one allocation/copy for callers that already own the evaluation vector.

Acceptance requires exact output equality with the existing IFFT across all benchmark sizes and edge cases. Preserve the existing API until measurements justify an additive API.

### H2: Reuse interpolation for repeated column queries

The current single-quotient routine extracts and interpolates a column for each query. If multiple queries target the same column, a batch-level cache of coefficient vectors may avoid repeated interpolation.

Before any implementation, establish query ordering and transcript-observation semantics. The optimization must preserve output ordering and all externally observable protocol behavior. Do not reorder challenger observations or change transcript inputs.

### H3: SIMD implementation

The current `Avx512Backend` is not an AVX-512 implementation and is not wired into the inspected live interpolation path. A real SIMD implementation would require a separate design, actual feature-gated intrinsics, differential tests against the scalar reference, and an explicit integration path. No SIMD performance claim is valid until those exist.

## 7. Stop conditions

Stop and report rather than optimize if:

- The benchmark cannot isolate the intended stage.
- The source path differs from the inspected revision.
- Correctness comparisons fail.
- A candidate requires changing transcript order, field representation, commitment behavior, or verifier semantics.
- Hardware/compiler controls are insufficient to support a meaningful comparison.

## 8. Current result

**No performance measurements have been collected.** No FFI bottleneck has been established. The source review identifies allocation/copy overhead and possible repeated interpolation as hypotheses only.

The Horner formal checkpoint is separate from this performance plan. The inverse FFT correspondence theorem remains the next formal-methods task; performance work does not replace or establish that theorem.

## 9. Provenance

- Actor: ChatGPT
- Platform: GitHub connector
- Account: `schlagetorren@gmail.com`
- App-Seat: `NOT_ESTABLISHED`
- Repository: `Cartilage-Stairwells/tscp-anchor`
- Branch: `staging/proving-system-completion-2026-12-31`
- Activity: Documentation-only benchmark plan
- Work status: Plan recorded; benchmark not run
- Evidence status: Source-backed hypotheses; no measured performance evidence
- Promotion: NONE
