# DEEP-ALI soundness contract and parameter-selection gate

Status: DESIGN CONTRACT — NOT FROZEN, NOT IMPLEMENTED, NOT A SOUNDNESS THEOREM
Date: 2026-12-18
Branch basis: `staging/deep-ali-fri-index-binding-2026-12-18`
Related blockers: #86 (degree bound), #87 (DEEP point source), #88 (proof-controlled FRI shape)
Related design: `docs/DEEP-ALI-EXPANDED-DOMAIN-TERMINAL-DEGREE-DESIGN.md`

## 1. Purpose and decision

This document converts the current architecture proposal into a parameter and proof-obligation contract. It is deliberately not a parameter freeze. The implementation must not select defaults for the unresolved items below.

**Decision:** no production v2 FRI/DEEP-ALI implementation, serialization change, or promotion until the protocol owner approves a complete parameter profile and a written soundness argument that instantiates the bounds in this document.

The present 2x expanded-domain / two-leaf terminal construction is a candidate geometry only. Passing formatting, lint, unit tests, Merkle checks, or receipt classification does not establish low-degree soundness.

## 2. Security objective and threat model

The verifier must reject, except with a stated total error probability, a proof that is not consistent with:

1. a committed trace represented by the specified degree-bounded column polynomials;
2. the specified DEEP evaluations and their transcript-derived or externally authenticated statement;
3. a combined quotient polynomial within its verifier-defined degree bound;
4. the exact FRI fold schedule, domain geometry, and authenticated terminal condition; and
5. the public statement and protocol version being verified.

The adversary controls all proof bytes, commitment roots, openings, claimed dimensions, claimed lengths, transported DEEP values, and any fields not independently derived or checked by the verifier. The adversary may choose malformed encodings and may attempt cross-statement or cross-version replay.

The protocol analysis must state whether the Fiat–Shamir model is the random-oracle model or another explicitly justified model, identify the hash/challenger assumptions, and include any grinding permitted to the prover. No security claim follows merely from deterministic transcript replay.

## 3. Algebraic statement to be enforced

Let the trace height be H, width be W, and let each column have a unique interpolant t_c(X) over the original trace domain, with

    degree(t_c) ≤ H − 1.

For DEEP point z_j, define

    q_j(X) = (t_(c_j)(X) − y_j) / (X − z_j).

If and only if y_j = t_(c_j)(z_j), the numerator vanishes at z_j, so q_j is a polynomial with

    degree(q_j) ≤ H − 2.

For transcript-derived coefficients alpha_j, define

    Q(X) = sum_(j=1)^m alpha_j q_j(X),
    degree(Q) ≤ H − 2.

The verifier's target degree bounds are protocol parameters derived from H, not prover-declared lengths. A claimed quotient length, commitment dimension, or root count is never authoritative.

The identity checked at a queried evaluation point x is

    Q(x) · product_(k=1)^m (x − z_k)
      = sum_(j=1)^m alpha_j · (t_(c_j)(x) − y_j)
          · product_(k≠j) (x − z_k).

The proof must explain why the selected y_j values are forced to be the evaluations of the committed trace polynomials, rather than merely values absorbed into the transcript. It must analyze both false y_j values and cancellation in the alpha-weighted identity. The degree proof for every trace column and the degree proof for Q are separate obligations.

Required sampling conditions, subject to the final field model:
- (z_j) are pairwise distinct;
- every (z_j) is outside the complete FRI/LDE evaluation domain used in the identity;
- (y_j) is fixed in the transcript before (alpha_j) is sampled;
- (alpha_j) is sampled from the specified nonzero challenge set;
- all challenge sampling uses a specified unbiased rejection sampler and canonical field encoding.

The exact distribution and failure probabilities must be included in the final theorem. Do not silently substitute prover-supplied points for verifier-derived challenges.

## 4. Field model: unresolved decision

The current prototype uses BabyBear arithmetic. Its two-adicity constrains available subgroup sizes; it does not, by itself, determine the protocol's total soundness.

The specification must choose and justify one of the following models (or define another complete model):

### F0 — Base-field protocol

