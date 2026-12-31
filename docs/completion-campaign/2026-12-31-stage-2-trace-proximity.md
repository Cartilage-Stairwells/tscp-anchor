# Stage 2 — Full identity trace proximity and root-bound profile

Date: 2026-12-31  
Branch: \`staging/proving-system-completion-2026-12-31\`  
Status: SOURCE IMPLEMENTATION STAGED; EXACT-HEAD CI PENDING; SOUNDNESS NOT ESTABLISHED

## Why this change was necessary

The previous bounded full-identity route authenticated sampled trace rows and checked the DEEP identity at sampled FRI indices, but it did not establish that the selected committed trace columns were close to the required degree-<H Reed–Solomon code. The conditional polynomial root bound therefore had an unproved premise.

The new bounded identity profile adds a trace-proximity phase. This is intended to close that missing premise, not to claim exact polynomial membership or complete soundness.

## Implemented source changes

### 1. Canonical full-identity profile

The full identity admission path now requires:

- H is a supported power of two and H >= 2.
- D = 2^k equals H.
- The combined quotient coefficient length is at most H - 1.
- N = 2H, giving rate 1/2 for both the trace-combination and quotient FRI instances.
- The number m of DEEP points is positive and satisfies the exact root-bound condition:
  \`N > max(D - 1 + m, H + m - 2)\`.
- Selected identity columns are distinct; DEEP points are distinct and verifier-derived.

With D=H and N=2H, the root-bound condition reduces to m <= H. This is only a nontriviality gate; it is not a production security recommendation.

The profile gate is called at server startup, before bounded identity request processing, and again in the bounded prover/verifier. The prover checks the conservative H-1 quotient envelope before trace extension/commitment allocation, then checks the actual combined quotient length.

The codeword-domain helper and bounded wire admission reject unsupported blowup-2 exponents. The maximum supported codeword subgroup is 2^27, so H is at most 2^26 in this full identity profile.

### 2. Trace-combination FRI proof

After the trace matrix commitment is observed and the verifier-derived DEEP points/evaluations are processed, the transcript samples independent nonzero alpha weights.

The prover forms:

\[
C(x)=\sum_{j=1}^{m}\alpha_j T_j(x)
\]

over the committed codeword domain, using the same alpha weights as the DEEP quotient. It then:

1. Domain-separates the trace-combination FRI phase with the \`TRCO\` tag.
2. Commits a bounded FRI proof for C with degree bound H.
3. Samples the FRI query indices with replacement.
4. Supplies one authenticated trace-row opening for each sampled full-domain index.
5. Proceeds to the quotient FRI proof only after the trace-combination FRI phase.

The verifier replays the same transcript order, verifies the trace-combination FRI proof, authenticates each row opening against the original trace commitment, and compares the round-zero scalar FRI opening at the sampled full index (x or -x, as appropriate) with the alpha-weighted selected values from that row.

This binds the scalar FRI oracle to the committed trace matrix at the sampled indices. It is a proximity test; it does not prove exact equality at every codeword position.

### 3. Versioned transport and transcript

The bounded full-identity wire profile is now version 2:

- \`profile_version = 2\` is required.
- The transcript profile version is 2 for bounded full identity; the legacy unbounded profile remains version 1.
- The trace-combination FRI phase is domain-separated and occurs before quotient FRI.
- The wire payload carries the nested bounded trace-combination FRI proof and its trace-root openings.
- Decoder checks cover the nested profile, domain, terminal layer, query count, row width, Merkle path depth, canonical field residues, and opening-index alignment.

The old unbounded identity transport is not used by the two HTTP verification handlers. The full-identity HTTP route uses the bounded version-2 codec.

## Mathematical basis and limits

Reference: Ben-Sasson et al., *DEEP-FRI: Sampling Outside the Box Improves Soundness*, ECCC TR19-044:
https://eccc.weizmann.ac.il/report/2019/044/download/

### Random linear-combination distance preservation

Lemma 3.1 (one-and-a-half Johnson distance preservation) states that for a linear code V of relative distance lambda, if u* is farther than delta + epsilon from V and delta < 1 - (1 - lambda + epsilon)^(1/3), then for any u, at most 2/epsilon^2 field elements x make u* + x u closer than delta to V.

For the selected trace columns, condition on all alpha weights except the coefficient of one far column. Dividing the random linear combination by that nonzero coefficient gives the form u* + x u. Since the coefficient is sampled uniformly from the nonzero field elements, its inverse is also uniform over F*; the lemma's bad-coefficient count therefore gives a failure bound no greater than 2/(epsilon^2 (|F|-1)) for this conditioning.

For the Reed–Solomon code here, N=2H and degree bound H, so rate rho=1/2 and relative distance lambda=1/2. This is the basis for reducing the selected-column proximity obligation to one random linear-combination FRI proof.

Repeated selected columns are rejected so that each alpha coefficient corresponds to a distinct selected trace column.

### FRI theorem fit

The same paper's Theorem 5.1 and Remark 5.2 give a standard FRI soundness bound and improve the distance-preservation exponent from 1/4 to 1/3. At rate rho=1/2, the asymptotic distance threshold in that bound is approximately:

\[
1-\rho^{1/3}=1-2^{-1/3}\approx 0.2063
\]

before theorem slack terms.

The code uses a multiplicative two-adic subgroup, binary folding, a terminal polynomial, and repeated query indices sampled with replacement. This is a plausible match to the standard FRI query model. The exact theorem-to-implementation mapping, field/challenger assumptions, terminal schedule, and constants still require independent review. Do not substitute the DEEP-FRI Theorem 5.5 or DEEP-ALI Theorem 6.2 as a direct proof for this custom implementation: this code is not a line-for-line implementation of Protocol 6.4.

### Candidate composition to adjudicate

Let:

- delta_T bound the distance of each selected trace column from its degree-<H code.
- delta_C be the distance threshold obtained for the random alpha combination through Lemma 3.1.
- delta_link be the allowed distance between the committed alpha combination and the scalar FRI oracle.
- delta_Q bound the distance of the quotient FRI oracle from its degree-<H code.
- d_F = max(D - 1 + m, H + m - 2).
- q be the verifier-owned query count.

A candidate trace-proximity error has the shape:

\[
\epsilon_{\mathrm{trace}} \le
\frac{2}{\epsilon^2(|F|-1)}
+\epsilon_{\mathrm{FRI}}(\delta_C-\delta_{\mathrm{link}},q)
+(1-\delta_{\mathrm{link}})^q
\]

where epsilon_FRI includes the relevant FRI commit/query error at rate 1/2. This expression is a composition target, not yet a fully adjudicated theorem.

Conditioned on trace and quotient proximity, a sampled identity index can pass either because it hits a proximity-error position or because the nonzero identity polynomial F has a root there. A conservative per-index bound has the shape:

\[
\delta_Q + m\delta_T + d_F/N
\]

and q independent full-domain identity indices sampled with replacement give the corresponding qth-power term. The quotient FRI query indices are also the identity-check indices; the antipodal fold opening is not a second identity sample.

A full theorem must compose the trace-combination FRI/link error, quotient FRI error, proximity-error terms, polynomial root-bound term, Fiat–Shamir/random-oracle assumptions, and Merkle binding. Numerical parameter selection remains open.

## Resource and profile implications

- \`TSCP_DEEP_ALI_FRI_QUERIES\` remains verifier-owned and has no default.
- The same count currently governs the trace-combination FRI proof, quotient FRI proof, and identity checks.
- Both FRI query phases sample with replacement; duplicate query indices are permitted.
- Fixture value 4 is not a production recommendation.
- The new trace-combination phase adds one FRI proof and one additional set of full trace-row openings, increasing proof size and verifier work.
- The profile value and production query count remain UNFROZEN.

## Evidence status

- Source changes are committed to the isolated staging branch.
- The first exact-source CI attempt stopped at \`cargo fmt --all -- --check\`; it did not reach compilation or workspace tests.
- Formatting corrections have since been committed. The latest Rust and DEEP-ALI staging runs are pending readback.
- No local build/test reproduction is claimed.
- No independent cryptographic review or independent second-seat reproduction is claimed.
- Condition D remains OPEN.
- HOLD — SOUNDNESS OPEN.
