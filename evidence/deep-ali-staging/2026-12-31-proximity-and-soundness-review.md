# DEEP-ALI proximity and soundness review — 2026-12-31

## Scope and source

This is a source-level formal-methods review of the bounded FRI and full
identity construction on branch
`staging/proving-system-completion-2026-12-31`, source commit
`918cb48c6cf271673220272020dc9226d7a5b4a4`.

It records a theorem-mapping obligation, not a soundness finding of failure.
No theorem closure, merge, or promotion is claimed.

## New negative-control test

Source:
`crates/oracle-layer/src/fri_query.rs`,
test `bounded_fri_is_a_proximity_check_not_exact_membership`.

The test constructs a word of length N=32 by taking the constant codeword
and changing one coordinate. For RS[N=32, D=16], this word is not a codeword:
the Reed–Solomon minimum distance is N-D+1=17, while the perturbation has
Hamming weight 1.

The malicious proof commits that altered initial layer, then commits the
unmodified constant fold chain. A query path checks the pair
`{index mod (N/2), index mod (N/2) + N/2}`. The verifier accepts when all
sampled paths miss the altered pair and rejects when a sampled path includes
it. For Q=8 independent uniform queries with replacement, the miss
probability in this construction is exactly

`(1 - 2/N)^Q = (15/16)^8 ≈ 0.5962848`.

This is the expected proximity semantics of FRI, not a defect in the
implementation: the verifier is not exhaustively checking every fold edge.
It demonstrates why terminal coefficient/root binding and the dense
degree-D regression examples must not be described as deterministic
membership tests for every possible initial evaluation vector.

Execution evidence: the test appears as `... ok` in the workspace test log
for DEEP-ALI Staging Verification run 52963852159, job 163983006858, on the
source commit above. That workflow's formatting, Clippy, and workspace test
steps completed successfully.

## Identity residual and root-bound term

The full identity verifier checks the relation

`Q(x) · Z(x) = Σ_i α_i (t_i(x) - v_i) · Z_i(x)`

where `Z(x)=Π_i(x-z_i)` and `Z_i(x)=Π_{j≠i}(x-z_j)`.

If each `t_i` is an actual polynomial of degree less than H and `Q` is an
actual polynomial of degree less than D, then the residual polynomial

`R(x)=Q(x)Z(x)-Σ_i α_i(t_i(x)-v_i)Z_i(x)`

has degree at most

`max(D - 1 + m, H + m - 2)`,

where m is the number of distinct DEEP points/selected identity columns.
The implementation's admitted full-identity profile sets D=H, so this
simplifies to H+m-1. The verifier requires N > H+m-1. Since the codeword
domain is N=2H, the arithmetic admission permits m as large as H.

For Q independently sampled query indices with replacement, if R is
nonzero and the polynomial assumptions above hold exactly, the algebraic
root-bound contribution is at most

`((H + m - 1) / (2H))^Q`.

This is only the exact-polynomial root-bound term. It is **not** the total
soundness error: the committed trace-combination and quotient words are
checked by FRI proximity proofs, not exhaustive coefficient reconstruction
of their initial layers. Their proximity errors and the reduction connecting
those errors to a false identity must be included.

Illustrative admitted shape: H=D=8, m=2, N=16 gives residual degree at most
9 and root fraction 9/16. With Q=4, the exact-polynomial root term is
`(9/16)^4 ≈ 0.1001129`. This is a small unit-test profile, not a production
security parameter.

## The missing theorem bridge

The source has two bounded FRI checks:
1. a random nonzero linear combination of the selected trace columns,
   committed after the trace root and after the DEEP values/alpha schedule;
2. the combined DEEP quotient, also committed after alpha.

The proof obligation is to show that every false full-identity statement
causes, except with a quantified challenge-cancellation probability, at
least one of these two initial words to be sufficiently far from its
verifier-defined Reed–Solomon code. Only then can the corresponding FRI
proximity soundness theorem be applied. The exact-polynomial root bound
cannot simply be applied to arbitrary committed evaluation vectors.

The required reduction must explicitly handle:
- a trace column or quotient oracle that is close to, but not exactly, a
  low-degree codeword;
- the random linear combination alpha, which the code samples from
  the nonzero field elements F* (not all of F), so cancellation bounds must
  use the actual distribution;
- multiple distinct DEEP points z_i sampled outside the full codeword domain;
- the relation between the trace-combination oracle, the combined quotient
  oracle, and the verifier's sampled row openings;
- the fact that FRI query indices are sampled independently with replacement;
- the total union/composition of the trace FRI, quotient FRI, identity root,
  random-combination, transcript, and commitment-binding error terms.

## Literature mapping — not yet established

