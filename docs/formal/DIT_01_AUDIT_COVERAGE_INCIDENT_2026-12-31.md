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

## Fixed-point theorem: mathematical argument and separate receipt

Source commit: `e8328bbe5e87eb9ea41d9a24db42788ece139618`.

The fixed-point declaration added in `TSCP/Formal/DEEPALI/Radix2DITSwap.lean` is:

```lean
theorem reverseBitsSwapLoop_fixed_coordinate
    {α : Type} (bits : Nat)
    (state : Fin (2 ^ bits) → α)
    (i : Fin (2 ^ bits))
    (hfixed : reverseBitsFin bits i = i) :
    reverseBitsSwapLoop bits state i = state i
```

### Mathematical content (separate from Lean status)

For the ascending fold index `k`:

1. If `k = i`, then the strict-swap guard is `i < reverseBitsFin bits i`. Under `hfixed`, this is `i < i`, which is false. The step is therefore the identity at coordinate `i`.
2. If `k ≠ i`, then the first member of the candidate swap pair is not `i`. Its partner cannot be `i` either: if `reverseBitsFin bits k = i`, involutivity gives `k = reverseBitsFin bits i = i`, contradicting the case assumption. Thus the step preserves coordinate `i`.

Applying the single-coordinate fold-preservation lemma yields the fixed-coordinate result. This argument is local to fixed points; it does not prove the non-fixed transposition case or the global pointwise permutation theorem.

### Load-bearing fold lemma signature check

The actual source signature of `reverseBitsSwapFold_preserves_coordinate_of_steps` is the single-coordinate, no-selection form:

```lean
(hpres : ∀ k ∈ indices, ∀ current,
  step current k i = current i) :
(indices.foldl step state) i = state i
```

The two-coordinate/selected-index contract belongs to `reverseBitsSwapFold_single_selected_coordinate`. This confirms that the fixed-point proof's `intro k hk current` matches the actual binder sequence. The hypothesis orientation is `reverseBitsFin bits i = i`, matching the proof's `simpa [hfixed] using hki`. The strict-guard simplification also compiled as written.

### Fixed-point verification receipt

Formal Verification Attestation run: `53090239095`.

Verified source commit: `e8328bbe5e87eb9ea41d9a24db42788ece139618`.

- All fifteen declared Lean roots built successfully, including `TSCP.Formal.DEEPALI.Radix2DITSwap`.
- Kernel audit enumerated 1,071 environment constants.
- The new theorem was present as `TSCP.Formal.DEEPALI.Radix2DIT.reverseBitsSwapLoop_fixed_coordinate`.
- Its classifier result is **`classical`**, with dependencies `propext, Classical.choice, Quot.sound`. This is not a foundational-only declaration; the classification is preserved explicitly.
- Source census: 155 theorems; 50 clean, 56 foundational-only, 49 classical, zero project-axiom, zero sorry-dependent.
- Expected-gaps gate passed; receipt, SHA256 evidence, and provenance attestation were generated and uploaded.
- Receipt artifact ID: `18382236354`; uploaded ZIP SHA256: `d613f2b8329211cae33cd380c6c523fd3801f317132a1e45fb3ccd915c4210e2`.
- Lean source file SHA256 in the receipt: `4f60370d5d974a002a9120fd77a65c4d4894d1c0a556e71f2927297523273001`.

This receipt is distinct from run `53086063913`, which verifies commit `8acd98e1aae8214168cad04b1245e34f4e8a7744` and does not cover this new theorem. The new receipt covers the fixed-point declaration at `e8328bbe`; it does not cover later commits or the global pointwise bit-reversal theorem.

## Status update

**Fixed-point theorem compiled and kernel-audited at its exact source commit; mathematical argument recorded separately; audit classification remains classical.** The non-fixed branch and global pointwise theorem remain open.


## Fixed-point classical-dependency investigation

Receipt: run `53090239095`, verified source commit `e8328bbe5e87eb9ea41d9a24db42788ece139618`, artifact `18382236354`.

