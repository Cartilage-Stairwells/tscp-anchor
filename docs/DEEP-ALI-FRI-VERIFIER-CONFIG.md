# DEEP-ALI FRI verifier resource configuration

Status: IMPLEMENTED AS AN OPERATOR-INJECTED VERIFIER REQUIREMENT; protocol-profile value NOT YET FROZEN.

The two DEEP-ALI HTTP verification routes require the verifier operator to set both a protocol query count and a service concurrency ceiling:

```text
TSCP_DEEP_ALI_FRI_QUERIES=<positive integer>\nTSCP_MAX_CONCURRENT_VERIFICATIONS=<positive integer>
```

There is deliberately no default. The server refuses to start if the variable is absent, unparsable, or zero. The value is converted to `NonZeroUsize` once at startup and held in `AppState`; request data cannot change it.

The candidate profile encodes the count as one BabyBear field element. Startup therefore also rejects values greater than or equal to the BabyBear field order. This is an encoding ceiling, **not** a distinct-query requirement: FRI query indices are independently sampled with replacement. It is not a practical per-request resource cap; operators must choose a query count appropriate to the service's resource budget.\n\n\`TSCP_MAX_CONCURRENT_VERIFICATIONS\` is a positive startup-required service setting. Both DEEP-ALI verification routes use a shared, non-blocking semaphore before proof decoding and cryptographic verification. When all permits are occupied, the route returns HTTP 503 rather than queueing additional verification work. The request body has already passed Axum's configured body-size limit and JSON extraction before the handler can acquire a permit; this setting bounds concurrent verification work, not concurrent body parsing or socket reads.

For new profile-bound FRI paths, query indices use `p3_challenger 0.6.1` `CanSampleUniformBits::<true>` over the power-of-two domain width. This API performs rejection sampling when needed to preserve exact uniformity. Historical v1 compatibility remains separate and retains the original field-sample modulo mapping and one challenge per query.

Both `/verify/deep-ali` and `/verify/deep-ali/full` pass this verifier-owned value into their wire decoders and verification functions. The proof's `num_queries` field is checked for exact equality. The decoder also requires exact cardinality for the FRI query-index and query-proof arrays, and for the fully bound path's trace-opening array. The identity metadata arrays (DEEP points, columns, and DEEP evaluations) must agree with each other.

The value in `FriParameters.num_queries` in `main.rs` is not used: that PCS is currently constructed and discarded, and it is not the DEEP-ALI route's authority.

## Required protocol-owner action

This code makes the required count verifier-owned, but it does not invent a cryptographic security parameter. A protocol profile must still select and publish the positive integer, with a documented soundness rationale, and prover configurations must use the same profile. Until that profile is approved and fixed, the deployment value is an operator-controlled parameter and the protocol profile remains UNFROZEN.

Tests use 4 as a fixture value only; it is not a recommended production security setting.

## Validation status

The isolated integration candidate is under construction. Exact-head formatting, strict Clippy, debug tests, release tests, and receipt verification are pending for this candidate. The earlier PR #109 exact-head CI run validated its source branch, not this combined candidate. Do not treat it as validation of this branch.
