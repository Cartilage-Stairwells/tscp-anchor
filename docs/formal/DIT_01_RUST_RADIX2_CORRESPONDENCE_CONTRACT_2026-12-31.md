# DIT-01 — Rust radix-2 inverse-FFT correspondence contract

**Status:** DESIGN / NOT A PROOF  
**Target branch:** `staging/proving-system-completion-2026-12-31`  
**Reference source commit:** `222d8f08d86b1bc2051bf34963e50ad76f2f2f07`  
**Rust implementation:** `crates/oracle-layer/src/fft.rs`, blob `c34b70e43ca775d09bc8e7bd92c6af4420b3ee28`  
**Formal specification:** `TSCP/Formal/DEEPALI/InverseFFT.lean`, blob `c976ae5806b7f44a42a9d18118cad1aada0005aa`

This document fixes the correspondence target before adding proof code. It is deliberately documentary: it adds no Lean declarations and makes no claim that the Rust loop has been formally verified.

## 1. Exact Rust behavior in scope

For input length (n), `Radix2Interpolator::ifft(evals, omega)`:

1. asserts that (n) is a power of two;
2. computes `omega_inv = omega.inverse()`;
3. copies `evals` into mutable vector `a`;
4. calls `fft_in_place(&mut a, omega_inv)`;
5. computes the field inverse of (n);
6. multiplies every output entry by that inverse.

The in-place routine returns immediately for (n \le 1). Otherwise it:
- computes `log_n = n.trailing_zeros()`;
- swaps positions (i) and `reverse_bits(i, log_n)` when the latter is greater;
- iterates stage lengths (L=2,4,\ldots,n);
- sets `omega_len = omega^(n/L)`;
- for each block and (0\le k<L/2), replaces the pair ((u,v)) with ((u+w_kv,u-w_kv)), where (w_k=\text{omega_len}^k).

The correspondence target uses the *inverse* root supplied to the in-place transform. If the caller's forward-domain root is (omega), the transform root is (ho=\omega^{-1}).

## 2. Mathematical target

For an evaluation vector (y_0,\ldots,y_{n-1}) sampled in natural order at (1,\omega,\ldots,\omega^{n-1}), the output coefficient at index (j) must be

\[
c_j=n^{-1}\sum_{k=0}^{n-1} y_k\,\omega^{-jk}.
\]

The existing `InverseFFT.lean` proves this closed-form inverse-DFT identity under an abstract exact-order root hypothesis and a nonzero field cast for (n). DIT-01 must prove that the imperative permutation-and-butterfly algorithm computes the same sum with (ho=\omega^{-1}), before the final (n^{-1}) scaling.

## 3. Bit-reversal model

Let (n=2^m). Define `rev_m(i)` as reversal of the (m) low-order binary digits of (i), for (0\le i<n).

Required lemmas:

- **Range:** (0\le\operatorname{rev}_m(i)<2^m).
- **Involution:** (\operatorname{rev}_m(\operatorname{rev}_m(i))=i).
- **Permutation:** the map (i\mapsto\operatorname{rev}_m(i)) is a bijection on ([0,2^m)).
- **Implementation correspondence:** the Rust loop in `reverse_bits` returns `rev_m(i)`; the proof must model its bounded shift/bit extraction loop, not merely assume a library bit-reversal primitive.
- **Swap-loop result:** swapping only when (j>i) realizes the full permutation, using involution to show each transposition is paired and no position is moved twice.

The Lean model may use natural-number bit operations or a fixed-width digit representation, but it must state the relation to the Rust `usize` arithmetic and the supported bound. The current Rust caller asserts only power-of-two length; the BabyBear caller separately constrains supported sizes. Do not silently identify machine-word arithmetic with unbounded naturals.

## 4. Stage invariant

The useful invariant is stated after (s) completed butterfly stages, where (0\le s\le m), and the current stage block length is (L=2^s).

Write (b) for a block index, (0\le b<2^{m-s}), and (j) for an in-block output index, (0\le j<2^s). After bit reversal and the first (s) stages, the array entry at (bL+j) should equal

