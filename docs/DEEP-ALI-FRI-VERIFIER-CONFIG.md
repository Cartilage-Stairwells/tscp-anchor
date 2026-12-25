# DEEP-ALI FRI verifier resource configuration

Status: IMPLEMENTED AS AN OPERATOR-INJECTED VERIFIER REQUIREMENT; protocol-profile value NOT YET FROZEN.

The two DEEP-ALI HTTP verification routes require the verifier operator to set both a protocol query count and a service concurrency ceiling:

```text
TSCP_DEEP_ALI_FRI_QUERIES=<positive integer>
TSCP_MAX_CONCURRENT_VERIFICATIONS=<positive integer>
```

There is deliberately no default. The server refuses to start if either variable is absent, unparsable, or zero. Both values are parsed once at startup and held in `AppState`; request data cannot change them.

The candidate profile encodes the query count as one BabyBear field element. Startup therefore also rejects values greater than or equal to the BabyBear field order. This is an encoding ceiling, **not** a distinct-query requirement: FRI query indices are independently sampled with replacement. It is not a practical per-request resource cap; operators must choose a query count appropriate to the service's resource budget.

`TSCP_MAX_CONCURRENT_VERIFICATIONS` is a positive startup-required service setting. Both DEEP-ALI verification routes acquire a shared, non-blocking semaphore in route middleware before the handler's JSON extractor runs. The permit remains held while Axum enforces the configured body-size limit, deserializes the request, and performs verification. When all permits are occupied, the route returns HTTP 503 rather than queueing additional admitted requests. This bounds concurrent JSON extraction and verification work; it does not bound connection acceptance, socket buffering, or buffering performed by an upstream proxy.

For new profile-bound FRI paths, query indices use `p3_challenger 0.6.1` `CanSampleUniformBits::<true>` over the power-of-two domain width. This API performs rejection sampling when needed to preserve exact uniformity. Historical v1 compatibility remains separate and retains the original field-sample modulo mapping and one challenge per query.

Both `/verify/deep-ali` and `/verify/deep-ali/full` pass the verifier-owned query count into their wire decoders and verification functions. The proof's `num_queries` field is checked for exact equality. The decoder also requires exact cardinality for the FRI query-index and query-proof arrays, and for the fully bound path's trace-opening array. The identity metadata arrays (DEEP points, columns, and DEEP evaluations) must agree with each other.

The value in `FriParameters.num_queries` in `main.rs` is not used: that PCS is currently constructed and discarded, and it is not the DEEP-ALI route's authority.

## Required protocol-owner action

This code makes the required count verifier-owned, but it does not invent a cryptographic security parameter. A protocol profile must still select and publish the positive integer, with a documented soundness rationale, and prover configurations must use the same profile. Until that profile is approved and fixed, the deployment value is an operator-controlled parameter and the protocol profile remains UNFROZEN.

Tests use 4 as a fixture value only; it is not a recommended production security setting.

## Remaining service-boundary work

The query-count setting currently has only the BabyBear field-encoding ceiling, not a practical operator-enforced maximum. The route semaphore bounds the number of requests concurrently undergoing JSON extraction and verification, but does not bound connection acceptance, socket buffering, or upstream proxy buffering. The identity DEEP-point and nonzero-alpha rejection loops also do not yet have explicit attempt ceilings. The two DEEP-point duplicate checks now use ordered-map lookups (O(n log n)); other membership scans and operator-configured maximum widths still require review. These remain open resource-admission and denial-of-service hardening items; no claim of complete service-boundary enforcement is made.

## Validation status

Exact-head GitHub Actions for candidate commit `438528699470231e9d362a405f3b03e1de4f86cd` completed successfully:

- Receipt verification workflow `50830273659`: PASS.
- Rust Prover Server workflow `50830273681`: PASS.
- Formatting, strict Clippy across workspace/all targets/all features, debug workspace tests, and release workspace tests: PASS.

This is CI and compatibility-regression evidence, not an independent cryptographic soundness review or a proof of production security. Condition D remains OPEN and soundness is NOT ESTABLISHED.
