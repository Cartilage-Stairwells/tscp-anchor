# DEEP-ALI FRI verifier resource configuration

**Status:** Mechanisms below are present in the PR #132 candidate source. Operator values are not selected here; the cryptographic profile remains **UNFROZEN**. This document is pinned to candidate source head `5334f15a72eca19f03e62a3c542d06072ed6503c`.

## Required verifier-owned settings

The candidate server fails closed at startup when any required setting is absent or inadmissible. There are no production defaults. The operator supplies all values; none should be inferred from test fixtures.

| Variable | Purpose | Source-enforced admission |
|---|---|---|
| `TSCP_MAX_FRI_QUERIES` | Operator-selected practical ceiling for the FRI query count | Positive; strictly below the BabyBear field order so the value fits the transcript's one-field-element encoding |
| `TSCP_DEEP_ALI_FRI_QUERIES` | Actual verifier-owned FRI query count | Positive; no greater than `TSCP_MAX_FRI_QUERIES`; strictly below the BabyBear field order |
| `TSCP_MAX_DOMAIN_SIZE` | Maximum accepted FRI evaluation-domain size | Positive; no greater than the BabyBear two-adicity limit |
| `TSCP_MAX_TERMINAL_LAYER` | Maximum accepted FRI terminal-layer size | Positive; no greater than `TSCP_MAX_DOMAIN_SIZE` |
| `TSCP_TRACE_HEIGHT` | Trusted trace evaluation-domain height | Must be a supported power-of-two two-adic domain, at least 2 |
| `TSCP_QUOTIENT_LEN` | Trusted quotient coefficient count | Positive and compatible with the configured degree bound |
| `TSCP_LOG_DEGREE_BOUND` | Trusted exponent (k) for the strict degree bound (degree < 2^k) | (1 \le k \le 27); bound cannot exceed trace height; quotient length cannot exceed the bound; exact terminal-bound and domain-nesting conditions must hold |
| `TSCP_MAX_TRACE_WIDTH` | Maximum accepted trace width | Positive |
| `TSCP_REQUIRED_IDENTITY_COLUMNS` | Ordered, verifier-owned identity columns | Nonempty comma-separated u32 values; each index below max trace width; duplicates and empty entries rejected; order is retained and transcript-significant |
| `TSCP_MAX_CONCURRENT_VERIFICATIONS` | Maximum simultaneous admitted verification requests | Positive; used to initialize a shared semaphore |
| `TSCP_MAX_REQUEST_BYTES` | Router request-body limit | Positive |

The query ceiling is an operator-enforced resource policy, not a cryptographic security parameter by itself. The protocol owner must select the actual query count and justify it in the frozen profile. Tests use small fixture values (including 4); those are not production recommendations.

### Query sampling semantics

The candidate transcript encodes the query count as one BabyBear element. Startup rejects both a ceiling and an actual count at or above the field order. It also requires:

`TSCP_DEEP_ALI_FRI_QUERIES <= TSCP_MAX_FRI_QUERIES`.

New profile-bound FRI query indices use `p3_challenger 0.6.1` `CanSampleUniformBits::<true>` over the power-of-two domain width. The indices are sampled **with replacement**; repeated indices are permitted by this sampling model. The field-order check is an encoding ceiling, not a distinct-query guarantee.

Historical v1 compatibility remains separate: it retains the original one-field-challenge-per-query modulo mapping and frozen serialization fixtures. The legacy and new profile-bound transcript schedules are not interchangeable.

## HTTP admission boundary

Both `POST /verify/deep-ali` and `POST /verify/deep-ali/full` use route middleware to acquire a shared non-blocking verification permit **before** Axum's JSON extractor runs. The permit remains held through body enforcement, JSON deserialization, and verification. If capacity is exhausted, the route returns HTTP 503 rather than queueing another admitted request.

The router also applies `DefaultBodyLimit::max(TSCP_MAX_REQUEST_BYTES)`; oversized requests are rejected at the HTTP extraction boundary. This bounds request-body bytes and concurrent in-process parsing/verification work.