\[
A_s(b,j)=
\sum_{r=0}^{2^s-1}
 y_{\,r\,2^{m-s}+\operatorname{rev}_{m-s}(b)}
 \;\rho^{\,rj\,2^{m-s}}.
\]

This formula is the radix-2 decomposition of the DFT. At (s=0), it reduces to the bit-reversed input placement. At (s=m), there is one block and it becomes

\[
A_m(0,j)=\sum_{r=0}^{n-1} y_r\rho^{rj},
\]

which is the unnormalized inverse-root DFT.

The stage transition must be proved from the pair update. For the next stage, split the (r)-sum into even and odd (r), apply the induction hypothesis to the two child blocks, and combine them with the stage twiddle. The twiddle identity required at stage (s+1) is

\[
(\rho^{n/2^{s+1}})^k=\rho^{k\,2^{m-s-1}}.
\]

The proof must track index arithmetic explicitly; an informal statement that the loop is “standard Cooley–Tukey” is not a correspondence proof.

## 5. Loop-control correspondence

The Lean model must separately justify:

- `n.trailing_zeros()` equals (m) for positive power-of-two (n=2^m);
- the `len <<= 1` sequence visits exactly (2,4,\ldots,2^m), with no overflow under the supported bound;
- `half = len / 2`;
- `start += len` partitions ([0,n)) into disjoint blocks;
- the inner (k)-loop visits exactly the first half of each block;
- all array reads/writes stay within bounds;
- each butterfly uses the old pair values (u,v), not one value already overwritten by the other assignment.

The final item is represented by a simultaneous pair update in the mathematical model.

## 6. Composition with the existing inverse-DFT theorem

Once the DIT theorem is established, the proof chain is:

1. `reverse_bits` loop = mathematical bit-reversal permutation.
2. `fft_in_place(a, rho)` = `forwardDFT n rho a` in natural output order.
3. With `rho = omega⁻¹`, output (j) is (\sum_k y_k\omega^{-jk}).
4. The Rust normalization loop multiplies each coefficient by (n^{-1}).
5. Therefore the Rust `ifft` output equals `inverseDFTCoeff n omega y`.
6. For `interpolate_subgroup`, the caller's `primitive_root(n)` and the field's nonzero normalization obligation must be discharged separately.
7. The polynomial coefficient-recovery theorem then gives the intended interpolation result when the input evaluations are those of a degree-(<n) polynomial.

No step may be skipped by appealing to the comments or tests in the Rust source.

## 7. Independent field obligations (not discharged here)

The live caller `crates/prover-server/src/deep_ali_fri.rs::primitive_root` constructs

\[
g=31,\qquad \omega_n=g^{(p-1)/n}
\]

in BabyBear, with (p=2013265921=15\cdot2^{27}+1). The lockfile pins `p3-baby-bear`, `p3-field`, and `p3-dft` to 0.6.1.

Separate field proof obligations:

- prove (p) prime (or establish the exact field construction through the pinned implementation);
- prove (31) has multiplicative order (p-1), with the prime-factor tests for (p-1);
- derive exact order (n) for every supported power-of-two (n\le2^{27});
- show the field cast of every supported (n) is nonzero, so the normalization inverse exists;
- connect the Rust `from_u64`, `exp_u64`, `inverse`, and `ORDER_U32` operations to the formal field terms.

The generic `IsPrimitiveRoot` hypothesis in `InverseFFT.lean` does not establish any of these implementation facts.

## 8. Acceptance criteria

DIT-01 is complete only when all of the following are true:

- Lean definitions model the Rust bit-reversal and stage loops, including finite-index bounds.
- The bit-reversal implementation and swap loop are proved equivalent to the permutation model.
- The stage invariant is proved by induction over the exact stage sequence.
- The final unnormalized output is proved equal to the inverse-root DFT.
- Normalization is proved equal to multiplication by the field inverse of (n).
- The module is imported by both the declared Lean root list and the kernel-level audit.
- CI builds every declared root, the audit reports zero project axioms and zero sorry-dependent declarations, and the expected-gaps gate passes.
- The receipt and attestation are retained with exact commit and artifact digests.