The following primary results are relevant, but this implementation has not
yet been shown to be a literal instantiation of either theorem.

1. Ben-Sasson, Bentov, Horesh, Riabzev, *Fast Reed-Solomon Interactive
   Oracle Proofs of Proximity*, ICALP 2018,
   DOI: 10.4230/LIPIcs.ICALP.2018.14.
   The paper defines the RS proximity problem in terms of distance from the
   code, and its FRI construction is an IOPP. Its smooth multiplicative
   subgroup discussion and arbitrary-rate generalization must be mapped to
   this implementation's rate 1/2 and BabyBear field before using a concrete
   bound.

2. Ben-Sasson, Goldberg, Kopparty, Saraf, *DEEP-FRI: Sampling Outside the
   Box Improves Soundness*, ITCS 2020,
   DOI: 10.4230/LIPIcs.ITCS.2020.5.
   Theorem 8 gives a DEEP-FRI error bound in terms of the list size, field
   size, degree, commit-phase error, and query repetitions. Example 9 uses
   the sufficient condition n < sqrt(|F|). The repository supports domains
   up to 2^27, whereas sqrt(2013265921) is about 44,869; therefore that
   convenient example is not a blanket instantiation for the full supported
   domain range. The general theorem still requires a concrete list-size and
   epsilon calculation.

3. The same paper's Theorem 15 gives a DEEP-ALI soundness bound of the form
   epsilon + epsilon' + 2 L^2 (d·d_C + deg(Q_lcm)) / |F| under its stated
   APR relation, list-size, and RPT assumptions. Its Protocol 17 samples
   alpha, commits g_alpha, then samples z and verifies two quotient oracles.
   This code instead commits the trace, samples multiple z_i and their
   claimed evaluations, samples alpha, then commits a trace-combination FRI
   proof and a combined-quotient FRI proof. A reduction from this exact
   challenge order and oracle construction to Theorem 15 (or a separate
   theorem) is still required; the theorem must not be cited as if the
   protocol text matched verbatim.

## Parameter and transcript facts from source

- Field: BabyBear, with p=2,013,265,921 and p-1=2^27·15.
- Maximum supported two-adic codeword domain: 2^27.
- Full identity profile: D=H; quotient length at most H-1; codeword domain
  N=2H; root-bound admission uses m distinct DEEP points.
- FRI query indices are rejection-sampled uniformly over the power-of-two
  domain, independently with replacement.
- The alpha sampler rejects zero, so alpha_i are drawn from F*.
- Operator-supplied values are mandatory, not defaulted in source:
  `TSCP_DEEP_ALI_FRI_QUERIES`, `TSCP_MAX_DOMAIN_SIZE`,
  `TSCP_MAX_TERMINAL_LAYER`, `TSCP_TRACE_HEIGHT`,
  `TSCP_QUOTIENT_LEN`, `TSCP_LOG_DEGREE_BOUND`,
  `TSCP_MAX_TRACE_WIDTH`, `TSCP_REQUIRED_IDENTITY_COLUMNS`,
  and `TSCP_MAX_REQUEST_BYTES`.
- No production values for those variables were established by this review.
- The IOP literature uses interactive/public randomness. The production
  transcript uses the Poseidon2 DuplexChallenger; the Fiat–Shamir/random-oracle
  adaptation and the required hash/challenger assumptions must be stated in
  the final theorem.

## Required next proof artifacts

1. State the exact language/relation being proved by the full identity route.
2. Prove a worst-case-to-average-case lemma for the code's actual affine
   family and alpha distribution, with multiple z_i.
3. Prove a distance gap for at least one of the two committed FRI oracles
   whenever the statement is false.
4. Instantiate the correct smooth multiplicative RS proximity theorem at
   rate 1/2 over BabyBear, including finite-field/list-size terms.
5. Calculate the complete numeric soundness error from actual operator
   values, including with-replacement query sampling and the Fiat–Shamir
   model.
6. Obtain independent review of the theorem and its correspondence to code.

Until these obligations are complete:
**HOLD — SOUNDNESS OPEN.**

## Provenance

- Actor: ChatGPT engineering
- Platform: GitHub
- Account: Cartilage-Stairwells (linked GitHub seat)
- App-Seat: NOT_ESTABLISHED
- Conversation: NOT_ESTABLISHED
- Repository: Cartilage-Stairwells/tscp-anchor
- Branch: `staging/proving-system-completion-2026-12-31`
- Activity: append-only formal-methods/soundness review
- Work status: analysis recorded; no merge, PR, or promotion
- Evidence status: source-derived equations and CI test execution verified;
  theorem mapping and production parameter instantiation remain open
- Source commit: `918cb48c6cf271673220272020dc9226d7a5b4a4`
