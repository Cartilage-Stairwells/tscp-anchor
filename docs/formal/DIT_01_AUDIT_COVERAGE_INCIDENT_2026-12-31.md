# DIT-01 audit coverage incident — 2026-12-31

## Incident classification

**Root cause:** namespace/policy coverage gap, not module reachability and not an environment-enumeration defect.

The formal audit imports `TSCP.Formal.DEEPALI.Radix2DITSwap` and iterates `env.constants.toList`. Its selection predicate includes only names for which `(`TSCP).isPrefixOf n` is true. The two source declarations below were outside the enclosing namespace, so they elaborated as root-level names and were intentionally excluded by that predicate.

## Direct Lean diagnostics at pre-fix commit

Commit: `846ee2ae41b740520e1dd5d9c2f7652d8aea8789`

`#check` output (unqualified full names):

```text
reverseBitsSwapFold_preserves_coordinate_of_steps
reverseBitsSwapFold_single_selected_coordinate
```

`#print axioms` output:

```text
'reverseBitsSwapFold_preserves_coordinate_of_steps' depends on axioms: [propext]
'reverseBitsSwapFold_single_selected_coordinate' depends on axioms: [propext]
```

Both declarations depend only on `propext` among axioms reported by Lean. Neither diagnostic reports `sorryAx` or a TSCP project axiom. This is axiom-dependency evidence for these two declarations only; it does not establish the soundness of the overall proving system.

## Downstream-reference scan

A branch-pinned scan of all 16 Lean files under `TSCP/Formal/**` and `audit/**` found:
- Both declarations themselves in `TSCP/Formal/DEEPALI/Radix2DITSwap.lean`.
- One later use of `reverseBitsSwapFold_preserves_coordinate_of_steps` in that same file.
- The four diagnostic commands in `audit/Audit.lean`.
- No other downstream references in the scanned Lean files.

The same-file use remains within the restored namespace. Diagnostic commands are changed to fully qualified names.

## Corrective action

The namespace closure is moved to the end of `Radix2DITSwap.lean`, bringing both generic fold lemmas into `TSCP.Formal.DEEPALI.Radix2DIT` without changing their proof bodies. The audit diagnostic commands are qualified explicitly so the next run prints the intended names.

## Verification state before correction

At commit `846ee2ae41b740520e1dd5d9c2f7652d8aea8789`:
- All fifteen declared Lean roots built successfully.
- Kernel audit enumerated 1,068 TSCP-prefixed constants.
- Expected-gaps gate failed because both declarations were absent from the audited set.
- SHA evidence, attestation, and receipt generation were skipped.
- The failure was valid and remains part of the incident record.

## Status

**Correction staged; post-correction CI pending.**

`HOLD — SOUNDNESS OPEN` remains in force. No merge, release, or soundness promotion is implied by this namespace correction.