These controls do **not** establish limits on connection acceptance, kernel/socket buffering, or buffering by an upstream reverse proxy. Those require deployment-topology evidence and effective configuration outside this Rust router. The candidate binds to `127.0.0.1:3030`; a same-host proxy is compatible with that bind, but no proxy or live deployment is established by this document.

## Proof-shape and verifier-owned context

Both verification routes pass the verifier-owned FRI query count into their bounded wire decoders and verification functions. The proof's declared `num_queries` must match exactly. The decoder checks exact cardinality for FRI query-index and query-proof arrays and, on the full-identity path, trace-opening arrays. The full-identity metadata arrays (DEEP points, columns, and DEEP evaluations) must agree in cardinality.

The full-identity path checks the verifier-owned trace width, ordered identity columns, and trusted context before bounded wire decoding. The trusted context fixes trace height, quotient length, and degree-bound exponent; proof-declared shape values are claims checked against that context.

`TSCP_MAX_DOMAIN_SIZE` and `TSCP_MAX_TERMINAL_LAYER` are allocation-admission ceilings. The domain shape is checked before materializing the canonical two-adic domain. The terminal ceiling cannot exceed the domain ceiling.

The `FriParameters.num_queries` in `main.rs` is not the DEEP-ALI route's authority: the Plonky3 PCS is currently constructed and discarded, and is not used by `prove_handler`.

## Bounded transcript rejection sampling

The full-identity implementation sets `MAX_CHALLENGE_SAMPLING_ATTEMPTS = 128` for its two local rejection samplers:

- **Out-of-domain DEEP point:** derives points from the challenger, rejects points in the configured exclusion domain, and rejects previously sampled points. It returns a typed `ChallengeSamplingExhausted` error after 128 rejected draws.
- **Nonzero combination weight (alpha):** rejects zero challenges and returns the same typed exhaustion class after 128 draws.

Exact-head unit tests exercise exhaustion for both samplers and assert that no more than 128 draws occur. This is a bounded-abort/resource property. It does not, by itself, establish Fiat–Shamir soundness, prevent transcript grinding, or settle the probability analysis for the selected protocol profile. The 128-attempt value must remain visible in the protocol review and theorem-to-code analysis.

Do not conflate these two explicit identity samplers with the library's exact-uniform FRI index sampler.

## Remaining service and cryptographic obligations

- The 11 settings above are required, but no production values are selected or approved here.
- The operator query ceiling bounds query-driven work only to the chosen value; it is not a universal hard-coded cap or a soundness argument.
- Route middleware bounds concurrent JSON extraction and verification, but not upstream connection/socket/proxy buffering.
- The candidate is loopback-bound. The checked-in deployment artifacts do not establish the required environment or a reverse-proxy topology. No live host, systemd overrides, process environment, container runtime, firewall, proxy, DNS/TLS, or external request path has been inspected.
- Trace-column proximity, full FRI proximity composition, the exact applicable FRI theorem and constants, Fiat–Shamir assumptions, grinding, and the total error budget remain subject to independent cryptographic review.
- The prover-to-verifier end-to-end HTTP round trip is not established by the verification routes. The current HTTP proving route remains `/prove/sumcheck`; the DEEP-ALI full-identity verifier route does not itself supply a matching production-shaped DEEP-ALI proving endpoint.

## Exact-head validation record

Candidate head: `5334f15a72eca19f03e62a3c542d06072ed6503c`.

- Rust Prover Server workflow `51815470832`: SUCCESS — formatting, strict Clippy, workspace debug tests, and workspace release tests.
- Verify Receipts workflow `51815470833`: SUCCESS.

These are GitHub Actions results for this candidate commit. They establish neither an independent cryptographic review nor production deployment, trust-root authenticity, or promotion authority.

**Disposition:** PR #132 remains an OPEN / DRAFT / UNMERGED integration candidate. Condition D remains OPEN. Soundness remains **NOT ESTABLISHED**. No production values, merge, release, or promotion are authorized by this document.