The receipt's actual `audit-output.txt` was inspected. The fixed-point theorem is classified `classical` with `propext, Classical.choice, Quot.sound`. The helper `reverseBitsSwapStep_preserves_coordinate` is independently classified with the same three dependencies. Therefore the fixed-point theorem's classical classification is already present in a load-bearing transitive dependency; it is not evidence that the local `by_cases hki : k = i` introduced `Classical.choice`.

The same audit classifies:
- `reverseBitsSwapStep` (definition): `classical`;
- `reverseBitsFin` (definition): `classical`;
- `reverseBitsFin_involutive`: `classical`;
- `reverseBitsSpec_involutive`: `classical`;
- `reverseBitsSpec` (definition): `foundational`;
- `swapAt` (definition): `clean`;
- `swapAt_left`, `swapAt_right`, and `swapAt_other`: `foundational`.

This locates the observed classification upstream in the finite bit-reversal construction/involution dependency chain, rather than in the local equality case split or the generic swap operation. The receipt establishes transitive axiom dependencies, not a minimal direct-dependency proof for every declaration; no claim is made that one specific upstream theorem is the unique origin of `Classical.choice`.

No DecidableEq-only patch is justified by this evidence: it would not remove a classical dependency already carried by `reverseBitsSwapStep_preserves_coordinate` and the bit-reversal declarations. Retain the honest `classical` classification unless a separately scoped upstream refactor demonstrates a real dependency reduction and is independently audited.

The census delta is exact: 1,070 to 1,071 audited environment constants; 154 to 155 source theorems; 48 to 49 classical source theorems. The new source declaration is `reverseBitsSwapLoop_fixed_coordinate`; project-axiom and sorry-dependent counts remain zero. The two receipts remain separately bound to their exact commits: run `53086063913` → `8acd98e1aae8214168cad04b1245e34f4e8a7744`; run `53090239095` → `e8328bbe5e87eb9ea41d9a24db42788ece139618`.


## Non-fixed coordinate theorem: first build failure and guard-representation correction

Failed candidate source commit: `eae2518164f0ab263968f78ddb3a2f427e12b923`.

Formal Verification Attestation run: `53092329381`.

- The pinned Lean toolchain and pinned Mathlib environment loaded.
- The build reached the declared-root compilation stage. The other declared roots built; `TSCP.Formal.DEEPALI.Radix2DITSwap` failed in the new non-fixed coordinate theorem's preservation cases.
- The failed goals were the identity-step branches at the higher member of the reversal pair, in each orientation.
- Kernel dependency audit, expected-gaps gate, SHA evidence, attestation, and receipt generation did not run. This candidate therefore has no formal receipt.
- The failure is recorded as a **guard-representation/elaboration gap**, not a mathematical counterexample: the local proof had a negated guard expressed through `reverseBitsFin`, while the unfolded conditional in `reverseBitsSwapStep` is expressed through `reverseBitsSpec`.

The public theorem statement and its mathematical decomposition were unchanged. The correction explicitly transports the false guard through the actual source lemma:

```lean
@[simp] theorem reverseBitsFin_val (bits : Nat)
    (input : Fin (2 ^ bits)) :
    (reverseBitsFin bits input).val =
      reverseBitsSpec bits input.val := rfl
```

At both higher-member identity cases, the proof now derives the corresponding `¬ j.val < reverseBitsSpec bits j.val` (or the analogous fact at `i`) with `simpa only [reverseBitsFin_val]`, then simplifies the unfolded guarded step using that exact proposition. The rewrite orientation was checked in the source: `.val` of `reverseBitsFin` rewrites to `reverseBitsSpec`.

Corrected source commit: `b1368d7b8baf0982ac8ab32cd89332c1dc42f46a`.

Rerun:
- Formal Verification Attestation: `53094627456` — pending at last observation, still installing the pinned Lean toolchain; build/audit not yet observed.
- DEEP-ALI Staging Verification: `53094627439` — PASS.
- Verify Receipts: `53094627442` — PASS.
- Rust Prover Server: `53094627451` — formatting, Clippy, and debug workspace tests passed; release-mode workspace tests were still running at last observation.