- Trace coefficients, DEEP points, DEEP values, quotient evaluations, and FRI folding challenges all live in the base field F_p.
- The exact modulus p, generator convention, two-adicity, and supported domain sizes are protocol constants.
- The analysis must account separately for every challenge-sampling error and for rejection sampling outside the LDE domain. Additional FRI queries can reduce the proximity-testing error for a transcript whose challenges are already fixed; they do not reduce a bad-challenge event caused by a single DEEP point or fold challenge sampled from the base field.
- For a nonzero degree-d polynomial tested at a uniformly sampled point from an eligible set S, the elementary root bound is at most d/|S|. For a base-field DEEP point sampled outside D_N, the eligible set has size p−|D_N| (subject to the exact sampler), so the relevant term can be as large as d/(p−|D_N|), not simply 1/p. Fold-challenge degeneracy has its own theorem-dependent bound and must be stated separately.
- The fact that BabyBear is approximately 31 bits is a field-size fact, **not** a proof that total protocol security is capped at exactly 31 bits, nor a proof that a chosen query count reaches a target. However, a base-field challenge-space term can dominate the total error even when many FRI queries are used. The complete theorem determines the error.

### Fk — Extension-field challenge/evaluation protocol

- Specify the exact extension F_(p^k), irreducible polynomial/basis, canonical encoding, and all operations used.
- State separately which objects remain in F_p and which are in F_(p^k): DEEP points, y_j, alpha_j, quotient evaluations, FRI fold challenges, and terminal values.
- If z_j is outside the base field, then t_c(z_j), q_j(x), and generally Q(x) are extension-field elements even when x is in the base-field LDE domain. The commitment/MMCS, Merkle leaf encoding, wire format, and verifier arithmetic must support those extension elements. A base-field-only commitment cannot be assumed to commit them without a separately proved encoding construction.
- State whether FRI folding challenges are also extension-field challenges and prove that the fold/domain equations remain valid under the chosen mixed-field model.
- Include the cost and security effects of extension arithmetic and hashing.

**Prohibition:** do not describe extension-field DEEP sampling as an isolated security upgrade while leaving quotient values, commitments, encodings, and FRI arithmetic unspecified. The field model is end-to-end.

## 5. Evaluation domain and coset decision

The specification must define the original trace domain T_H, the FRI evaluation domain D_N, the generator, ordering, and fold map. The following are distinct designs:

### D0 — Unshifted subgroup

Candidate geometry:

    T_H = ⟨ω_N²⟩,
    D_N = ⟨ω_N⟩,    N = bH.

For b = 2, the original trace subgroup is embedded at even LDE indices. This permits the row mapping j ↦ 2j, provided the actual FFT output order is tested.

Consequences:
- For a DEEP quotient whose only denominator is X−z_j, sample each z_j outside the entire D_N. This prevents X−z_j from vanishing at any queried LDE point; an unshifted subgroup is sufficient for this operation.
- The trace rows and expanded LDE evaluations share the subgroup geometry.
- The evaluation domain is not disjoint from the original trace subgroup.
- If the protocol also divides by the trace vanishing polynomial Z_H(X) while evaluating on D_N, then points in T_H make that denominator zero. That operation requires a domain avoiding T_H (for example, a suitable shifted coset) or a reformulation that does not divide by Z_H on those points.

### Dγ — Shifted coset

Candidate geometry:

    D_N = γ · ⟨ω_N⟩.

For a coset disjoint from T_H, the specification must require and verify the exact condition on γ. For the subgroup embedding above, γ ∉ ⟨ω_N⟩ is sufficient to make the coset disjoint from that subgroup. It must also define how γ is selected, bound into the transcript, and checked.

Consequences:
- The simple even-index embedding of original trace rows is lost.
- If an independent H-row trace commitment or public trace is authoritative, the protocol needs an explicit consistency proof linking it to the shifted LDE commitment. A few random equality openings are not a substitute for a strong binding proof: a nonzero degree-<H difference can vanish at all but one of the H trace-domain points.
- Alternatively, the protocol may define the committed shifted LDE polynomial as authoritative and specify how all public inputs, trace semantics, and AIR/transition constraints are evaluated against it. That is a protocol-level semantic choice, not an implementation detail.
- The fold map must be specified on the coset. Since (-1) is in an even-order multiplicative subgroup, the intended pair remains (x,-x), but the successive squared cosets and terminal points must be derived explicitly.

