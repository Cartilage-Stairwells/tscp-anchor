# Bounded identity wire fuzz campaign

Recorded by Elowen on 2026-12-20. Local execution, not independently reviewed.

## Base

Rebased from `cfea642` onto the PR #103 head (`repair/bounded-identity-http`), which cleared
the stale base behind both reported CI failures.

## Repairs

1. `generate_identity_wire_seed.rs` imported `PrimeField64` but called `BabyBear::from_u64`.
   `from_u64` is supplied by `PrimeCharacteristicRing`, so the import is now that trait.
2. The `clippy::too_many_arguments` failure on `observe_identity_statement_prefix` does not
   reproduce on the rebased base: that base already carries an explicit, justified
   `#[allow(clippy::too_many_arguments)]`. No allowance was added by this branch.

## Harness

`cargo-fuzz` requires nightly for its sanitizer instrumentation, so the first attempt failed
at build time with "the option `Z` is only accepted on the nightly compiler". The campaign
was run on `rustc 1.103.0-nightly (1e69bab43 2026-12-19)`.

## Measured

- Target: `identity_wire`
- Command: `cargo +nightly fuzz run identity_wire -- -max_total_time=120 -rss_limit_mb=2048`
- Executions: 7,193,174 in 121 seconds
- Crashes: 0
- Corpus: 2,641 inputs

## What this does and does not establish

It establishes that the decoder and bounded identity verifier survived roughly 7.2 million
coverage-guided inputs without a crash, panic, hang or sanitizer report.

It does NOT establish cryptographic soundness. A crash-free campaign says nothing about
whether an adversary can produce a false accepting proof; that is the DEEP-ALI error-budget
question and it remains open. Condition D remains OPEN at the service boundary. No merge, no
promotion.
