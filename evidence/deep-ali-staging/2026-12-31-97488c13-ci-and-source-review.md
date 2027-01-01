# DEEP-ALI staging verification record — 2026-12-31

## Scope and disposition

This record captures source and CI evidence for the isolated staging branch
`staging/proving-system-completion-2026-12-31` at commit
`97488c13caafb67cfc1f3490f9d2900299368e2b`.

Disposition: implementation and CI gates recorded as passing for this commit.
This record does **not** close the DEEP-ALI/FRI soundness theorem, authorize
promotion, or change the standing `HOLD — SOUNDNESS OPEN` disposition.

No pull request was created. No merge or production-branch promotion was
performed.

## Exact CI evidence

All listed runs target head SHA
`97488c13caafb67cfc1f3490f9d2900299368e2b` on the staging branch.

| Workflow | Run ID | Job ID | Observed conclusion |
|---|---:|---:|---|
| Rust Prover Server | 52962650116 | 163979028803 | success |
| DEEP-ALI Staging Verification | 52962650110 | 163979029003 | success |
| Verify Receipts | 52962650072 | 163979028781 | success |

Step-level readback:
- Rust Prover Server: formatting, workspace Clippy, debug workspace tests,
  and release-mode workspace tests all completed successfully.
- DEEP-ALI Staging Verification: formatting, Clippy, and workspace tests
  all completed successfully.
- Verify Receipts: custody verifier compilation, custody mutation/regression
  suite, immutable receipt fixture manifest verification, and classified
  verification all completed successfully.

The CI result is workflow evidence for this exact commit; it is not an
independent proof of cryptographic soundness.

## Source readback

Source was fetched from the staging branch after the run completed.

| File | Git blob SHA | Review observation |
|---|---|---|
| `crates/prover-server/src/main.rs` | `ecb52653bedb6dd64f91908dbd03fd10d9e5fb49` | `/verify/deep-ali/full` deserializes `WireIdentityDegreeBound`, applies verifier-owned width/column/query policy, calls the bounded wire decoder, binds trusted codeword context, then calls `verify_identity_degree_bounded`. Router applies `DefaultBodyLimit::max(max_request_bytes)`. |
| `crates/prover-server/src/deep_ali_identity_wire.rs` | `9f6e3bc60d0d36ea129f92bc5dfb0359142993a5` | Decoder checks query/opening counts, trace commitment shape, row and Merkle path lengths, canonical field residues, and parallel-array consistency before constructing the identity output. |
| `crates/prover-server/src/deep_ali_fri.rs` | `09f1fc305aaa51cf3255b7597dfd7756ec77a666` | Bounded quotient path derives terminal shape from verifier-owned degree bound and verifier limits. Legacy quotient-only path is explicitly distinguished from full identity path. |
| `crates/oracle-layer/src/fri_query.rs` | `d2cebd63272a710e5eec1827cb52ceb5812312ca` | Bounded verifier checks terminal polynomial coefficient count, recomputes terminal evaluations and compares their Merkle root, verifies transcript-selected query indices and fold openings. Query sampling is rejection-sampled uniformly over power-of-two domains, independently with replacement. |

## HTTP boundary tests present in source

In `crates/prover-server/src/main.rs`:
- `full_identity_http_route_uses_verifier_bounded_identity_path`
  exercises an honest proof and adversarial substitutions involving query
  counts, columns, trace width, DEEP points/evaluations, degree/profile context,
  terminal shape/coefficients, roots, query indices, and trace openings.
- `full_identity_http_route_enforces_request_body_limit`
  checks an oversized request is rejected with HTTP 413.

These are source-presence observations; their execution is covered by the
successful workspace CI runs above.

## FRI degree-bound regression tests present in source

In `crates/oracle-layer/src/fri_query.rs`:
- `accepted_set_is_exactly_the_claimed_bound` tests degree (D-1) acceptance
  and degree (D) rejection for several exact terminal schedules.
- `previously_slack_shape_now_refuses_degrees_above_the_bound` pins the prior
  rounding-slack defect and its corrected schedule.
- `terminal_binding_rejects_a_tampered_terminal_polynomial` and
  `terminal_binding_rejects_an_over_long_terminal_polynomial` exercise
  terminal commitment binding and coefficient-length enforcement.

## Remaining soundness work — OPEN

The code-level controls above do not themselves establish the theorem required
for promotion. Independent formal review remains necessary for:
1. The exact Reed–Solomon/FRI proximity theorem applicable to this field,
   two-adic domain, blowup/rate, fold schedule, and terminal polynomial check.
2. The quantitative soundness error for the actual query model (independent
   queries with replacement), including finite-field sampling and any
   conditioning introduced by the transcript.
3. Fiat–Shamir assumptions and challenge independence/order across the full
   identity protocol, including trace-combination and quotient phases.
4. The random-linear-combination identity reduction, trace-opening/MMCS binding,
   and the composition of all failure probabilities.
5. The production operator parameter profile and its correspondence to the
   theorem's hypotheses.

Until those obligations are stated, justified, and independently checked:
**HOLD — SOUNDNESS OPEN.**

## Provenance

- Actor: ChatGPT engineering
- Platform: GitHub
- Account: Cartilage-Stairwells (linked GitHub seat)
- App-Seat: NOT_ESTABLISHED
- Conversation: NOT_ESTABLISHED
- Repository: Cartilage-Stairwells/tscp-anchor
- Branch: `staging/proving-system-completion-2026-12-31`
- Activity: append-only staging CI/source evidence record
- Work status: recorded; no merge, PR, or promotion
- Evidence status: CI run conclusions and fetched source blob SHAs verified;
  formal soundness theorem remains open
- Source commit: `97488c13caafb67cfc1f3490f9d2900299368e2b`
