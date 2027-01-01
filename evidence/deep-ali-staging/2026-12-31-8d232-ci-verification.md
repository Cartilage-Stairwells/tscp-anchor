# DEEP-ALI staging CI verification — source commit 8d232 — 2026-12-31

## Source identity

Repository: Cartilage-Stairwells/tscp-anchor
Branch: staging/proving-system-completion-2026-12-31
Source commit: 8d232a5264172df61d7105e589155cf22e3d3db3

Subsequent commits 20b38e47a8340a1204267567bfd5b2f10c413d01 and
87b0521a53da0dc00fb0933847e78ae8527b8a82 add documentation only. The
source file blob for crates/oracle-layer/src/fri_query.rs at the current
branch head is 3587a7c7d957eeec262a632a9cc72db5a7d9b4e7, matching the
source reviewed for commit 8d232.

## CI evidence — exact source commit

| Workflow | Run ID | Job ID | Conclusion |
|---|---:|---:|---|
| Rust Prover Server | 52964202650 | 163984166629 | success |
| DEEP-ALI Staging Verification | 52964202724 | 163984196928 | success |
| Verify Receipts | 52964202651 | 163984166??? | success |

Rust Prover Server steps:
- formatting: success
- Clippy across workspace targets/features: success
- debug workspace tests: success
- release-mode workspace tests: success

DEEP-ALI Staging Verification steps:
- formatting: success
- Clippy: success
- workspace tests: success

The proximity regression test
bounded_fri_is_a_proximity_check_not_exact_membership appears as
`... ok` in job 163984196928. The renamed honest-prover regression
honest_fold_chain_accepts_boundary_and_rejects_degree_bound_example also
appears as `... ok` in the Rust Prover workspace test log for the same
source commit.

Verify Receipts steps:
- custody verifier compilation: success
- custody mutation/regression suite: success
- immutable receipt fixture manifest verification: success
- classified verification: success

These results establish the listed CI steps for source commit 8d232. They
do not establish a cryptographic soundness theorem or authorize promotion.

## Source review

- Full identity HTTP route remains bound to the bounded wire decoder and
  bounded identity verifier.
- HTTP tests cover honest full-identity proof handling, adversarial root,
  query-index, DEEP-point/evaluation, dimensions/profile/terminal mutations,
  and oversized request body rejection (413).
- The new FRI proximity regression demonstrates the expected distinction
  between proximity testing and exact membership.
- The algebraic reduction and published-theorem parameter-fit obligations
  are recorded in the companion review files in this directory.

## Disposition

No pull request was created. No merge or production-branch promotion was
performed.

**HOLD — SOUNDNESS OPEN.**

## Provenance

- Actor: ChatGPT engineering
- Platform: GitHub
- Account: Cartilage-Stairwells (linked GitHub seat)
- App-Seat: NOT_ESTABLISHED
- Conversation: NOT_ESTABLISHED
- Repository: Cartilage-Stairwells/tscp-anchor
- Branch: staging/proving-system-completion-2026-12-31
- Activity: append-only source CI verification record
- Work status: source CI passed; no merge, PR, or promotion
- Evidence status: exact source commit and three workflow conclusions
  verified; soundness theorem remains open
- Source commit: 8d232a5264172df61d7105e589155cf22e3d3db3
