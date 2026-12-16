# Plonky3 advisory review — 2026-12-16

Three High-severity Plonky3 advisories were raised for review on 2026-12-16. Two of
them are tracked by **commit hash rather than crate version**, which means dependency
scanners may not surface them at all, and a vendored fork is not covered by dependency
scanning in any case. That gap is the reason this review exists, not the individual
CVEs.

Scope: the `p3-*` crates in every lock file this organisation ships, plus the vendored
fork at `Cartilage-Stairwells/plonky3-zksha`.

## 1. GHSA-vj64-rjf3-w3v7 / CVE-2026-46654 — `p3-challenger`, High

Transcript malleability and challenge entropy loss in
`MultiField32Challenger::duplexing`. Affected ranges: `< 0.4.3` and `>= 0.5.0, < 0.5.3`.

Every `p3-challenger` in our lock files, with its position relative to those ranges:

| Lock file | Version | Affected? |
|---|---|---|
| `tscp-anchor/Cargo.lock` | 0.6.1 | no — above the 0.5.x range |
| `tscp-anchor/crates/oracle-layer/Cargo.lock` | 0.4.3 | no — exactly the 0.4.x fix |
| `tscp-anchor/crates/oracle-layer/Cargo.lock` | 0.6.0 | no — above the 0.5.x range |
| `avx512-butterfly/plonky3_bench2/Cargo.lock` | 0.6.3 | no — above the 0.5.x range |

Verdict: **no crate-version exposure.** The fork's in-tree
`challenger/src/multi_field_challenger.rs` is not versioned this way and was inspected
separately: it absorbs with an explicit length tag
(`absorb_rate_padded_with_tag(chunk, tag)`), and `sample_bits` bounds the shift in
`u64` with the stated reason that a `u32` shift of 32 or more would wrap and zero the
mask, accepting any witness. Both are the class of defect this advisory describes.

## 2. GHSA-m23j-cj9m-ppg9 — FRI verifier missing size checks, High

Fixed at commit `367f76133c3e614f65e856ef21c4963237d6907d`. A proof with an invalid
shape could cause checks to be skipped. Custom verifiers are not necessarily affected.

## 3. GHSA-f69f-5fx9-w9r9 — FRI roll-in randomness and final degree check, High, CVSS 7.1

Two defects: low-degree polynomials rolled in without randomness, letting a malicious
prover cancel high-degree parts; and no final polynomial degree check. Fix commit
`e784f44`; the advisory's own "patched versions" field says None.

### Findings for 2 and 3, against `plonky3-zksha` at `458426d8`

The fork's `fri/src/verifier.rs` carries an explicit guard for each named defect:

| Defect | Guard present |
|---|---|
| vacuous instance, checks skipped | rejects `num_queries == 0` before any transcript work |
| opening-set count | `CommitPhaseOpeningsCountMismatch` |
| malformed arity | `checked_log_arity` → `InvalidLogArity` |
| per-round query count | `CommitPhaseQueryCountMismatch` |
| sibling value count | `SiblingValuesLengthMismatch` |
| final polynomial degree | `proof.final_poly.len() != params.final_poly_len()`, with test `final_poly_length_mismatch` |
| roll-in without randomness | `beta.exp_power_of_2(log_arity)` as the roll-in factor, commented as maintaining independence |

Verdict: **the named defects are guarded in code, with a test for the final-degree
check.**

Limit, stated plainly: this is source-level inspection. I did not execute the fork's
FRI test suite in this review, so the claim is that the guards are present and
tested in the repository, not that I observed them reject a malformed proof today.

## 4. The scanner gap, which outlives these three advisories

Two of these three advisories are commit-tracked. Dependabot matches crate versions,
so it cannot see them. A vendored fork is not a dependency at all, so nothing scans it.
Neither gap is closed by fixing these three.

The durable mitigation is a manual review cadence against the Plonky3 advisory feed,
recorded each time it runs, rather than a scanner configuration that will keep
reporting clean while a commit-tracked advisory sits unaddressed.

## 5. Related low advisory, for completeness

`GHSA-3g92-f9ch-qjcm` (`p3-symmetric`, sponge collision resistance across input
lengths) appears on three manifests in this organisation. It is not reachable in any
of them: `p3-symmetric` arrives only as a transitive dependency of `p3-baby-bear`, and
the crates in question take field arithmetic from Plonky3 and hash with `sha2`. See
`avx512-butterfly/docs/SUPPLY-CHAIN-REACHABILITY-2026-12-16.md` and
`agent-handoff/DECISIONS-2026-12-16.md` (`D-2026-12-16-01`).

---

## Correction and automated check (appended 2026-12-16T23:5xZ)

This page reviewed the advisories by hand and missed a match. `scripts/check_plonky3_advisories.py`
now performs the classification on every lock file and runs in CI.

**What the check found:** `crates/oracle-layer/Cargo.lock` carries `p3-symmetric 0.4.3`,
which is inside GHSA-3g92-f9ch-qjcm's affected range (<= 0.5.2). The hand review above
examined the avx512-butterfly locks and the evidence manifest, not oracle-layer.

**One statement above is too broad and is narrowed here.** `crates/oracle-layer/src/fri_protocol.rs`
names `DuplexChallenger` over `Poseidon2BabyBear`, so "no challenger or sponge is
reachable" does not hold for this repository. What holds is narrower: the advisory names
`PaddingFreeSponge` for variable-length inputs, and that type appears zero times in
oracle-layer. The verdict is therefore `not_reachable` on that specific ground, and it
asserts nothing about whether `DuplexChallenger` has an analogous length ambiguity. That
is an open question, not an answered one, and it is not covered by this advisory.

For GHSA-vj64-rjf3-w3v7 the clearance above is a **version** argument (0.4.3 is the
fixed 0.4.x release; 0.6.x is above the affected 0.5.x range), not a reachability
argument, because oracle-layer does name the challenger type.

The two FRI advisories and the vendored fork remain UNSCANNABLE by construction: they
carry no version range, and the fork is not a dependency. The script prints them as
UNSCANNABLE rather than folding them into a pass.
