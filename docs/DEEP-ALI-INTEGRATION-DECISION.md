# DEEP-ALI Integration Decision Record

**Status:** CANDIDATE DESIGN — NOT FROZEN, NOT A SOUNDNESS APPROVAL  
**Candidate base:** PR #103 head `71323c44095ba4185b783573571d09e0f267ac4f`  
**Candidate branch:** `integration/deep-ali-profile-uniform-sampler`  
**Related drafts:** PR #103, #108, #109, #110  
**Date:** 2026-12-20

## 1. Purpose and boundary

This branch is a separate integration candidate. It must not be merged into `master` or treated as a replacement for any draft PR until the implementation, transcript contract, compatibility policy, and independent cryptographic review are complete.

The candidate starts from PR #103 because that branch contains the bounded full-identity HTTP path. It will port selected transcript/profile and compatibility work from PR #109 deliberately. It will not merge either branch wholesale.

## 2. Query-index sampler decision for the candidate

The candidate will use Plonky3 `p3_challenger 0.6.1` `CanSampleUniformBits::<true>` for all **new profile-bound FRI query indices**, with the required power-of-two bit width. PR #103 already uses this interface in its bounded FRI path.

Rationale:

- `Cargo.lock` pins `p3-challenger 0.6.1`.
- The API documents a uniform distribution over `[0, 2^bits)`; with `RESAMPLE=true`, it resamples field elements when required to preserve uniformity.
- The implementation is a library-provided uniform-bit sampler, avoiding a second bespoke query-sampling implementation.
- The sampler is exact-uniform for the supported range, unlike ordinary field-bit masking.
- PR #109's field-element rejection/modulo-tail sampler is also intended to be unbiased, but it has a different transcript-consumption procedure. The candidate must not combine the two under one sampler identifier.

Reference: https://docs.rs/p3-challenger/0.6.1/p3_challenger/trait.CanSampleUniformBits.html

### Transcript consequences

- The candidate profile must encode a distinct sampler identifier for `CanSampleUniformBits::<true>`; it must not reuse PR #109's identifier for field-sample rejection.
- The bounded FRI `FRIU` domain-separation observation in PR #103 must be preserved consistently by prover and verifier, or replaced only with an explicitly versioned equivalent.
- Query indices remain independently sampled **with replacement**. Uniformity does not imply uniqueness.
- The verifier and prover must consume challenges in exactly the same order, including any internal resampling.
- The production profile, query count, and security parameters remain unfrozen.

## 3. Frozen v1 compatibility

Historical v1 proof serialization/transcript behavior remains a separate compatibility boundary:

- Legacy v1 keeps the historical field-sample modulo mapping and historical one-challenge-per-query consumption.
- New profile-bound FRI paths use the candidate's uniform-bit sampler and bind the profile before the initial commitment root.
- The legacy bridge must not be presented as a sound FRI path for arbitrary/noncanonical domains.
- Existing golden fixtures must remain byte-for-byte unchanged. The exact-head PR #109 Rust CI passed the v1 golden-byte comparison, pinned digest, digest-binding, and decode/verify-from-bytes tests.

No frozen fixture is to be edited as part of this integration.

## 4. Files requiring deliberate reconciliation

The branch comparison identified overlapping changes in:

- `crates/oracle-layer/src/fri_query.rs`
- `crates/prover-server/src/deep_ali_fri.rs`
- `crates/prover-server/src/deep_ali_identity.rs`
- `crates/prover-server/src/main.rs`

Additional PR #109-only work includes:

- `crates/oracle-layer/tests/fri_0_6_1_correctness.rs`
- `crates/tscp-verifier/src/oracle_bridge.rs`
- `docs/DEEP-ALI-FRI-VERIFIER-CONFIG.md`

PR #103-only work includes the bounded identity wire modules, workflow, and README changes. Port these without overwriting the bounded full-identity route.

## 5. Required integration gates

1. Reconcile FRI sampler API and transcript tags in every new bounded and unbounded profile-bound path.
2. Preserve the legacy v1 modulo transcript and prove byte-for-byte golden fixture stability.
3. Ensure the identity profile is absorbed before the trace commitment and the FRI profile before the first FRI commitment.
4. Ensure the verifier derives all security-relevant profile values from operator policy, not prover-selected metadata.
5. Retain exact query/opening cardinality checks and explicit with-replacement semantics.
6. Preserve bounded full-identity route semantics; quotient-only FRI must not be described as full DEEP-ALI identity verification.
7. Validate domain, degree, terminal-layer, trace-height, and quotient-length constraints together.
8. Run formatting, strict Clippy, debug tests, release tests, and receipt verification on the candidate's exact head.
9. Re-run frozen-v1 golden fixture checks on the candidate's exact head.
10. Keep Condition D OPEN and soundness NOT ESTABLISHED until the trace-proximity premise, FRI proximity composition, Fiat–Shamir model, grinding budget, and exact theorem-to-implementation mapping are independently reviewed.

## 6. Current non-claims

This decision record does not establish:

- a production query count or resource ceiling;
- a frozen production transcript profile;
- trace-column proximity;
- a complete FRI/DEEP-ALI soundness theorem;
- 128-bit security;
- independent cryptographic approval;
- authorization to merge or promote the candidate.

**Disposition:** continue as an isolated integration candidate. No merge, release, or master-branch mutation is authorized by this document.
