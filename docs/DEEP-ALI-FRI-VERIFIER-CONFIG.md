# DEEP-ALI FRI verifier query-count configuration

Status: IMPLEMENTED AS AN OPERATOR-INJECTED VERIFIER REQUIREMENT; protocol-profile value NOT YET FROZEN.

The two DEEP-ALI HTTP verification routes require the verifier operator to set:

```text
TSCP_DEEP_ALI_FRI_QUERIES=<positive integer>
```

There is deliberately no default. The server refuses to start if the variable is absent, unparsable, or zero. The value is converted to `NonZeroUsize` once at startup and held in `AppState`; request data cannot change it.

The current transcript profile encodes this count as one BabyBear field element. Startup therefore also rejects values greater than or equal to the BabyBear field order. This is an encoding ceiling, **not** a requirement for distinct query indices: the protocol samples independently with replacement. It is also not a practical resource cap; the operator must choose a query count appropriate to the service's resource budget. The profile and production query count remain unfrozen.

Both `/verify/deep-ali` and `/verify/deep-ali/full` pass this verifier-owned value into their wire decoders and verification functions. The proof's `num_queries` field is checked for exact equality. The decoder also requires exact cardinality for the FRI query-index and query-proof arrays, and for the fully bound path's trace-opening array. The identity metadata arrays (DEEP points, columns, and DEEP evaluations) must agree with each other.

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
