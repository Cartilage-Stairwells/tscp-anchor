# Independent Evaluator Review — Custody Verifier v2.3 (head 07bc596)

**Date:** 2026-12-20
**Evaluator:** Hermes Agent (independent reviewer instance; distinct from the v2.3 implementer)
**Repository:** Cartilage-Stairwells/tscp-anchor
**Review target:** branch `repair/custody-verifier-v2.3`, head `07bc596fa58306a500682e6aecd14ce1d3349155`, base v2.2 tip `5c440bd566804dde238eea01cb7fbc6c065ce318`
**Scope:** 4 changed files — verifier classifier hardening, SSE-family + false-positive tests, CI workflow extension, changeset doc
**Environment:** Linux 6.12.120-adc-1, Python 3.14.9, clean detached worktree at the exact head (worktree verified empty before testing)

## Verdict: PASS — safe to merge as an implementation change

All implementer claims independently reproduced on a clean checkout of the exact head; CI evidence (Actions run 50671930581, conclusion success, head_sha matches) independently confirmed via the GitHub API.

## Reproduction results (evaluator run)

| Check | Implementer claim | Evaluator result |
|---|---|---|
| Python mutation/regression suite | 37/37 | CONFIRMED — 37/37 OK locally; CI run also green at the same head |
| Receipt fixture manifest | 13/13 | CONFIRMED — 13/13 matched, 0 failed |
| Review lifecycle suite | 5/5 | CONFIRMED — 5/5 PASS |
| Node classified-receipt gate | passed | CONFIRMED via CI run 50671930581 |
| `git diff --check` | — | clean |
| Historical fixtures / migration oracle | unchanged | CONFIRMED — 4 HOLD / 8 FAILED dispositions byte-for-byte identical to v2.2 |

## Code inspection

The v2.3 change replaces the v2.2 substring hints (`("avx","neon","sve","sse4")`) with a
token-level classifier: input is split into `[a-z0-9]+` tokens (lowercased), and each
token must FULLY match `^(?:avx([0-9]+[a-z0-9]*)?|sse([234]([12])?)?|ssse3|neon|sve[0-9]*|asimd)$`.
This is strictly better than the v2.2 approach:

- it removes false positives (v2.2's `"avx" in text` would match `avxx`, and `"sse4" in text`
  could match inside arbitrary prose backend names);
- it correctly recognizes hyphenated/underscored forms (`AVX-512F`, `avx512_vl`) because
  tokenization splits on non-alphanumerics;
- the SSE-family alternation is order-correct (`ssse3` is not shadowed by `sse…`);
- the class-mismatch consequence (E_RECEIPT_CLASS_MISMATCH / HOLD, I4=I7=HOLD) is
  unchanged from v2.2, so no disposition semantics drifted.

New tests follow the established fixture style and cover both positive (SSE variants)
and negative (svelte, passenger, message-queue, scalar, baseline) controls, each with
full evidence binding.

## Evaluator adversarial probes (beyond the suite) — all pass

29 direct classifier probes executed against `_uses_hardware_isa`:
- classified: avx, avx2, avx512, avx512f, avx512_vl, sse, sse2, sse3, ssse3, sse4, neon, asimd, sve, sve2, "AVX-512F", "x86_64 avx512f runtime"
- not classified: assessment, message-queue, svelte, passenger, scalar, baseline, xmm, 3dnow, mmx, fma, sse1, avxx
- `avx_` classifies as ISA (tokenizes to `avx`) — fail-closed, correct behavior.

## Notes (non-blocking)

1. **Legacy/secondary ISA names are out of classifier scope:** `fma`, `mmx`, `3dnow`, `xmm` are
   not classified. If a producer ever used one of these as a backend name, the
   class-consistency rule would not fire. In practice these are not backend names in this
   ecosystem; recommend adding them only if a fixture ever needs them.
2. `sse1` does not classify (SSE1 is normally written `sse`) — no action needed.
3. The workflow change (setup-python 3.12 + py_compile + mutation suite + manifest gate before
   the Node gate) is exactly the CI gap the v2.2 review process wanted closed; the implementer's
   two caught-and-fixed CI failures are visible in the branch history, which shows the gate is
   real.

## Status markers

- Independent evaluator review of v2.3 head: **PERFORMED** (this report).
- Pull request creation / merge / release: NOT_PERFORMED (owner decision).
- VERIFIED promotion: NOT_AUTHORIZED (unchanged; the trust-root ceiling is unchanged by design).
- TSCP Condition D / formal soundness: OPEN — NOT_ESTABLISHED (out of scope for this changeset).