**Denominator inventory required before this decision:** list every polynomial denominator used by DEEP composition, AIR/constraint quotient construction, and verifier evaluation; state the exact domain on which it is evaluated and prove nonvanishing there. In particular, X−z_j only requires z_j∉D_N. A denominator Z_H(X)=∏_{h∈T_H}(X−h) evaluated on D_N requires D_N∩T_H=∅, unless the construction avoids evaluating at its roots by another proved method.

**Decision required:** choose D0 or Dγ only after that inventory. A coset shift is not required merely because the DEEP quotient contains X−z_j; it may be required by a separate division by Z_H(X). “Coset shifts are conventional” is not a proof; “no shift is automatically unsound” is also not a proof. The relevant question is which binding and algebraic properties this protocol needs.

## 6. Blowup, degree bounds, and terminal layer

The current candidate is b = 2, N = 2H, with r = log₂H binary folds and a two-element terminal domain.

For the unshifted candidate, H must fit the supported domain capacity for N = 2H. BabyBear two-adicity 27 therefore implies H ≤ 2²⁶ for this particular 2x construction. This is a capacity constraint, not a security estimate.

For a polynomial degree bound d, each binary fold must satisfy the stated degree recurrence (including the exact convention for odd degree and the fold challenge). Under the candidate recurrence

    d_(k+1) ≤ floor(d_k / 2),

after r = log₂H folds:
- trace bound d ≤ H − 1 yields residual degree at most zero;
- quotient bound d ≤ H − 2 yields residual degree at most zero.

The terminal proof must authenticate both leaves of each final two-leaf tree, require indices exactly 0 and 1, and require equality of the two values for every trace column and for Q. Each query's final folded opening must authenticate at index i mod 2 and equal the corresponding terminal value.

This argument is only valid if the fold implementation, evaluation-domain map, and terminal representation implement the stated recurrence exactly. A one-value terminal layer cannot enforce this two-point equality condition.

## 7. FRI rate and query-count selection

No production query count is selected in this document. No numeric query-count estimate is accepted without instantiating a named, applicable FRI/DEEP-FRI soundness theorem.

The parameter profile must specify:
- blowup/rate and exact evaluation-domain size;
- degree bound and proximity/distance notion used by the theorem;
- field or extension field for polynomial values and fold challenges;
- number of folds and terminal polynomial degree/size;
- number of independent query indices and whether sampling is with or without replacement;
- whether trace columns are tested separately, by a vector-valued theorem, or by a randomized linear combination;
- the number of columns W and how its effect is included;
- DEEP composition and point-sampling error;
- commitment/Merkle binding error;
- Fiat–Shamir/PRF or random-oracle assumptions;
- prover grinding/work factor and any challenge bias;
- all union-bound or composition terms.

For the conservative per-column path, either:
1. cite and prove applicability of a vector-valued FRI theorem for the exact matrix-fold protocol; or
2. derive a per-column error bound and apply a valid union bound over W columns.

The fact that all columns share query indices and fold challenges creates correlation; do not multiply per-column success probabilities as if independent. A union bound does not require independence, but each per-column bound must still apply under the shared transcript.

A generic expression such as (1 − δ)^q may be used only after defining a per-query rejection probability δ, proving the relevant conditional independence or applying the appropriate adaptive-query theorem, and accounting for the proximity gap. It must not be used as a substitute for the actual FRI theorem.

The final parameter choice must solve the instantiated inequality

    ε_total ≤ ε_trace-FRI
             + ε_quotient-FRI
             + ε_DEEP
             + ε_commit
             + ε_FS
             + ε_grind
             + ε_other,

or a tighter proven composition theorem. Every term must be defined, bounded, and justified. Terms may be combined only where the theorem explicitly permits it. The target lambda-bit security requirement must be stated, and the selected parameters must establish ε_total ≤ 2^(−lambda).

**No numerical query count is approved** until this calculation is complete. In particular, neither “a few dozen queries” nor “200–300 queries” is a defensible protocol parameter absent the theorem and its inputs.


