# Independent Evaluator Review — Post-merge depth-limit hardening (PR #112)

**Date:** 2026-12-20
**Evaluator:** Hermes Agent (independent reviewer instance; distinct from the implementer of this change)
**Review target:** `Cartilage-Stairwells/tscp-anchor` master @ `a2cf1e427cb1f84e2b71ffe2db8a8a612b03b064` (squash merge of PR #112), specifically the additions made after evaluator-reviewed v2.3 head `07bc596` — these additions were **unreviewed prior to this report** and are not covered by the earlier v2.2/v2.3 PASS verdicts.
**Environment:** Linux 6.12.120-adc-1, Python 3.14.9, clean detached worktree at the merge commit (worktree verified empty before testing)

## Verdict: PASS — the depth-limit implementation is correct and portable

## What was reviewed

1. `_enforce_json_nesting_limit(raw, max_depth=256)` — byte-level scanner: tracks
   `in_string`/`escaped` state, counts container open/close bytes (0x5B/0x7B/0x5D/0x7D),
   ignores delimiters inside quoted strings, floors the depth counter at 0, raises
   `ValueError` when depth exceeds the limit.
2. `_load_json` now reads bytes, enforces the limit, then `json.loads` on an explicit
   `utf-8` decode.
3. Evidence parsing now enforces the limit on the raw bytes and decodes `utf-8`
   explicitly before `json.loads`.
4. New regression test `test_brackets_inside_json_strings_do_not_count_as_nesting`
   (300 brackets inside a string value; expects a normally-parsed receipt).

This is the right fix for the CI failure it addressed: relying on `RecursionError`
from the stdlib parser is not portable across Python releases (3.15.x accepted the
input), whereas an explicit pre-parse depth limit is version-independent and also
removes reliance on interpreter recursion limits entirely.

## Reproduction (evaluator run, Python 3.14.9, clean worktree at a2cf1e4)

- Mutation/regression suite: **38/38 OK**
- Receipt fixture manifest: **13/13 matched**
- Review lifecycle suite: **5/5 PASS**
- `py_compile` all four files: clean

## Evaluator adversarial probes (9 executed, all behavior-correct)

1. Root object + 256 nested arrays (scanner depth 257): rejected, `FAILED` with
   `E_RECEIPT_UNREADABLE`, no crash.
2. Root + 100,000 nested arrays (the original adversarial input): rejected, clean
   `FAILED` disposition.
3. **300 `[`/`]` inside a string value: receipt parses normally** — the scanner
   correctly does not count string-internal delimiters (it proceeds to normal schema
   validation, which HOLDs for missing fields — correct, unrelated to depth).
4. Escaped quote then bracket inside a string (`"a\"["`): string state tracked
   correctly.
5. Escaped backslash then real string close, bracket after: string state closed
   correctly.
6. Mismatched closers (`}}}}}}`): no counter underflow, clean parse failure.
7–9. Direct scanner calls confirm the exact boundary.

## Notes (non-blocking)

1. **Depth semantics include the root container**: the effective maximum is root + 255
   nested containers. Real receipts are ~5 deep, so no false-positive risk. **Resolved by PR #115** (`a45f8dc1fe8c82a6e45604370624e0963b10b5f4`), which clarifies the root-inclusive 256-container budget in `VERIFICATION_INVARIANTS.md`.
2. The scanner is O(n) over bytes and UTF-8-safe by construction (multibyte
   continuation bytes are ≥ 0x80 and cannot collide with the ASCII delimiters).
3. Evidence-side enforcement runs after the digest check, so an over-deep evidence
   file that also fails its digest is reported as a digest mismatch first — reasonable
   ordering.
4. The prior evaluator reports (v2.2 at 5c440bd, v2.3 at 07bc596) remain valid for
   exactly those heads; this report extends independent coverage to the merged master
   state. Evaluator provenance is versioned, not inherited.

## Status markers (unchanged)

VERIFIED promotion: NOT_AUTHORIZED. Trust-root authenticity: NOT_ESTABLISHED. This
review covers implementation correctness only.