The earlier fixed-point and fold receipts remain valid only for their own exact source commits. This failed candidate does not alter or invalidate those prior receipt scopes. The corrected candidate's expected theorem classification, constant count, source census, no-`sorryAx`/no-project-axiom result, and receipt SHA binding remain **unverified** until run `53094627456` completes.



## Non-fixed coordinate theorem: second build failure and explicit conditional reduction

The corrected candidate at `b1368d7b8baf0982ac8ab32cd89332c1dc42f46a` was tested by Formal Verification Attestation run `53094627456` and **failed**. The complete Lean dependency build succeeded (8,698 jobs were replayed/built in the affected dependency stage), but the target `TSCP.Formal.DEEPALI.Radix2DITSwap` did not compile. The only reported errors in that file were:

- line 315:22 — `simp made no progress`;
- line 348:22 — `simp made no progress`.

The log shows that the attempted simplifier invocation did not make progress in either higher-member identity branch. Therefore the previous source-level expectation that `simp [reverseBitsSwapStep, hspec]` would close the conjunction was not confirmed. No kernel dependency audit, expected-gaps gate, SHA evidence, attestation, or formal receipt was generated for `b1368d7`.

The source was then revised in commit `c2bb7b7c91a43bdd8aee4a1b1f3db284ce36ca0e`. Both branches now use the more explicit reduction:

```lean
constructor <;> simp only [reverseBitsSwapStep, reverseBitsFin_val, if_neg hspec]
```

This explicitly unfolds the step, rewrites the reversal-coordinate value into the `reverseBitsSpec` representation, and applies the exact negated guard to the conditional. This is a **candidate proof-script correction only** until Lean confirms it; it is not yet evidence that either goal closes.

For commit `c2bb7b7`:
- DEEP-ALI Staging Verification `53097043865`: PASS.
- Verify Receipts `53097043804`: PASS.
- Rust Prover Server `53097043789`: in progress at the last observation.
- Formal Verification Attestation: no run associated with this push was returned by the workflow-run lookup. The formal build, kernel audit, expected-gaps gate, and receipt are therefore still **not observed** for `c2bb7b7`.

A draft work-record PR was opened as #136. It is not merged. Its base comparison reports 194 commits and 38 changed files, so the PR is not to be treated as a narrowly scoped review diff or merge candidate; no merge/release/tag action is authorized or implied.

The failed `eae2518` and `b1368d7` runs remain separate failed evidence entries with no receipts. Earlier successful receipts remain bound only to their exact source commits. `HOLD — SOUNDNESS OPEN` remains in force.


### Exact guard propositions for the explicit-reduction candidate

The source at `c2bb7b7c91a43bdd8aee4a1b1f3db284ce36ca0e` was inspected directly. The two local facts have these exact elaborated proposition shapes as written:

- Higher member in the `i.val < j.val` orientation: `hspec : ¬ j.val < reverseBitsSpec bits j.val`.
- Higher member in the `j.val < i.val` orientation: `hspec : ¬ i.val < reverseBitsSpec bits i.val`.

The corresponding unfolded step guards are respectively `j.val < (reverseBitsFin bits j).val` and `i.val < (reverseBitsFin bits i).val`. By the source theorem `reverseBitsFin_val`, their right-hand sides rewrite to `reverseBitsSpec bits j.val` and `reverseBitsSpec bits i.val`; therefore the proposition shapes match the supplied `if_neg hspec` rewrite after that rewrite is applied. There is no remaining argument-order or outer-index mismatch in the written propositions. The proof still requires compiler confirmation that the simp invocation applies the rewrite and closes the coordinate equalities.