## 8. Transcript and statement-binding contract

The final transcript must use canonical encoding and explicit domain-separation labels. At minimum it must bind, in a frozen order:

1. protocol identifier and version;
2. field/extension identifier, basis, and commitment/hash configuration;
3. public statement and any external trace commitment;
4. (H,W,N,b), trace and quotient degree bounds, and exact domain generator/order/shift;
5. fold factor, number of folds, terminal size, and verifier-owned query count;
6. grinding parameters and sampler identifiers;
7. authoritative trace-LDE root;
8. DEEP point/query statement, sampled points and column selectors;
9. every supplied (y_j), before sampling any (alpha_j);
10. all (alpha_j), with the specified nonzero distribution;
11. quotient-FRI initial root;
12. both current roots before each shared fold challenge beta_k;
13. both next roots before the next fold challenge;
14. both final roots before pair-index sampling;
15. all other public inputs needed to prevent cross-statement replay.

If DEEP points are Fiat–Shamir challenges, the verifier derives them after the authoritative trace root and rejects proof-supplied substitutes. If they are externally fixed statement inputs, the verifier receives the expected statement through a trusted API boundary and compares every transported point/selector against it. A proof cannot define its own statement.

The transcript must state whether trace and quotient chains share each beta_k and query schedule. If they do, both current roots must be absorbed before beta_k, and both next roots before beta_(k+1). The query schedule is sampled only after all roots that it is intended to query have been bound.

## 9. Commitment and data-availability contract

The spec must identify exactly what each root commits to:
- initial trace-LDE matrix dimensions, row order, column order, and field encoding;
- each folded trace matrix dimensions and row order;
- initial quotient vector and each folded quotient vector;
- final two-leaf trees;
- any separate original trace commitment and its consistency proof.

A Merkle opening proves membership in the committed tree under the hash assumptions; it does not prove low degree, semantic correctness, or equality to another commitment. A successful MMCS API call does not establish polynomial consistency between independently committed matrices.

The initial trace root must be the same root from which the verifier obtains the trace values used in the DEEP identity and the trace FRI chain. If an external/original trace root is also authoritative, the relation between roots must be explicitly proved and analyzed. Do not claim equality from sampled row checks without stating the resulting mismatch probability and adversarial model.

## 10. Query and proof-shape validation

All proof-shape constraints are verifier-owned and checked before indexing, allocation based on attacker sizes, or transcript-dependent loops.

The verifier must reject:
- unsupported or non-power-of-two (H,N);
- inconsistent (N,b,H), degree bounds, or domain identifiers;
- wrong trace matrix width/height or quotient vector length;
- any root count other than the exact number implied by verifier parameters and terminal size;
- any per-query round count inconsistent with the exact fold schedule;
- query count different from the configured count;
- out-of-range, duplicate, biased, or incorrectly encoded indices where the protocol forbids them;
- incorrect pair positions i and i + N/2 at the first layer;
- incorrect folded positions at every subsequent layer;
- terminal opening indices other than 0 and 1;
- terminal values that are unequal when the residual degree bound is zero;
- openings whose leaf index, dimensions, or path do not match the expected position and root.

Malformed proofs must return a structured rejection, never panic. Proof-provided values may be checked against verifier-derived expectations but may not set those expectations.

The new protocol must use versioned proof structs and a versioned wire format. Do not change the semantics of the legacy shared `FriProof`, `FriCommitment`, `fri_prove`, or `fri_verify` API in place. Existing callers, including the verifier bridge and golden vectors, must remain compatible unless a separately reviewed migration is approved.

## 11. Required soundness argument

Before implementation freeze, the protocol author must provide a proof or a complete theorem instantiation that covers, in order:

