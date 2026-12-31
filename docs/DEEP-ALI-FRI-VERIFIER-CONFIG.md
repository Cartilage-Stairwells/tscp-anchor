# DEEP-ALI FRI verifier query-count configuration

Status: IMPLEMENTED AS AN OPERATOR-INJECTED VERIFIER REQUIREMENT; protocol-profile value NOT YET FROZEN.

The two DEEP-ALI HTTP verification routes require the verifier operator to set:

```text
TSCP_DEEP_ALI_FRI_QUERIES=<positive integer>
```

There is deliberately no default. The server refuses to start if the variable is absent, unparsable, or zero. The value is converted to `NonZeroUsize` once at startup and held in `AppState`; request data cannot change it.

The current transcript profile encodes this count as one BabyBear field element. Startup therefore also rejects values greater than or equal to the BabyBear field order. This is an encoding ceiling, **not** a requirement for distinct query indices: the protocol samples independently with replacement. It is also not a practical resource cap; the operator must choose a query count appropriate to the service's resource budget. The profile and production query count remain unfrozen.

Both `/verify/deep-ali` and `/verify/deep-ali/full` pass this verifier-owned value into their wire decoders and verification functions. The proof's `num_queries` field is checked for exact equality. The decoder also requires exact cardinality for the FRI query-index and query-proof arrays, and for the fully bound path's quotient-identity and trace-combination opening arrays. The identity metadata arrays (DEEP points, columns, and DEEP evaluations) must agree with each other.

The value in `FriParameters.num_queries` in `main.rs` is not used: that PCS is currently constructed and discarded, and it is not the DEEP-ALI route's authority.

## Required protocol-owner action

This code makes the required count verifier-owned, but it does not invent a cryptographic security parameter. A protocol profile must still select and publish the positive integer, with a documented soundness rationale, and prover configurations must use the same profile. Until that profile is approved and fixed, the deployment value is an operator-controlled parameter and the protocol profile remains UNFROZEN.

Tests use 4 as a fixture value only; it is not a recommended production security setting.

## Validation status

GitHub Actions workflow `DEEP-ALI Staging Verification`, run `50193630984`, completed successfully against commit `59b606f95819cf2604e4a3a45f14926688f89b5e`:

- `cargo fmt --all -- --check`: PASS.
- `cargo clippy --workspace --all-targets --all-features -- -D warnings`: PASS.
- `cargo test --workspace --release`: PASS; 189 tests passed across 13 non-empty test binaries, 0 failed.

The added tests cover zero, one-below, exact, and one-above query counts; aligned-array cardinality; FRI opening-index mutations; and both HTTP routes. This is CI execution evidence, not an independently executed local build or exploit. No adversarial end-to-end HTTP request was run.


## Staging completion campaign addendum — 2026-12-31

The validation section above is historical evidence for commit `59b606f95819cf2604e4a3a45f14926688f89b5e` only. It is not evidence for the current completion branch. The bounded implementation was ported into `staging/proving-system-completion-2026-12-31` from the reviewed-but-unmerged `repair/transcript-profile-binding` branch. Exact-head build and test results for the completion branch are currently NOT OBSERVED; the local environment could not clone the repository. See `docs/completion-campaign/2026-12-31-stage-1-port.md` for source blob provenance and outstanding gates. Condition D remains OPEN; soundness remains NOT ESTABLISHED.


## Full identity profile v2 — trace proximity and algebraic root bound

The bounded full-identity wire profile is version **2**. Version 2 adds a second bounded FRI proof for a random nonzero linear combination of the verifier-selected trace columns, plus authenticated row openings that link the scalar FRI oracle to the already-committed trace matrix. The transcript version is bumped and the trace-combination FRI phase is domain-separated before the quotient FRI phase. Version-1 full-identity payloads are not accepted by the version-2 decoder.

For the full identity route, the verifier now requires the canonical profile:

- Trace height \(H\) is a supported power of two, at least 2.
- Degree bound \(D=2^k\) must equal \(H\).
- Combined quotient coefficient length is at most \(H-1\).
- Codeword domain \(N=2H\), so both trace-combination and quotient FRI use rate \(1/2\).
- Selected identity columns are distinct; DEEP points are distinct and verifier-derived.
- For \(m\) DEEP points, require \(N > \max(D-1+m, H+m-2)\). With \(D=H\) and \(N=2H\), this reduces to \(m\le H\).

The trace-combination oracle is
\[
C(x)=\sum_{j=1}^{m}\alpha_j T_j(x),
\]
using the same independently sampled nonzero alpha weights as the DEEP quotient. The trace root is committed before these weights are drawn. The prover commits a bounded FRI proof for \(C\) with degree bound \(H\), then supplies one trace-row opening per FRI query index. The verifier authenticates each row against the trace root and checks that the corresponding round-zero FRI leaf equals the alpha-weighted selected row values. Only after this trace-proximity phase does the transcript enter the quotient FRI phase.

This is a proximity statement, not exact codeword membership. The intended worst-to-average argument is Lemma 3.1 of Ben-Sasson et al., *DEEP-FRI* (ECCC TR19-044): condition on all alpha weights except the coefficient of any one far selected column; its inverse is uniform over the nonzero field elements, and the lemma bounds the number of coefficients that can make the combination unusually close to the Reed–Solomon code. The FRI subproof then tests that random combination, while the row openings bind it to the committed trace matrix. Repeated selected columns are rejected so the coefficient argument has the intended form.

The relevant FRI parameter is rate \(\rho=H/N=1/2\). The standard FRI soundness theorem and its one-and-a-half Johnson improvement (Theorem 5.1 and Remark 5.2 in the same paper) provide a candidate proximity bound for each FRI instance. They do **not**, by themselves, establish the complete TSCP soundness theorem. The final composition must still account for:

1. The trace-combination distance-preservation failure probability.
2. FRI commit/query soundness for the trace-combination oracle.
3. The sampled trace-row link error.
4. FRI proximity error for the combined quotient.
5. Trace/quotient proximity errors at the identity-check indices.
6. The conditional polynomial root bound \((\deg F/N)^q\), where \(q\) is the identity-query count.
7. Fiat–Shamir/random-oracle and Merkle binding assumptions.

The identity equation is evaluated at one sampled index per FRI query. The antipodal pair opened by a FRI fold is **not** two independent identity samples; do not claim a \(2q\) identity root-bound exponent. Both FRI query phases sample with replacement, matching the repeated-query model; duplicate indices are possible.

The current implementation uses the same verifier-owned TSCP_DEEP_ALI_FRI_QUERIES count for the trace-combination FRI proof, quotient FRI proof, and identity checks. The value remains an operator-injected resource/security parameter and is **NOT FROZEN**. Fixture value 4 is not a production recommendation. A complete numerical soundness budget and independent cryptographic review are still required.

The full identity route's old unbounded transport remains a legacy code path and is not used by the two HTTP handlers. The HTTP full-identity route uses the version-2 bounded wire profile.