The three-attempt history is now explicitly distinguished:
1. `eae2518`: ordinary `simp [reverseBitsSwapStep, hspec]` failed in the identity branches.
2. `b1368d7`: the same simplifier plus the rewrite `reverseBitsFin_val` still failed with `simp made no progress` at both branches.
3. `c2bb7b7`: changes the reduction mechanism to `simp only [reverseBitsSwapStep, reverseBitsFin_val, if_neg hspec]`; this is the first candidate that supplies the false-conditional rewrite explicitly. It is not yet formally verified.

For `c2bb7b7`, the Rust Prover Server run `53097043789` completed successfully, and the staging/receipt-check workflows `53097043865` and `53097043804` completed successfully. The GitHub workflow-run lookup for the `pull_request` event and the combined commit status returned no formal-attestation run/check for this SHA. Thus no formal Lean build, kernel audit, or receipt has yet been observed for `c2bb7b7`; do not infer one from the other passing workflows. The exact hspec shapes above are source inspection, not compiler evidence.

PR #136 remains draft and unmerged. Its comparison against `master` spans 194 commits and 38 files; any future merge-readiness review must be separate from the formal soundness gate. No merge, release, tag, or soundness promotion has occurred.


## Non-fixed coordinate theorem: consolidated identity-branch attempt history

The public statement of `reverseBitsSwapLoop_nonfixed_coordinate` has remained unchanged across the successive identity-branch proof-script attempts. In particular, every candidate retained the same conclusion:

```lean
reverseBitsSwapLoop bits state i =
  state (reverseBitsFin bits i)
```

The failures below are therefore recorded as proof/elaboration failures in the two identity branches, not as changes to the theorem statement or evidence of a mathematical counterexample.

Chronology (source commits abbreviated):

1. `eae2518` — initial ordinary-simp attempt; formal run `53092329381` failed in the two identity branches.
2. `b1368d7` — supplied the guard in `reverseBitsSpec` form using `reverseBitsFin_val`; formal run `53094627456` failed with `simp made no progress` at both identity branches.
3. `c2bb7b7` — used `simp only [reverseBitsSwapStep, reverseBitsFin_val, if_neg hspec]`; formal run `53097096853` failed while attempting the guard conversion.
4. `44d7998` — used direct `if_neg hguard` in `simp only [reverseBitsSwapStep, if_neg hguard]`; formal run `53098325055` failed with `simp made no progress` at both identity branches.
5. `92ebff4` — returned to ordinary `simp [reverseBitsSwapStep, hguard]`; formal run `53099997034` failed with `simp made no progress` at both identity branches. Its compiler output exposed the exact mismatch: the local hypothesis was `hguard : ¬ ↑j < ↑(reverseBitsFin bits j)`, while the unfolded conditional guard was expressed as `↑j < reverseBitsSpec bits ↑j` (and analogously for `i`).
6. `c930bbb` — explicitly derives `hguardSpec` using `change` and `exact hguard`, aligning the proposition with the unfolded `reverseBitsSpec` guard before simplification. This is the current candidate; it has not yet reached the Lean build stage at the time of this record update.

The sequence above includes the intermediate `44d7998` candidate as well as the five principal attempts previously summarized in discussion. All six attempts target the same two identity-branch locations; the theorem statement and intended mathematical decomposition are unchanged.

### Current candidate: exact mechanism and pending CI

At `c930bbb04d6b0268c71634470936d137edef621a`, each identity branch contains the explicit conversion:

```lean
have hguardSpec : ¬ j.val < reverseBitsSpec bits j.val := by
  change ¬ j.val < (reverseBitsFin bits j).val
  exact hguard
constructor <;> simp [reverseBitsSwapStep, hguardSpec]
```

The other orientation uses `i` in the corresponding positions. The conversion relies on the definitional equality represented by `reverseBitsFin_val`; unlike the earlier attempts, it does not ask `simp` to discover the representation alignment.

Two formal-attestation runs have now been observed for this exact commit:

- Pull-request run `53101183952`, run number 120.
- Push run `53101177263`, run number 119.

