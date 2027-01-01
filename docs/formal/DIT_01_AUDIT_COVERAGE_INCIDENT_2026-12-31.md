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

## Post-correction verification

Formal Verification Attestation run: `53086063913`.

Verified commit: `8acd98e1aae8214168cad04b1245e34f4e8a7744`.

- All fifteen declared Lean roots built successfully.
- Kernel-level dependency audit completed and enumerated 1,070 constants.
- Both declarations appeared in the audit output under their fully qualified TSCP names.
- Direct `#print axioms` output for each declaration remained `[propext]`.
- Both declarations were classified `foundational`.
- The receipt's source census reports 154 declarations: 50 clean, 56 foundational-only, 48 classical, zero project-axiom, and zero sorry-dependent.
- The 48 `classical` declarations are policy-classified as depending on `Classical.choice`; that class is explicitly distinguished from project axioms and `sorryAx` by the audit classifier. Their presence is reported, not silently treated as an undeclared project axiom.
- Expected-gaps gate passed; the receipt, SHA256 evidence, and provenance attestation were generated and uploaded.

The acceptance of `propext` as `foundational` is **policy-confirmed by the audit classifier**, not inferred from the empty `sorryAx_allowed` or `project_axioms` manifest entries. The classifier maps `sorryAx` to `sorry`, TSCP-prefixed axioms to `project-axiom`, `Classical.choice` to `classical`, and other axioms such as `propext` and `Quot.sound` to `foundational`.

The workflow receipt binds to `8acd98e1aae8214168cad04b1245e34f4e8a7744`. At the time of receipt generation, branch head `562843e9af9539eed69a66fc757256572ec41561` differs from the verified commit only in this incident-record document, which is not an audited Lean artifact. The receipt and provenance subject SHA remains `8acd98e1aae8214168cad04b1245e34f4e8a7744`. This receipt covers the audited generic fold lemmas and the two selected-fold coordinate theorems; it does not cover the later fixed-point lemma or establish the global pointwise bit-reversal permutation theorem.

## Status

**Namespace coverage correction verified; receipt and provenance attestation generated.**

`HOLD — SOUNDNESS OPEN` remains in force. This verification establishes the declared-root build, audit coverage, and gate result for the exact commit above. It does not establish the soundness of the overall proving system, the Rust/Lean FFT correspondence, or the fixed-point theorem. No merge, release, or soundness promotion is implied.
