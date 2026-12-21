# Independent Evaluator Review — Custody Receipt Verifier v2.1

**Date:** 2026-12-20
**Evaluator:** Hermes Agent (independent reviewer instance; distinct from implementer)
**Repository:** Cartilage-Stairwells/tscp-anchor
**Implementation branch:** `repair/custody-verifier-v2.3` (merged by PR #112; merge commit `a2cf1e427cb1f84e2b71ffe2db8a8a612b03b064`)
**Baseline commit:** 3fee345dedd73d9ea3d9f7103dc49170ff8ac54f
**Package:** custody-verifier-v2-evaluator-package.tar.gz (sha256 8353cee5ad9cf1707fb784885ce97687f07457dffd5bd51f4c0e6cefff633d39)
**Environment:** Linux 6.12.120-adc-1, Python 3.14.9, git worktree at baseline, no implementer working state used

---

## 1. Baseline and package integrity — PASS

- `sha256sum -c SHA256SUMS`: **26/26 OK** (BASELINE.txt, CLEAN_CHECKOUT_*.txt, PACKAGE_README.md, custody-verifier-v2.patch, all 21 overlay files).
- Tarball SHA-256 matches the manifest; inner SHA256SUMS verifies 26/26; extracted tarball is byte-identical (`diff -r` empty) to the provided evaluator-package directory.
- Clean detached worktree created at the exact baseline; `git rev-parse HEAD` matches; `git status` empty before application.
- `git apply --binary --check` then apply: exit 0. Post-apply status lists **exactly the 21 paths** declared in BASELINE.txt and review brief §3 (5 modified, 16 added).
- Applied checkout files are **byte-identical 21/21** to `evaluator-package/overlay/` (including binary kernel.bin).
- The 12 historical receipt fixtures remain byte-identical to baseline blobs (confirmed by integration test, below). Workflow file unchanged.

## 2. Independent reproduction — ALL CLAIMS CONFIRMED

Executed exactly the brief §5 commands on the clean applied checkout (not the implementer's tree):

| Command | Exit | Result |
|---|---|---|
| `python3 -m py_compile ...` (4 files) | 0 | clean compile |
| `python3 tests/custody/verify_custody_receipts.py` | 0 | **13/13 manifest entries matched**; dispositions: 3 existing HOLD, 1 synthetic LIMITED (W_AUTHENTICITY_UNVERIFIED), 9 historical FAILED with expected reason-code sets |
| `python3 tests/custody/mutation_tests.py` | 0 | **32/32 tests OK** on the v2.1 evaluator package (28 unit + 4 integration cases; 5 integration test names in output, total reported 32). Later v2.3 evaluation reported 37/37; post-merge depth review reported 38/38. |
| `python3 scripts/run_review_lifecycle_tests.py` | 0 | **5/5 passed** (1 positive, 4 negative as expected) |
| `git diff --check` | 0 | no whitespace errors |

The original v2.1 package results (13/13, 32/32, 5/5) were **independently reproduced** at that package revision. They are not the final merged-tree test count: the v2.3 evaluator reported 37/37, and the post-merge depth-limit evaluator reported 38/38 on the PR #112 merge commit. No environmental differences of consequence were reported for the original package reproduction.

## 3. Code inspection — design claims verified

The brief §4 claims map to executable enforcement in `tests/custody/verify_custody_receipts.py`:

- **Strict JSON parsing:** duplicate-key rejection (recursive, via `object_pairs_hook` at every nesting depth) and NaN/Infinity rejection (`parse_constant`) applied to both receipts and evidence bytes. Verified in code and by passing tests.
- **Digest binding:** evidence, artifact, and dependency-lock digests are recomputed from the same bytes that are subsequently parsed (single `read_bytes`, hash-then-parse; no re-read window within a receipt).
- **Path confinement:** `_safe_evidence_path` resolves strictly, rejects absolute paths, `..`, symlink escape (resolved target must be under the resolved fixture root), and non-regular files.
- **Identity binding:** subject_id/commit_sha/execution_id cross-checked between receipt and every evidence record; execution/target/backend/symbol substitution rejected (tested).
- **Fail-closed defaults:** missing evidence is HOLD, contradictions are FAILED, complete-but-unauthenticated records cap at LIMITED; no code path emits VERIFIED. The disposition precedence FAILED > HOLD > LIMITED is enforced in `VerificationResult.add`.
- **Legacy corpus:** v2.0 historical receipts are migration-only and cannot reach VERIFIED; the 4-HOLD/8-FAILED migration oracle is test-enforced and byte-identical to baseline.
- **Receipts cannot assert authority or self-promote:** enforced and tested.

The 32-test suite is genuinely adversarial within its covered areas (byte substitution, symlink escape, Boolean-as-integer confusion, gate-order mutation, lifecycle discontinuity, zero-case passes).

## 4. Findings (adversarial, beyond the existing suite)

### F-1 — MEDIUM — Uncaught UnicodeDecodeError on malformed-UTF-8 receipts
- **File/line:** `tests/custody/verify_custody_receipts.py`, `_load_json` (L114–120) and `verify_receipt` (L259–262).
- **Reproduction (executed, Python 3.14.9):** a receipt file containing invalid UTF-8 (e.g. `"\xff\xfe"`) raises `UnicodeDecodeError` which is **not** in the `except (OSError, json.JSONDecodeError)` clause; it propagates and crashes the run.
- **Impact:** in the manifest-driven CLI, a single malformed-UTF-8 fixture aborts the entire verification run with a traceback instead of recording a FAILED disposition for that fixture. Fail-closed in effect (nonzero exit), but it is a robustness/deniability defect: one crafted file prevents verification of all other receipts. Brief §6.1 explicitly lists "malformed UTF-8 ... and parser exception handling" as a priority area; no test covers it.
- **Remediation:** catch `UnicodeDecodeError` (or broaden to `ValueError`) alongside the existing handlers and emit `E_RECEIPT_UNREADABLE` / FAILED; add a mutation test with invalid-UTF-8 bytes.

### F-2 — MEDIUM — Uncaught RecursionError on deeply nested JSON
- **File/line:** same `_load_json` path.
- **Reproduction (executed):** a receipt with ~100k nested arrays raises `RecursionError` inside `json.load`, uncaught.
- **Impact:** same blast radius as F-1: one deep-nesting receipt file aborts the whole run. Brief §6.1 lists "huge/deep inputs"; untested.
- **Remediation:** catch `RecursionError` in `_load_json`/evidence parse and record `E_SCHEMA_INVALID_TYPE`/FAILED; add a depth-limited or deep-input mutation test.

### F-3 — MEDIUM (design) — Hardware-evidence requirements are gated on self-declared `receipt_class`
- **File/line:** I4 block (L471–487) and I7 block (L502–514).
- **Detail:** a 2.1 receipt declaring `executed_backend` containing "avx512" but `receipt_class: "GENERAL_EXECUTION"` is never required to present HARDWARE_PROBE / DISASSEMBLY / HARNESS_ISOLATION evidence; I4 and I7 both evaluate PASS. The verifier checks that an AVX-512 *hardware-specific* receipt declares avx512f, but never that an AVX-512 *backend* implies the hardware-specific class.
- **Impact:** the §4 claim "hardware-specific evidence requires all required evidence classes" holds only if the producer classifies honestly; the class field is the trust hole. This is the "can be self-authored or spoofed" challenge of §6.5.
- **Remediation:** add a consistency rule — if `requested_backend`/`executed_backend` names a hardware ISA (avx512, avx2, sse, neon, ...), require `receipt_class == "HARDWARE_SPECIFIC_EXECUTION"` (FAILED or HOLD otherwise); add a mutation test for the cross-class route.

### F-4 — LOW — Dead code / no-op branches
- **File/line:** L334–338: the duplicate `E_AUTHORITY_CLAIMED` check after `if result.disposition == "FAILED": return result` is unreachable. L485–486: `elif receipt.get("receipt_class") == "HARDWARE_SPECIFIC_EXECUTION": pass` is a no-op.
- **Remediation:** delete, or move the authority check before the early returns if defense-in-depth is intended; add a comment otherwise. Cosmetic; no behavioral effect.

### F-5 — LOW — `observed_at`/timestamp parsing mutates input
- `evidence["observed_at"].replace("Z", "+00:00")` replaces every "Z" anywhere in the string, not only a trailing suffix; a crafted value like `"20Z6-..."` would be silently transformed before parsing (it would then fail ISO parsing, so it is fail-closed, but the transform is sloppy). Use `dateutil`-free suffix handling or `str.endswith`.
- Same pattern in lifecycle timestamp parsing (L556).

## 5. Verdict (v2.1 package; historical finding record)

- **Internally coherent:** yes. **Fail-closed where required:** yes, with the F-1/F-2 crash-instead-of-disposition exception (still nonzero-exit fail-closed). **Correctly bound to referenced bytes and execution identities:** yes, verified. **Adequately tested:** strong within covered areas; the three gaps above are the adversarial remainder.
- **Safe to merge as an implementation change:** **yes, with recommended follow-ups.** None of the findings is a soundness bypass or permits a record to reach LIMITED/VERIFIED that should not. F-1/F-2 are robustness fixes (hours); F-3 is a design hardening that should be resolved before the verifier is used as a gate for third-party-produced receipts.
- **Consistent with the package's own status markers:** independent evaluator review — now PERFORMED (this report); trust-root authenticity — remains NOT_ESTABLISHED (the design's LIMITED ceiling is correct); VERIFIED promotion — NOT_AUTHORIZED, unchanged.
- No GitHub Actions run has been performed for this changeset by this evaluator; all results above are from a local clean checkout at the recorded baseline.

**Historical follow-up disposition:** F-1/F-2 were addressed in v2.2; F-3 was addressed in v2.2; F-4 dead-code/no-op branches and F-5 timestamp suffix handling were also addressed in v2.2. v2.3 added token-level ISA-family classification and CI execution. PR #112 merged v2.2/v2.3 at `a2cf1e427cb1f84e2b71ffe2db8a8a612b03b064`. The subsequent post-merge depth-limit review is recorded separately and reports 38/38 mutation/regression tests, 13/13 manifest entries, and 5/5 lifecycle tests. PR #114 merged that review record at `b277e7a5c474c4218fc7b640e58e3b60ee24c591`.

This v2.1 report remains a historical record of the original findings and must not be read as the final disposition of later fixes. The final implementation review and post-merge evidence are in the v2.3 and post-merge reports.
