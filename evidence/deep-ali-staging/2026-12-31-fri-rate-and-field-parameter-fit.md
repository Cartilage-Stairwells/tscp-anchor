# FRI rate and field-size parameter fit — 2026-12-31

## Source and scope

This note checks whether published FRI/DEEP-FRI soundness statements can be
instantiated directly for the verifier's source-defined field, domain, and
rate. It is a parameter-fit audit, not a claim that no applicable theorem
exists.

Source branch: staging/proving-system-completion-2026-12-31
Source commit: 8d232a5264172df61d7105e589155cf22e3d3db3

## Code-derived parameters

- BabyBear field order p = 2,013,265,921.
- p - 1 = 15 · 2^27.
- Maximum supported two-adic codeword domain N = 2^27 = 134,217,728.
- Full-identity profile sets degree bound D = H and domain N = 2H.
- Therefore the Reed–Solomon rate of each bounded FRI oracle is D/N = 1/2.
- The operator supplies TSCP_MAX_DOMAIN_SIZE; the maximum supported value is
  not evidence that production actually uses that value.
- No production value for TSCP_MAX_DOMAIN_SIZE or
  TSCP_DEEP_ALI_FRI_QUERIES was established in this review.

## 2018 FRI theorem fit

Ben-Sasson, Bentov, Horesh, and Riabzev, “Fast Reed-Solomon Interactive
Oracle Proofs of Proximity,” ICALP 2018, Theorem 2, states its displayed
main bound for binary additive RS codes of rate rho = 2^-R with R >= 2,
and gives a smooth multiplicative subgroup extension for those rates.
The displayed soundness lower bound includes a finite-field correction
3N/|F|.

The code uses a smooth multiplicative subgroup, but rate rho=1/2 is outside
the theorem's displayed R>=2 range. The paper remarks that arbitrary rates
can be handled through Ben-Sasson–Sudan 2008, Proposition 6.13, with a
different parameterization. That arbitrary-rate extension has not yet been
instantiated for this code's rate, field, and query profile.

The field-size correction at the maximum supported domain is

N/p = 2^27 / 2,013,265,921 ≈ 0.0666666666
3N/p ≈ 0.1999999999.

Thus the displayed Theorem 2 finite-field term would be about 0.2 at the
maximum domain, before considering the rate mismatch. This is not a useful
security bound at that size.

For comparison:
- The table's sufficient condition N/p < 0.001 permits at most N=2^20
  among power-of-two domains for this field.
- At N=2^20, 3N/p ≈ 0.001562.

These are parameter-fit calculations only. They do not assert that the
operator has selected either domain size.

## 2020 DEEP-FRI theorem fit

Ben-Sasson, Goldberg, Kopparty, and Saraf, “DEEP-FRI: Sampling Outside the
Box Improves Soundness,” ITCS 2020, Theorem 8, gives a soundness expression
in terms of the code distance parameter, list size L, field size, degree,
commit-phase error epsilon, and query repetitions. Example 9 chooses
n < sqrt(|F|) as a sufficient condition for its stated asymptotic
instantiation and derives a concrete list-size/error setting.

For BabyBear:

sqrt(p) ≈ 44,869.43.

The largest power-of-two domain satisfying N < sqrt(p) is 2^15 = 32,768.
The implementation's maximum supported domain 2^27 exceeds that threshold
by a factor of 4,096.

This does not invalidate Theorem 8 for every larger N: the general theorem
still has explicit list-size and epsilon parameters. It does mean Example
9's convenient instantiation cannot be applied uniformly across the
implementation's supported domain range. A concrete bound on L and the
commit-phase error terms is still required.

## Consequences for this verifier

1. The two FRI oracles have rate 1/2; do not import a rate-1/8 or rate-1/4
   soundness constant without a justified arbitrary-rate reduction.
2. The smooth multiplicative subgroup property matches the domain shape,
   but does not by itself resolve the rate or field-size conditions.
3. The code's query count is operator supplied and sampled with replacement.
   The actual value must be combined with the applicable per-query
   proximity bound.
4. The code's maximum supported domain is not a production configuration.
   The deployed domain cap and query count remain NOT_ESTABLISHED.
5. The DEEP-ALI multi-point quotient construction still needs a reduction
   showing a false statement creates a sufficient distance gap for at
   least one FRI oracle. The DEEP-FRI theorem cannot be assumed to match
   this construction without that mapping.
6. The Fiat–Shamir adaptation from public-coin IOP to the Poseidon2
   DuplexChallenger must be stated separately.

## Primary references

- Ben-Sasson, Bentov, Horesh, Riabzev, “Fast Reed-Solomon Interactive
  Oracle Proofs of Proximity,” ICALP 2018, DOI
  10.4230/LIPIcs.ICALP.2018.14. See Theorem 2 and Remarks 1.3–1.4.
- Ben-Sasson, Goldberg, Kopparty, Saraf, “DEEP-FRI: Sampling Outside the
  Box Improves Soundness,” ITCS 2020, DOI 10.4230/LIPIcs.ITCS.2020.5.
  See Theorem 8 and Example 9.
- Ben-Sasson and Sudan, 2008, Proposition 6.13, cited by the FRI paper for
  the arbitrary-rate extension. Its exact instantiation is still required.

**HOLD — SOUNDNESS OPEN.**

## Provenance

- Actor: ChatGPT engineering
- Platform: GitHub
- Account: Cartilage-Stairwells (linked GitHub seat)
- App-Seat: NOT_ESTABLISHED
- Conversation: NOT_ESTABLISHED
- Repository: Cartilage-Stairwells/tscp-anchor
- Branch: staging/proving-system-completion-2026-12-31
- Activity: append-only FRI parameter-fit audit
- Work status: parameter mismatch documented; no merge, PR, or promotion
- Evidence status: source-derived field/rate/domain values and published
  theorem conditions checked; production parameters remain NOT_ESTABLISHED
- Source commit: 8d232a5264172df61d7105e589155cf22e3d3db3
