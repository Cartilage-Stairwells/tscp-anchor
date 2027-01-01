# DEEP-ALI polynomial reduction lemma — 2026-12-31

## Source and scope

Derived from the full-identity verifier on staging source commit
8d232a5264172df61d7105e589155cf22e3d3db3.

This is a conditional algebraic lemma for the exact-polynomial case. It is
not the missing FRI proximity theorem and does not close overall soundness.

## Definitions

Let m be the number of selected columns and distinct DEEP points. Let
t_i(X) be the polynomial represented by column i, let v_i be its
claimed DEEP evaluation, and let each alpha_i be nonzero. Define

Z(X) = Π_i (X - z_i)
Z_i(X) = Π_{j ≠ i} (X - z_j)
Q(X) = Σ_i alpha_i · (t_i(X) - v_i)/(X - z_i)

The verifier checks the polynomial identity at sampled domain points:

R(X) = Q(X) Z(X) - Σ_i alpha_i (t_i(X) - v_i) Z_i(X) = 0.

## Lemma 1 — a wrong DEEP value makes the residual nonzero

Assume the z_i are pairwise distinct. For any k,

R(z_k) = -alpha_k · (t_k(z_k) - v_k) · Π_{j ≠ k}(z_k - z_j).

All terms with i ≠ k vanish because Z_i contains (X-z_k), and the QZ
term vanishes because Z contains (X-z_k).

Therefore, if any v_k differs from t_k(z_k), then R(z_k) is nonzero because:
- alpha_k is nonzero;
- z_k differs from every other z_j;
- t_k(z_k)-v_k is nonzero.

So R is not the zero polynomial. This conclusion does not depend on
random-linear-combination cancellation.

## Lemma 2 — residual degree

Assume every t_i has degree less than H and Q has degree less than D.
Then

- deg(QZ) ≤ D-1+m;
- deg((t_i-v_i)Z_i) ≤ H-1+(m-1)=H+m-2.

Hence

deg R ≤ max(D-1+m, H+m-2).

For the admitted profile D=H, this is H+m-1. With N=2H, the source's
admission condition N > H+m-1 ensures that a nonzero R cannot vanish on
the entire query domain.

Under Q independent uniform query indices with replacement, the probability
that every sampled point is a root of a fixed nonzero R is at most

((H+m-1)/(2H))^Q.

This bound assumes the polynomial hypotheses exactly. It does not include
FRI proximity error or Fiat–Shamir error.

## Lemma 3 — cancellation bound for an exact polynomial combination

Let t_i be fixed polynomials and suppose at least one has degree at least H.
Let k be the largest degree among them, and let c_i be the coefficient of
X^k in t_i. At least one c_j is nonzero.

The implementation samples alpha_i independently and uniformly from F*
after all v_i are absorbed. Condition on every alpha_i except alpha_j.
There is at most one value of alpha_j in F* satisfying

Σ_i alpha_i c_i = 0.

Therefore

Pr[deg(Σ_i alpha_i t_i) < k] ≤ 1/(|F|-1).

For BabyBear, |F|=2,013,265,921. This is the exact-polynomial cancellation
term for one fixed nonzero leading-coefficient vector. It is not a bound on
the distance of an arbitrary evaluation vector from the Reed–Solomon code.

## What these lemmas do not prove

The two FRI verifiers prove proximity of committed evaluation vectors to
their verifier-defined Reed–Solomon codes. They do not exhaustively prove
that every initial vector is exactly a codeword. To finish the reduction, a
separate theorem must show that a false full-identity statement forces the
trace-combination oracle or combined-quotient oracle to be sufficiently far
from its code, after accounting for:
- the multi-point DEEP evaluation list;
- the shared alpha vector;
- the exact challenge order and adaptive prover choices;
- the finite-field/list-size terms;
- the two FRI proximity errors and their composition.

The source admission condition only establishes a nontrivial algebraic root
bound. It does not enforce a target number of soundness bits. The operator
values for TSCP_DEEP_ALI_FRI_QUERIES and TSCP_REQUIRED_IDENTITY_COLUMNS
remain unestablished.

**HOLD — SOUNDNESS OPEN.**

## Provenance

- Actor: ChatGPT engineering
- Platform: GitHub
- Account: Cartilage-Stairwells (linked GitHub seat)
- App-Seat: NOT_ESTABLISHED
- Conversation: NOT_ESTABLISHED
- Repository: Cartilage-Stairwells/tscp-anchor
- Branch: staging/proving-system-completion-2026-12-31
- Activity: append-only conditional algebraic lemma
- Work status: derivation recorded; no merge, PR, or promotion
- Evidence status: source-derived algebraic statements; proximity theorem open
- Source commit: 8d232a5264172df61d7105e589155cf22e3d3db3