1. **Statement binding:** the verifier's public statement and all externally fixed inputs are authenticated and cannot be chosen by the proof.
2. **Trace commitment binding:** the initial trace root binds the matrix and its exact dimensions/field representation.
3. **Trace low-degree test:** every trace column is within degree (H-1), with the exact vector/matrix FRI theorem and width treatment.
4. **DEEP challenge quality:** points are sampled from the stated distribution outside the full LDE domain; collision/rejection probabilities are bounded.
5. **False-evaluation detection:** incorrect (y_j) values cannot be hidden by the combined identity except with the explicitly bounded alpha/point/query error.
6. **Quotient degree test:** the committed (Q) is within degree (H-2), with the exact FRI theorem and terminal condition.
7. **Identity soundness:** the sampled identity checks imply the intended polynomial identity under the degree and challenge assumptions.
8. **Commitment soundness:** Merkle/MMCS binding and encoding assumptions are included.
9. **Fiat–Shamir soundness:** adaptive transcript behavior, domain separation, challenge bias, and grinding are accounted for.
10. **Composition:** all error terms are combined into the stated total error without assuming independence where none is proved.

A source audit, algebraic degree observation, successful test run, or cited theorem that does not match the actual protocol is not a substitute for this argument.

## 12. Mandatory adversarial tests

The test plan must include, at minimum:

- arbitrary vectors that are fold-consistent but outside the claimed degree bound;
- valid degree-((H-1)) trace columns and degree-((H-2)) quotients;
- degree exactly H trace columns and degree exactly (H-1) quotients;
- altered (y_j), repeated (z_j), (z_j) on the full LDE domain, and zero (alpha_j);
- adversarial alpha-cancellation fixtures;
- altered trace root, quotient root, terminal roots, terminal values, and terminal indices;
- wrong pair positions at each round and leaf-index substitution;
- wrong domain shift, generator, ordering, and FFT row mapping;
- cross-statement and cross-version replay;
- truncated/excessive root chains, malformed matrix dimensions, and extreme attacker-controlled lengths;
- sampler edge cases, rejection loops, and canonical encoding aliases;
- extension-field serialization/arithmetic tests if Fk is selected;
- regression tests proving legacy FRI callers and serialized golden vectors are unchanged.

Tests support the argument; they do not replace it.

## 13. Parameter decision record — all unresolved

| Parameter / decision | Current candidate or known constraint | Status |
|---|---|---|
| Base field | BabyBear arithmetic in current prototype | Known implementation context; exact profile not frozen |
| Extension degree / basis | None selected | OPEN |
| DEEP point field | Base vs extension unresolved | OPEN |
| FRI fold challenge field | Base vs extension unresolved | OPEN |
| Evaluation domain | Unshifted subgroup candidate | OPEN |
| Coset offset gamma | No value or derivation selected | OPEN |
| Blowup (b) | 2x candidate only | OPEN |
| Trace degree | (H-1) | Algebraic target; verify semantic binding |
| Quotient degree | (H-2) | Algebraic target conditional on correct (y_j) |
| Terminal size | 2 candidate | OPEN pending fold theorem and domain |
| Query count | No value selected | OPEN |
| Target security lambda | Not supplied/frozen | OPEN |
| Grinding | No work factor selected | OPEN |
| Column strategy | Per-column baseline candidate | OPEN pending theorem and width cost |
| Transcript/challenger | Unified schedule described, not frozen | OPEN |
| Wire format | New version required | OPEN |
| Soundness theorem | Not written/instantiated | OPEN |

## 14. Freeze gate

The protocol is not ready for production implementation until all of the following are attached to one reviewed version:

- [ ] Exact field and extension model, including encodings and commitment support.
- [ ] Exact trace and LDE domains, generator, shift/coset, and row-order mapping.
- [ ] Exact blowup, degree bounds, fold schedule, and terminal condition.
- [ ] Exact DEEP point and coefficient distributions, including rejection sampling.
- [ ] Exact transcript order, domain-separation labels, and public statement binding.
- [ ] Exact query count and grinding profile derived from an applicable theorem.
- [ ] Complete total soundness calculation meeting the stated lambda-bit target.
- [ ] Complete commitment/trace consistency argument.
- [ ] Versioned proof/wire schema and legacy compatibility plan.
- [ ] Adversarial test matrix and independent review of the proof argument.

Until then:
- PRs #89–#92 remain review artifacts, not a production protocol.
- No merge, promotion, release, or claim of DEEP-ALI soundness is authorized by this document.
- CI success is reported only as software-quality evidence for the tested revision.
- Receipt classification is reported separately from cryptographic validation.