Until those gates pass, disposition remains **OPEN — RUST DIT CORRESPONDENCE UNPROVEN**.


---

## 9. Append-only verification checkpoint — 2026-12-31 / commit `cdc7183`

This section records the CI result without changing the acceptance criteria above.

**Verified source state**
- Repository: `Cartilage-Stairwells/tscp-anchor`
- Branch: `staging/proving-system-completion-2026-12-31`
- Commit: `cdc71837fb281389c069a3eb670225bdbb212270`
- Added declarations in `TSCP/Formal/DEEPALI/Radix2DITSwap.lean`: `reverseBitsSwapStep_injective` and `reverseBitsSwapLoop_injective`.
- The loop theorem establishes injectivity/reversibility of the finite ascending-index fold. It does **not** establish the fold's pointwise equality with `reverseBitsFin`.

**CI result — all four workflows passed**
- `TSCP Verification Attestation`: run `53074684061`, PASS.
- `Rust Prover Server`: run `53074684048`, PASS (formatting, Clippy, debug workspace tests, release workspace tests).
- `DEEP-ALI Staging Verification`: run `53074684000`, PASS.
- `Verify Receipts`: run `53074684012`, PASS.

The formal attestation built all fifteen declared roots, including `TSCP.Formal.DEEPALI.Radix2DITSwap`. It then audited **1,066 TSCP-prefixed constants** from the elaborated Lean environment. The source-declaration census reconciled with the audited environment and the expected-gaps gate passed. The checked-in manifest at this commit has `sorryAx_allowed: []` and `project_axioms: {}`; consequently the passing G1/G2 gates establish no `sorryAx`-dependent or TSCP project-axiom-dependent theorem/definition/axiom declarations in this audited scope. This statement is limited to the declared roots and audit implementation at this commit.