At the latest observation both runs were still in progress, fetching the pinned dependencies. Neither had reached the fifteen-root Lean build. No compiler success or failure is yet established for `c930bbb`; no kernel audit, expected-gaps result, SHA evidence, attestation, or receipt is yet established for it. Other completed supporting workflows are not substitutes for this formal result.

If the current candidate again fails with `simp made no progress`, the next targeted candidate should use a direct conditional rewrite with the aligned proposition, e.g. `rw [reverseBitsSwapStep, if_neg hguardSpec]` (or unfold the step first and then apply `if_neg`). This is a reserved next step, not a change already made to `c930bbb`. If the failure is different, diagnose from the new compiler goal rather than assuming the old guard mismatch persists.

### Unused simp-argument observation

The compiler warning at `Radix2DITSwap.lean:61:36` reports that the simp argument `swapAt` is unused. This warning is separate from the non-fixed theorem's two identity-branch failures. It should be reviewed after the current candidate's build result: inspect the relevant goal/proof state or remove the argument and confirm the lemma still compiles. The warning alone does not establish a soundness defect, but it is evidence that the simplifier may be closing that lemma through a route other than the one its author expected.

No receipt is claimed for `eae2518`, `b1368d7`, `c2bb7b7`, `44d7998`, `92ebff4`, or the still-pending `c930bbb` candidate. Earlier receipts remain bound only to their exact source commits. `HOLD — SOUNDNESS OPEN` remains in force.


## Clarification and superseding evidence: one root cause, tactic progression, and c930bbb result

The six source attempts are best read as **one diagnosed root cause with successive tactic-level attempts**, not six competing mathematical hypotheses.

The tactic/error progression is now recorded explicitly: `eae2518` ordinary `simp`; `b1368d7` simplification with the `reverseBitsFin_val` rewrite; `c2bb7b7` `simp only` with the unfolded value guard; `44d7998` direct `if_neg hguard` inside `simp only`; `92ebff4` ordinary `simp` with the `reverseBitsFin`-form guard; and `c930bbb` `simp` with an explicitly converted `hguardSpec`. The c930bbb failure was `simp made no progress` at both identity branches. These were not `rw` diagnostics. The new `017b3ae` candidate takes the next distinct step: expose the conditional with `change`, then use `split_ifs` to obtain branch hypotheses. From the first failure onward, the target was the mismatch between the guard as represented through `reverseBitsFin` and the conditional as elaborated through the corresponding finite-value expression. The theorem statement and intended single-selected-transposition argument did not change.

