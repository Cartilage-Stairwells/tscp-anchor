# CI test-log attribution correction — 2026-12-31

This append-only correction supplements
2026-12-31-8d232-ci-verification.md.

The named-test log attribution in the earlier record needs one correction:
the directly inspected log containing both
bounded_fri_is_a_proximity_check_not_exact_membership and
honest_fold_chain_accepts_boundary_and_rejects_degree_bound_example was
DEEP-ALI Staging Verification job 163984196928 (run 52964202724), not the
Rust Prover Server job.

Both workflows completed their workspace-test steps successfully on source
commit 8d232. The direct named-test log observation is specifically from
DEEP-ALI job 163984196928.

This correction supersedes only the log-attribution sentence. The Rust
Prover Server workflow's successful debug and release workspace-test
conclusions remain verified from its job-step readback.

**HOLD — SOUNDNESS OPEN.**

## Provenance

- Actor: ChatGPT engineering
- Platform: GitHub
- Account: Cartilage-Stairwells (linked GitHub seat)
- App-Seat: NOT_ESTABLISHED
- Conversation: NOT_ESTABLISHED
- Repository: Cartilage-Stairwells/tscp-anchor
- Branch: staging/proving-system-completion-2026-12-31
- Activity: append-only CI log-attribution correction
- Work status: correction recorded; no merge, PR, or promotion
- Evidence status: exact test names directly observed in DEEP-ALI job log
- Source commit: 8d232a5264172df61d7105e589155cf22e3d3db3