**Retained evidence**
- Verification artifact ID: `18376190082`
- Artifact: `tscp-verification-receipt-cdc71837fb281389c069a3eb670225bdbb212270`
- Uploaded artifact SHA-256: `456e56bcdc975d1e8ef4f09d3e72ea97ce1c329ede2ed94e20288c3fe4672403`
- Build-provenance attestation: [GitHub attestation 89632983](https://github.com/Cartilage-Stairwells/tscp-anchor/attestations/89632983)
- Sigstore transparency entry: [Rekor log index 4682998270](https://search.sigstore.dev?logIndex=4682998270)
- Formal source SHA-256 values were emitted into the retained artifact; the `Radix2DITSwap.lean` digest recorded by the workflow was `b50a113db6c5b9ad55827a37caa53164ba2d51a25bdfaa45f64ab8537331a4b7`.

**Clarified remaining obligations**
1. Prove `reverseBitsSwapLoop` pointwise equals the `reverseBitsFin` permutation. Injectivity alone is insufficient.
2. Bridge the fixed-width Lean loop to Rust's actual `usize` width, `n.trailing_zeros()`, and the power-of-two slice-length bound. The current `reverseBitsLoopBitVec_eq_bitVecReverse` theorem models a word whose width equals the number of reversal steps; it is not yet the full `usize` correspondence.
3. Prove the butterfly-stage invariant and exact loop-control/bounds correspondence.
4. Connect the completed unnormalized transform to `InverseFFT.lean`, then discharge the BabyBear root-construction and normalization implementation obligations.

**Disposition:** the formal corpus/audit gates are green at `cdc7183`; DIT-01 remains **OPEN — RUST DIT CORRESPONDENCE UNPROVEN**. Overall TSCP disposition remains **HOLD — SOUNDNESS OPEN**. No merge, release, tag, or soundness promotion occurred.


---

## 10. Swap-pair selection lemma inventory

A source review at the staging head confirms that the finite reversal model already proves more than injectivity of the individual step:

- `reverseBitsFin_involutive`: the finite reversal map is an involution.
- `reverseBitsFin_pair_selection_exactly_once`: for a non-fixed index, exactly one of the two members of its reversal pair satisfies the strict ascending-index guard.
- `reverseBitsSwapStep_left`, `reverseBitsSwapStep_right`, and `reverseBitsSwapStep_other`: a selected step exchanges the two pair values and leaves every other coordinate unchanged.
- `reverseBitsSwapStep_involutive` and `reverseBitsSwapLoop_injective`: each guarded step and the complete finite fold are reversible/injective.

These are compiled in the passing fifteen-root CI build recorded in section 9. They close the *local pair-selection* obligation at the finite mathematical-model level. They do not yet prove the global fold action.

**Remaining proof gap, stated precisely:** show that the composition
`(List.finRange (2 ^ bits)).foldl (reverseBitsSwapStep bits) state`
maps every output coordinate `i` to the original coordinate `reverseBitsFin bits i`. The proof must account for all intervening fold iterations, not just the two candidate indices. A viable next decomposition is:
1. establish that a guarded step at index `k` leaves coordinate `i` unchanged whenever `k ≠ i` and `k ≠ reverseBitsFin bits i`, using reversal involution;
2. use pair-selection uniqueness to identify the single effective transposition affecting coordinate `i`;
3. lift that coordinate-local fold invariant over `List.finRange`.

Do not mark the permutation theorem complete until the coordinate-local fold lemma itself compiles and the full theorem is derived from it.

**No new proof claim is introduced by this inventory.** This is a source-level proof-obligation refinement only; the prior CI result remains attached to commit `cdc7183`, not to this documentation-only commit.


---

## 11. Append-only verification checkpoint — 2027-01-01 / commit `4fcc72a124608759cb681be7e0f45a165403c11e`

This checkpoint records the corrected coordinate-preservation proof and its exact CI evidence. It does not change the DIT-01 acceptance criteria or close the global permutation obligation.

**Verified source state**
- Repository: `Cartilage-Stairwells/tscp-anchor`
- Branch: `staging/proving-system-completion-2026-12-31`
- Commit: `4fcc72a124608759cb681be7e0f45a165403c11e`
- Corrected the no-swap branch normalization in `reverseBitsSwapStep_preserves_coordinate`; added/retained `reverseBitsSwapFold_preserves_coordinate`.
- Lean toolchain: `4.33.0-rc2`; Mathlib pinned at `51e6992efd06126df61a496bebf8f49482a4e129`.

**CI result — all four workflows passed**
- Formal verification attestation: run `53076973041`, PASS; all fifteen declared roots built, kernel-level dependency audit completed, expected-gaps gate passed, evidence attested and receipt uploaded.
- Rust Prover Server: run `53076972978`, PASS; formatting, Clippy, debug workspace tests, and release workspace tests passed.
- DEEP-ALI Staging Verification: run `53076972986`, PASS.
- Verify Receipts: run `53076972989`, PASS.

**Formal audit result**
- 1,068 TSCP-prefixed environment constants audited.
- Source theorem census: 152 declarations — 50 clean, 54 foundational-only, 48 classical, 0 project-axiom-dependent, 0 sorry-dependent.
- Environment contained 0 project axioms.
- Source census reconciled with the elaborated environment; the expected-gaps gate passed.
- These results are scoped to the fifteen declared roots, pinned toolchain/dependencies, audit implementation, and exact commit above. The 48 classical declarations remain explicitly classified as classical; this is not a claim that all theorems are constructive.
- Build completed successfully (8,698 jobs). The swap module compiled.

**Retained evidence**
- Workflow artifact ID: `18375524430`
- Artifact name: `tscp-verification-receipt-4fcc72a124608759cb681be7e0f45a165403c11e`
- Artifact archive SHA-256: `d56d18dbdff35c01304f658521e1c16c86a114217f30734724ad344307ae491a`
- Formal receipt's `Radix2DITSwap.lean` source SHA-256: `d0c1924f53b0279afb29f3b97729dbe1759119fbb33d185f811f2d1dad550e4a`
- Receipt reports generated working-tree entries `.lake/config/0/lakefile.olean.trace` (modified), `audit-output.txt` (untracked), and `receipt.md` (untracked); these generated artifacts are not represented as clean-tree evidence.

**Remaining proof obligations**
1. The new fold-preservation lemma is compiled, but it applies only when all listed indices avoid both the coordinate and its reversal partner. It is not the full `List.finRange` pointwise permutation theorem.
2. Prove `reverseBitsSwapLoop` maps every coordinate `i` to the original coordinate `reverseBitsFin bits i`.
3. Complete the Rust `usize`/slice-length/loop-control correspondence, butterfly-stage invariant, and inverse normalization/root-construction bridges listed in sections 3–7.

**Disposition:** formal corpus and audit gates are green at this exact commit. DIT-01 remains **OPEN — RUST DIT CORRESPONDENCE UNPROVEN**; overall status remains **HOLD — SOUNDNESS OPEN**. No merge, release, tag, or soundness promotion occurred.


---

## 12. Append-only caller-boundary finding — 2027-01-01

A source inspection distinguished the bounded DEEP-ALI→FRI route from the legacy/unbounded route. This is a newly recorded implementation precondition gap, not a code change.

**Bounded route evidence**
- `domain_shape_ok(n)` requires `n >= 2`, `n.is_power_of_two()`, and `n.trailing_zeros() <= MAX_TWO_ADICITY`.
- `MAX_TWO_ADICITY = 27`.
- `codeword_domain_for` returns a size only when `domain_shape_ok` accepts the derived codeword domain.
- The bounded prover derives its domain through `codeword_domain_for`; the verifier repeats the field-shape admission before canonical-domain allocation.

**Unbounded route finding**
- `deep_ali_fri_prove` derives `n = quotient_coeffs.len().next_power_of_two().max(2)`, pads to that length, then calls `primitive_root(n)`, `Radix2Interpolator::fft`, and `two_adic_domain(n)`.
- This route does not call `domain_shape_ok` or otherwise enforce `n <= 2^{27}` before deriving the root and allocating the domain.
- `primitive_root` documents the (2^{27}) ceiling but enforces only `debug_assert!(n.is_power_of_two() && n >= 2)`; that assertion does not enforce the field ceiling and is absent in release builds.
- Consequently, the (2^{27}) field-domain bound is established for the bounded route, not for every caller of the shared FFT implementation. The unbounded route's supported-input precondition is not established by this source path.

**Required resolution before claiming end-to-end correspondence**
1. Establish and enforce a trusted input/domain bound for `deep_ali_fri_prove`, or prove that all reachable callers supply a quotient length whose padded domain is at most (2^{27}).
2. Include the bound in the Rust-to-Lean theorem assumptions; do not infer it from a comment or debug assertion.
3. Preserve the distinction between a proof of the generic FFT routine under a stated precondition and proof that each production caller satisfies that precondition.

No crypto-behavior change was made. Any change to admission/rejection behavior remains subject to the existing explicit-authorization rule.

**Disposition:** the bounded caller has an inspectable (2^{27}) field-shape gate. The unbounded caller has an open caller-boundary obligation. DIT-01 remains **OPEN — RUST DIT CORRESPONDENCE UNPROVEN**; overall status remains **HOLD — SOUNDNESS OPEN**.


---

## 13. Source-level DIT loop-control decomposition — 2027-01-01

Inspected `crates/oracle-layer/src/fft.rs` at the staging head (source blob `4d20508c3ff2d3dcdd979193aace1d0cb338214d`). This records the exact imperative loop obligations for the future Lean model.

**Entry and bit-reversal loop**
- `fft` asserts `n.is_power_of_two()`; `fft_in_place` returns immediately for `n <= 1`.
- For `n >= 2`, `log_n = n.trailing_zeros()`, then `i` traverses `0..n`.
- `reverse_bits(i, log_n)` consumes exactly `log_n` low bits. The swap occurs only when `j > i`.
- The Rust unit tests compare this helper with `usize::reverse_bits()` at every width from zero through `usize::BITS`, and exhaustively check the permutation/involution property for widths through 12. These are executable regression tests, not a proof of the production loop's global state effect.

**Butterfly loop**
- Initial `len = 2`; loop condition is `len <= n`.
- Each stage sets `exp = n / len`, `omega_len = omega.exp_u64(exp)`, and `half = len / 2`.
- `start` traverses blocks in increments of `len`; `k` traverses `0..half`.
- Each iteration reads `u = a[start+k]` and `v = a[start+k+half] * w` before either destination is written, then writes `u+v` and `u-v`; `w) advances by multiplication with `omega_len`.
- After the stage, `len <<= 1`.

**Arithmetic consequences under the bounded BabyBear caller contract**
For (n=2^m), (2le nle2^{27}):
1. `trailing_zeros(n) = m), with (mle27).
2. The stage lengths are exactly (2^1,2^2,ldots,2^m). After the last stage, the next length is (2^{m+1}>n), so the loop terminates without machine-word overflow.
3. At a stage of length (L=2^s), (Lmid n); starts are (0,L,ldots,n-L), so every block is wholly within ([0,n)), and the next start is exactly (n).
4. For each block, (0le k<L/2) implies both (start+k<n) and (start+k+L/2<n).
5. The (m)-bit reversal accumulator remains below (2^m=n), so it also remains far below the `usize` width limit on supported Rust targets.

These are arithmetic facts to encode and prove, not substitutes for the stage-value induction.

**Scope warning**
The arithmetic consequences above depend on the bounded BabyBear caller precondition (nle2^{27}). The generic `Radix2Interpolator::fft` itself only checks power-of-two shape; it does not enforce this field-specific ceiling. Section 12's unbounded-caller finding therefore remains open.

**Next proof split**
- First prove the bit-reversal state permutation and the stage-independent index/bounds facts.
- Then prove one-stage preservation of the stated DFT decomposition invariant, including the even/odd split and twiddle identity.
- Finally compose all (m) stages and the separate IFFT normalization/root obligations.

No source code or cryptographic behavior changed. DIT-01 remains **OPEN — RUST DIT CORRESPONDENCE UNPROVEN**; overall status remains **HOLD — SOUNDNESS OPEN**.



---

## 14. Selected-fold lemma review and instantiation obligations — 2026-12-31

This section records a source-level review of the generic fold lemma added at source candidate `3c59ec269bd5b664a50d5f999842a4da96c51ccc`. It is a proof plan and review, not a compilation receipt.

**Actual generic theorem contract**

`reverseBitsSwapFold_single_selected_coordinate` assumes:
- `hnodup : indices.Nodup`;
- `hmem : selected ∈ indices`;
- `hselected : ∀ current, step current selected i = current j`;
- `hpres : ∀ k ∈ indices, k ≠ selected → ∀ current, step current k i = current i ∧ step current k j = current j`.

The universal quantification over `current` is material. It requires every non-selected step to preserve both tracked coordinates for every incoming state, including states after the selected step. This is stronger than preservation observed only in one execution. Under this contract, no separate commutativity assumption is needed: before the selected step, preservation of coordinate `j` keeps its value equal to the original `state j`; after the selected step, preservation of coordinate `i` keeps the selected value at the target coordinate. The proof's induction over the list is in `foldl` order and uses the no-duplicate condition to exclude a second selected occurrence.

**Instantiation for a non-fixed reversal pair**

Let `r = reverseBitsFin bits i`, with `i ≠ r`, and define `selected = min(i.val, r.val)` as a finite index. The instantiation must explicitly prove:
1. `i ∈ List.finRange (2 ^ bits)`, `r ∈ List.finRange (2 ^ bits)`, and therefore `selected ∈ List.finRange (2 ^ bits)`.
2. `(List.finRange (2 ^ bits)).Nodup`; do not transfer this fact to any transformed list unless a separate nodup-preservation theorem is supplied.
3. Exactly one of `i` and `r` satisfies the strict lower-index guard, using `reverseBitsFin_involutive` and `reverseBitsFin_pair_selection_exactly_once`. Identify that index with `selected`.
4. At `selected`, instantiate `reverseBitsSwapStep_left` when `i.val < r.val`, and `reverseBitsSwapStep_right` when `r.val < i.val`, using reversal involution to identify the partner.
5. For every `k ∈ finRange` with `k ≠ selected`, prove preservation of both tracked coordinates for every incoming state. Split explicitly:
   - `k` is the other member of the pair: its guard is false, so the step is the identity;
   - `k` is neither member: apply `reverseBitsSwapStep_preserves_coordinate` separately to `i` and `r`.
6. Apply the generic selected-fold theorem to conclude the final coordinate equals the original value at its reversal partner.

**Fixed-point case**

When `i = reverseBitsFin bits i`, the target coordinate is itself. The selected-transposition theorem is not the right branch. Prove that the step at `i` has a false strict guard and is the identity; all other indices preserve coordinate `i` by the existing coordinate-preservation lemma. Then lift this all-steps preservation over the literal `List.finRange` fold.

**Composition / direction check**

The generic theorem is specifically about `List.foldl step state`. Its induction handles the head step first, then the tail. The two-coordinate universal preservation hypothesis protects the source coordinate before selection and the destination coordinate after selection. The final instantiation must retain this exact direction; a `foldr` rewrite or a reversed composition must not be substituted without a separate proof.

**Current CI state at time of writing**

- Rust Prover Server run `53078380115`: PASS — formatting, Clippy, debug workspace tests, release workspace tests.
- DEEP-ALI Staging Verification run `53078380114`: PASS — formatting, lint, workspace tests.
- Verify Receipts run `53078380077`: PASS — custody verifier, mutation/regression suite, immutable receipt fixture manifest, and classified receipt verification.
- Formal Verification Attestation run `53078380134`: still in progress. Disk preparation, pinned elan/toolchain verification, environment identity, pinned dependency fetch, and Mathlib cache fetch completed; **Build all fifteen declared roots** is running. No compilation result or receipt is yet available for this candidate.

**Disposition:** source-level generic lemma contract reviewed; instantiation obligations remain open; no claim that the new lemma has compiled. DIT-01 remains **OPEN — RUST DIT CORRESPONDENCE UNPROVEN**; overall status remains **HOLD — SOUNDNESS OPEN**. No merge, release, tag, or soundness promotion occurred.



---

## 15. Formal compile failure and correction record — 2026-12-31

The formal workflow for source candidate `3c59ec269bd5b664a50d5f999842a4da96c51ccc` completed with **FAIL**:
- Workflow: TSCP Verification Attestation, run `53078380134`.
- The fifteen-root build reached `TSCP.Formal.DEEPALI.Radix2DITSwap` and failed at line 268.
- Lean reported an application type mismatch: the induction hypothesis expected the tail preservation hypothesis before the selected-step contract, but the call supplied `hselected` first.
- Therefore no kernel audit, expected-gaps gate, attestation, or formal receipt was produced for that candidate.

The source call was corrected in commit `474e49717c958ea1791ce09dd622592c75309d0b` by changing the induction-hypothesis argument order to `hpresrest hselected`. This is a narrow proof-script correction; it does not change the theorem statement or crypto behavior.

Fresh workflows for `474e49717c958ea1791ce09dd622592c75309d0b` have started:
- TSCP Verification Attestation: run `53078904039`.
- Verify Receipts: run `53078904019`.
- Rust Prover Server: run `53078904013`.
- DEEP-ALI Staging Verification: run `53078903973`.

At the time of this record all four were still in progress; the formal job had not yet reached the Lean root build. No compiled result is claimed for the corrected candidate.

**Disposition:** the prior candidate's formal failure is retained, not overwritten. The corrected candidate is pending fresh CI. DIT-01 remains **OPEN — RUST DIT CORRESPONDENCE UNPROVEN**; overall status remains **HOLD — SOUNDNESS OPEN**.


---

## 16. Word-width-backed swap-fold refinement — 2027-01-01 UTC

This section supersedes the earlier statements that the fixed-width word loop had not yet been connected to the finite reversal map. It does **not** close the remaining Rust source, slice-state, or butterfly obligations.

### Verified formal chain

The following source commits each have a separate successful 15-root formal receipt:

1. **Word-loop to finite reversal:** commit `bb99c217e114b725d563874ec9c62d1d7b85a7e7` proves `reverseBitsLoopBitVec_word_eq_reverseBitsFin_val`. Receipt ZIP SHA-256: `87ac31dcdb0dfafb8b1c62e4473c2ae735c3b53c2d415a7a99483f9e6c00526a`. Census: 158 source theorem declarations; 1,076 environment constants; zero project axioms and zero `sorry` dependencies.

2. **Bounded finite index:** commit `b9746d8d28ac1c8f60766512578908a96fa7aa0c` adds `reverseBitsFinWord` and `reverseBitsFinWord_eq_reverseBitsFin`. The constructor admits the word-loop output as `Fin (2 ^ bits)` only after the preceding theorem establishes the range bound. Receipt ZIP SHA-256: `441b1557c243af86465ed5a6e8e5fc935852211d15d61e866d36cd8bae221b81`. Census: 159 source theorem declarations; 1,079 environment constants; zero project axioms and zero `sorry` dependencies.

3. **Word-backed guarded swap fold:** commit `cf5f5fbaf0795226100f7121b2f8c539e23a5816` adds `reverseBitsSwapStepWord`, `reverseBitsSwapLoopWord`, step equality, fold equality, and `reverseBitsSwapLoopWord_correct`. Receipt ZIP SHA-256: `07fb57cf2a27f07fc2aed2defd0516ff7170e7a12db9ab32b117385c11ff2844`. Census: 162 source theorem declarations; 1,086 environment constants; 50 clean, 56 foundational-only, 56 classical; zero project axioms and zero `sorry` dependencies.

The authoritative source-commit receipt for item 3 is Formal Verification Attestation run `53107256772`, with the signature uploaded to the Rekor transparency log:
https://github.com/Cartilage-Stairwells/tscp-anchor/attestations/89702458

Receipt artifact ID: `18389215798`. The pinned toolchain is Lean `4.33.0-rc2`; Mathlib is pinned at `51e6992efd06126df61a496bebf8f49482a4e129`. The expected-gaps manifest hash is `bb5511f70b73e4ef4e87d74d6ee675a14c2f22ea35b3f6009c853d78a1cf8549`.

### Rust source comparison

At the reviewed PR source:
- `crates/oracle-layer/src/fft.rs` blob: `4d20508c3ff2d3dcdd979193aace1d0cb338214d`.
- `master` blob: `c34b70e43ca775d09bc8e7bd92c6af4420b3ee28`.
- The `reverse_bits`, `fft_in_place`, and `ifft_in_place` function bodies are byte-identical between the PR candidate and `master`; the PR file adds tests, not production implementation changes.

The source loop is:
```rust
let log_n = n.trailing_zeros();
for i in 0..n {
    let j = Self::reverse_bits(i, log_n);
    if j > i {
        a.swap(i, j);
    }
}
```

The formal word-backed fold now models the bounded reversal index, ascending finite-index iteration, and guarded transposition. The added Rust boundary test compares the helper with `usize::reverse_bits`; the Rust implementation itself has not been changed by this proof work.

### Remaining obligations

- Prove the power-of-two/word relationship connecting `n.trailing_zeros()` to the formal `bits` parameter, including the `n ≤ 1` early-return boundary.
- Refine the function-state `swapAt` model to a fixed-size array/slice state using an explicit `Array.swap` correspondence.
- Only after those bridges, prove the butterfly-stage implementation correspondence and then the complete FFT/inverse-FFT relation.

The current branch head `e7ed78719e13ae3963de8811bed5839a59cdceea` is a documentation-only successor to the verified source commit `cf5f5fbaf0795226100f7121b2f8c539e23a5816`; direct readback confirms `Radix2DITSwap.lean` remains blob `0963bf21e8d920804bc0449e0a1e56fd41aa8903`. The receipt proves the source commit's formal content, not the later documentation bytes.

**Disposition:** DIT-01 remains **OPEN — RUST DIT CORRESPONDENCE UNPROVEN**. Overall status remains **HOLD — SOUNDNESS OPEN**. PR #136 remains OPEN / DRAFT / UNMERGED. No release, merge, or soundness promotion is established by these receipts.