A direct inspection of the actual `c930bbb` commit diff supersedes the preceding mistaken description. The committed source **did** derive `hguardSpec` in each identity branch and then invoke `constructor <;> simp [reverseBitsSwapStep, hguardSpec]`. The two reported `simp made no progress` diagnostics (lines 315 and 349 in the failing build's source snapshot) are therefore consistent with the source: they came from those `simp` calls, not from `rw [if_neg hguard]`. The earlier claim that c930bbb used `change` plus `rw [if_neg hguard]` was incorrect and is withdrawn. The commit diff is the authoritative evidence.

Formal Verification Attestation results for `c930bbb04d6b0268c71634470936d137edef621a`:

- Push run `53101177263` (run 119): **FAIL**.
- Pull-request run `53101183952` (run 120): **FAIL**.
- Both completed the pinned toolchain/dependency setup and failed at the declared-root build of `TSCP.Formal.DEEPALI.Radix2DITSwap`.
- Exact diagnostics: line 315:22 and line 349:22, both `simp made no progress`.
- The other 8,697 dependency jobs completed successfully; the target module did not compile.
- Kernel audit, expected-gaps gate, SHA evidence, attestation, and receipt generation were skipped. No formal receipt exists for `c930bbb`.

The next candidate is `017b3aeaa02cdbb56c3579a636edfe3a5cbe13c5`. At each of the two identity-step goals, it replaces the `rw [if_neg hguard]` call with:

```lean
split_ifs with h
· exact (hguard h).elim
· rfl
```

This makes the conditional split explicit. The true branch is discharged propositionally by contradiction with the negated guard; the false branch is reflexive. This candidate is not verified until the formal workflow completes.

The push-triggered formal run associated with `017b3ae` is queued as run `53103197083` (run 126). No pull-request-triggered formal run was returned at the time of this record update. For the previous `c930bbb` runs, the workflow-run lookup was performed using that exact commit SHA and returned both event types. The available run/job summaries do not expose a checked-out SHA or PR merge SHA field, so this record does not claim an independent checkout-SHA comparison for the PR run. The push run is the authoritative event for source-commit receipt correspondence.

The unused `swapAt` simp-argument warning at line 61 remains a separate review item. `HOLD — SOUNDNESS OPEN` remains in force.

## Diagnostic refinement: function-level conditional

The prior framing as a guard-representation mismatch was incomplete. The `c930bbb` diff confirms that each identity branch already supplied `hguardSpec : ¬ P` in the same `reverseBitsSpec` form used by the unfolded conditional, yet `simp [reverseBitsSwapStep, hguardSpec]` still made no progress. The evidence therefore shows that guard alignment was necessary in earlier attempts but was not sufficient in the final simplifier attempt.

The relevant goal is a function equality, `(reverseBitsSwapStep bits current j) = current`. After exposing the definition, the conditional is at function type: `(if P then f else g) = current`. The more precise working diagnosis is that the simplifier did not perform the required reduction of this function-level conditional in that goal form; it is not justified to describe the c930bbb failure simply as inability to match the guard proposition. The `017b3ae` proof makes the split explicit with `change` followed by `split_ifs with h`, yielding the whole-function branch equalities directly. In the true branch, `(hguard h).elim` uses the negated guard against the branch hypothesis; in the false branch, `rfl` closes the identity equality.

In both `017b3ae` branches, the source first uses `change` to expose the conditional with guard `j.val < (reverseBitsFin bits j).val` (or the corresponding `i` expression), then calls `split_ifs`. Thus the branch hypothesis and `hguard` are stated against the same displayed proposition. The function-level equality is also convenient for later specialization: `congrFun hstep i` (equivalently, `hstep i`) supplies the pointwise step equality when needed.

At the latest poll, push formal run `53103197083` had completed pinned toolchain verification, dependency retrieval, and Mathlib cache retrieval, and had entered **Build all fifteen declared roots**. No build conclusion, kernel audit, or receipt was yet available. `HOLD — SOUNDNESS OPEN` remains in force.


## Compiler verdict and tactic correction: 017b3ae

The push-triggered formal run for exact source commit `017b3aeaa02cdbb56c3579a636edfe3a5cbe13c5` completed with failure: run `53103197083`, job `164440537339`. The pinned toolchain, dependency retrieval, and Mathlib cache steps passed. The fifteen-root build failed in `TSCP/Formal/DEEPALI/Radix2DITSwap.lean` at both identity branches:

- Lines 327–329: `split_ifs with h` emitted an unused-name warning for `h`; the following `(hguard h).elim` failed with `Unknown identifier h`; the final `rfl` reported no goals.
- Lines 365–367: the same three diagnostics recurred in the symmetric branch.

This is not a positive-versus-negative branch-order/type mismatch: the reported failure is that this tactic invocation did not bind an identifier named `h` in the resulting branch context. The build stopped before the kernel audit, expected-gaps gate, SHA evidence, attestation, and receipt. No receipt exists for `017b3ae`.

The failure does not invalidate the deeper retrospective diagnosis of the earlier six attempts. The `c930bbb` source already aligned the guard proposition and still received `simp made no progress`; that behavior is consistent with the simplifier failing to decompose/reduce the function-level conditional even when its guard was correctly represented. Guard representation was an earlier symptom, not the complete root cause. The `017b3ae` attempt then moved to explicit splitting, but introduced a separate tactic-binder error. These are distinct failure classes within the same identity-step proof obligation.

## Current candidate: 9b4f96d

Commit `9b4f96dec7e3c99e7ceb3cc288b34b0315c99f65` supersedes the failing `split_ifs with h` blocks with direct rewrites `rw [if_neg hguard]` in both identity branches. The same commit also clarifies that the finite-fold pointwise semantics theorem does not, by itself, discharge refinement to Rust machine-word and mutable-slice operations.

For `9b4f96d`:
- Push formal run `53103755222`, job `164442259526`, is in progress; at the last poll it was still in runner disk preparation, before toolchain setup and the fifteen-root build.
- DEEP-ALI Staging Verification run `53103755213`, job `164442265249`, passed formatting, Clippy, and workspace tests.
- Verify Receipts run `53103755188` passed.
- Rust Prover Server run `53103755220` was still in progress at the last workflow listing.

The successful DEEP-ALI job belongs to the `9b4f96d` push workflow; it is not to be described as a rerun of the cancelled job on the earlier `017b3ae` workflow. Keep job-level reruns, workflow-run IDs, and source commit SHAs distinct in future evidence.

No theorem census or receipt result is available yet for `9b4f96d`. Expected census, if the only top-level declaration delta from the fixed-point baseline is the non-fixed theorem, is 1,072 audited constants and 50 classical declarations, with zero project axioms and zero sorry-dependent declarations. Treat that as a prediction only; inspect actual audit output before accepting it.

`HOLD — SOUNDNESS OPEN` remains in force.


## Superseding exact-source receipt: 9b4f96d

The push-triggered formal verification for source commit `9b4f96dec7e3c99e7ceb3cc288b34b0315c99f65` completed successfully as run `53103755222` (run 133), job `164442259526`. This supersedes the earlier pending-status entries for `9b4f96d`.

Receipt facts:
- Branch: `staging/proving-system-completion-2026-12-31`
- Lean: `4.33.0-rc2`; Mathlib: `51e6992efd06126df61a496bebf8f49482a4e129`
- All fifteen declared roots: PASS.
- Kernel audit: 1,075 environment constants; 157 source theorem declarations.
- Classification: 50 clean, 56 foundational-only, 51 classical, 0 project-axiom-dependent, 0 sorry-dependent.
- Expected-gap gate: PASS; no undeclared, renamed, or missing axiom dependencies.
- `reverseBitsSwapLoop_correct` is present in the audit and classified classical with dependencies `propext`, `Classical.choice`, and `Quot.sound`. Do not describe it as constructive or as having no foundational dependencies.
- Attestation uploaded to Rekor: https://github.com/Cartilage-Stairwells/tscp-anchor/attestations/89696313
- Receipt artifact ID: `18387138033`; archive SHA-256: `fbaf54057c3c1471b20d5b2bf923b185a731be7543b10a79111cbc61f9143173`.

The PR-triggered run 134 also passed, but its receipt identifies the PR merge-reference commit `a0dfc7ff0b58ee6510a85e9a10cc993001b0a8a0`. Run 133 is the source-commit receipt and is authoritative for the `9b4f96d` branch head.

The current branch head has since advanced to `47636ed471e1f3bc68dfa8658407264fa7c7747b` through a documentation-only commit. Direct readback confirms the `Radix2DITSwap.lean` blob is unchanged from `9b4f96d`; therefore the verified formal source bytes are unchanged. The receipt does not attest the later documentation bytes. PR #136 remains OPEN / DRAFT / UNMERGED.

The `017b3ae` `split_ifs with h` attempt is conclusively failed by its compiler diagnostics (unused name `h`, then `Unknown identifier h`, followed by no goals) and is not the accepted proof. The current source restores the direct `rw [if_neg hguard]` form that passed at `9b4f96d`. The unused simp arguments in this file were removed, and the module comments now distinguish the finite-fold permutation theorem from the still-open Rust machine-word and mutable-slice refinement.

The next formal obligation is not yet the butterfly proof: first connect the existing arbitrary-width `reverseBitsLoopBitVec_zero_eq_spec` result to the actual Rust `usize` word width, then refine the mutable-slice swap loop to the finite fold. Only after those bridges should butterfly-stage correspondence be treated as implementation-bound.

`HOLD — SOUNDNESS OPEN` remains in force. This receipt proves the listed Lean roots and audited dependencies; it does not establish the full Rust implementation correspondence, FFT/DEEP-ALI soundness, or production readiness.


---

## 4. Word-width-backed swap-fold proof correction and receipt — 2027-01-01 UTC

This entry preserves the failed proof attempts and the final accepted correction. No theorem statement was weakened, no expected gap was added, and no axiom or `sorry` was introduced.

### Failed candidate: `12092d082116c2380e4abab697e61635d942c284`

The first word-backed swap-fold proof used `simp` to try to identify the word-backed step with the canonical step and then simplify the two folds directly.

The compiler diagnostics showed:
- The step theorem's right-hand side remained folded behind `reverseBitsSwapStep`; after simplification the goal was visibly an expression equal to itself, but the proof script did not close it.
- The fold theorem attempted to rely on a pointwise step theorem while the step functions were arguments to `List.foldl`. The simplifier did not lift that pointwise equality to function equality.

The failed run is retained as a failed source candidate. It is not a verified proof.

### Intermediate candidate: `1bcc89f78425fa6706e79e62c6d5f2256c85aac6`

The next proof made the fold congruence explicit, but its first version still left the identical step goal open and failed to infer the implicit element type `α` for the step-function equality. The diagnostics were at `Radix2DITSwap.lean` lines 412 and 430.

### Accepted correction: `cf5f5fbaf0795226100f7121b2f8c539e23a5816`

The accepted proof makes both obligations explicit:
- The step equality unfolds `reverseBitsSwapStepWord` and `reverseBitsSwapStep`, rewrites `reverseBitsFinWord_eq_reverseBitsFin` and `reverseBitsFin_val`, then closes any residual definitional equality with `rfl`.
- The fold proof states the step-function equality with explicit `(α := α)`, proves it by `funext current i`, changes the target to the two corresponding `List.foldl` expressions, and rewrites the left fold's step function by the established equality.

This is a proof-structure correction, not a change to the theorem statement or the implementation model.

### Final formal result

Formal Verification Attestation run `53107256772` completed successfully for exact source commit `cf5f5fbaf0795226100f7121b2f8c539e23a5816`:
- All 15 declared roots passed.
- 162 source theorem declarations classified.
- 1,086 environment constants audited.
- 50 clean, 56 foundational-only, 56 classical.
- Zero project axioms and zero `sorry` dependencies.
- Kernel-level census reconciled with `audit/expected-gaps.json`.
- Rekor attestation: https://github.com/Cartilage-Stairwells/tscp-anchor/attestations/89702458
- Receipt artifact ID: `18389215798`; receipt ZIP SHA-256: `07fb57cf2a27f07fc2aed2defd0516ff7170e7a12db9ab32b117385c11ff2844`.

The new declarations are `reverseBitsSwapStepWord`, `reverseBitsSwapLoopWord`, `reverseBitsSwapStepWord_eq_reverseBitsSwapStep`, `reverseBitsSwapLoopWord_eq_reverseBitsSwapLoop`, and `reverseBitsSwapLoopWord_correct`. They compose the previously verified word-width loop and bounded finite-index theorem with the existing finite swap-fold correctness result.

The current branch head is a documentation-only successor; direct readback confirms the verified `Radix2DITSwap.lean` blob remains unchanged. The receipt remains bound to source commit `cf5f5fbaf0795226100f7121b2f8c539e23a5816`.

**Disposition:** the word-width-backed finite swap-fold model is formally verified. The Rust `usize`/trailing-zero bridge, mutable-slice/array-state refinement, and butterfly-stage correspondence remain open. DIT-01 remains **OPEN — RUST DIT CORRESPONDENCE UNPROVEN**; overall status remains **HOLD — SOUNDNESS OPEN**.
