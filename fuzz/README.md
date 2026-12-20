# Bounded identity wire fuzz target

This target fuzzes the untrusted JSON boundary and bounded identity decoder, then
runs the bounded identity verifier whenever decoding succeeds.

## Local run

```bash
mkdir -p fuzz/corpus/identity_wire
cargo run -p prover-server --example generate_identity_wire_seed \
  > fuzz/corpus/identity_wire/valid.json
cargo +nightly install cargo-fuzz --locked
cargo +nightly fuzz run identity_wire -- -max_total_time=60 -timeout=5 -max_len=1048576
```

The committed workflow generates the valid seed at runtime and runs a bounded
smoke campaign on pull requests, plus a longer scheduled campaign. Crashes and
reproducers should be retained as corpus entries and triaged before any claim
that the fuzzing gate is closed.
