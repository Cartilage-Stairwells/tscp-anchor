import TSCP.Formal.DEEPALI.Radix2DIT

/-!
# Functional semantics of the guarded bit-reversal swap loop

The one-step lemmas describe the state effect of a single guarded swap.
The loop below fixes the exact ascending-index fold corresponding to
Rust's `for i in 0..n` traversal. The pointwise theorem that this finite
fold realizes bit reversal is proved below; refinement to Rust's machine-word
loop and mutable-slice operations remains a separate obligation.
-/

namespace TSCP.Formal.DEEPALI.Radix2DIT

/-- Exchanging two distinct positions twice restores the original state. -/
theorem swapAt_involutive
    {α : Type} {n : Nat}
    (state : Fin n → α) (i j : Fin n) (hij : i ≠ j) :
    swapAt (swapAt state i j) i j = state := by
  funext k
  by_cases hki : k = i
  · subst k
    simp [swapAt, hij.symm]
  · by_cases hkj : k = j
    · subst k
      simp [swapAt, hij.symm]
    · simp [swapAt, hki, hkj]

/-- A guarded bit-reversal iteration is an involution when replayed
at the same index: it either performs the same transposition twice or
leaves the state unchanged both times. -/
theorem reverseBitsSwapStep_involutive
    {α : Type} (bits : Nat)
    (state : Fin (2 ^ bits) → α)
    (i : Fin (2 ^ bits)) :
    reverseBitsSwapStep bits
      (reverseBitsSwapStep bits state i) i = state := by
  by_cases h : i.val < (reverseBitsFin bits i).val
  · have hspec : i.val < reverseBitsSpec bits i.val := by
      simpa only [reverseBitsFin_val] using h
    have hne : i ≠ reverseBitsFin bits i := by
      intro heq
      have hval := congrArg Fin.val heq
      simp at hval
      omega
    simp [reverseBitsSwapStep, hspec, swapAt_involutive, hne]
  · have hspec : ¬ i.val < reverseBitsSpec bits i.val := by
      simpa only [reverseBitsFin_val] using h
    simp [reverseBitsSwapStep, hspec]

/-- At the selected lower index, a guarded reversal step reads the
previous value at its reversed partner. -/
theorem reverseBitsSwapStep_left
    {α : Type} (bits : Nat)
    (state : Fin (2 ^ bits) → α)
    (i : Fin (2 ^ bits))
    (h : i.val < (reverseBitsFin bits i).val) :
    (reverseBitsSwapStep bits state i) i =
      state (reverseBitsFin bits i) := by
  have hspec : i.val < reverseBitsSpec bits i.val := by
    simpa only [reverseBitsFin_val] using h
  simp [reverseBitsSwapStep, hspec]

/-- At the reversed partner, the same guarded step reads the previous
value at the selected lower index. -/
theorem reverseBitsSwapStep_right
    {α : Type} (bits : Nat)
    (state : Fin (2 ^ bits) → α)
    (i : Fin (2 ^ bits))
    (h : i.val < (reverseBitsFin bits i).val) :
    (reverseBitsSwapStep bits state i) (reverseBitsFin bits i) =
      state i := by
  have hspec : i.val < reverseBitsSpec bits i.val := by
    simpa only [reverseBitsFin_val] using h
  have hji : reverseBitsFin bits i ≠ i := by
    intro heq
    have hval := congrArg Fin.val heq
    simp at hval
    omega
  simp [reverseBitsSwapStep, hspec, swapAt, hji]

/-- Every index outside the selected pair is unchanged by one guarded
reversal step. -/
theorem reverseBitsSwapStep_other
    {α : Type} (bits : Nat)
    (state : Fin (2 ^ bits) → α)
    (i k : Fin (2 ^ bits))
    (h : i.val < (reverseBitsFin bits i).val)
    (hki : k ≠ i)
    (hkj : k ≠ reverseBitsFin bits i) :
    (reverseBitsSwapStep bits state i) k = state k := by
  have hspec : i.val < reverseBitsSpec bits i.val := by
    simpa only [reverseBitsFin_val] using h
  simp [reverseBitsSwapStep, hspec, swapAt, hki, hkj]

/-- Functional fold of the Rust ascending-index bit-reversal swap loop.
The index sequence is `List.finRange (2 ^ bits)`, i.e. every finite
index in increasing order. This is the algorithmic loop model, not yet
a theorem that its final state is the desired permutation. -/
def reverseBitsSwapLoop {α : Type} (bits : Nat)
    (state : Fin (2 ^ bits) → α) : Fin (2 ^ bits) → α :=
  (List.finRange (2 ^ bits)).foldl
    (reverseBitsSwapStep bits) state


/-- A single guarded swap step is injective as a function on array states.
This follows from the already-proved fact that replaying the same
transposition restores the original state. -/
theorem reverseBitsSwapStep_injective
    {α : Type} (bits : Nat) (i : Fin (2 ^ bits)) :
    Function.Injective (fun state : Fin (2 ^ bits) → α =>
      reverseBitsSwapStep bits state i) := by
  intro left right h
  have h' := congrArg
    (fun state : Fin (2 ^ bits) → α =>
      reverseBitsSwapStep bits state i) h
  simpa only [reverseBitsSwapStep_involutive] using h'

/-- The complete ascending-index fold is injective on array states.
Every loop iteration is a reversible identity-or-transposition, so
their finite composition cannot identify two distinct input states.
This establishes reversibility of the fold. The pointwise finite bit-reversal
semantics is stated by `reverseBitsSwapLoop_correct` below; refinement from this
finite model to Rust's machine-word and slice operations remains separate. -/
theorem reverseBitsSwapLoop_injective
    {α : Type} (bits : Nat) :
    Function.Injective (reverseBitsSwapLoop (α := α) bits) := by
  unfold reverseBitsSwapLoop
  have hfold :
      ∀ (indices : List (Fin (2 ^ bits))),
        Function.Injective (fun state : Fin (2 ^ bits) → α =>
          indices.foldl (reverseBitsSwapStep bits) state) := by
    intro indices
    induction indices with
    | nil =>
        intro left right h
        simpa using h
    | cons i rest ih =>
        intro left right h
        simp only [List.foldl_cons] at h
        have hmid := ih h
        exact reverseBitsSwapStep_injective bits i hmid
  exact hfold (List.finRange (2 ^ bits))


/-- A guarded step at an index outside the reversal pair of i leaves
coordinate i unchanged. The second exclusion is transported through
the involution of reverseBitsFin. -/
theorem reverseBitsSwapStep_preserves_coordinate
    {α : Type} (bits : Nat)
    (state : Fin (2 ^ bits) → α)
    (i k : Fin (2 ^ bits))
    (hki : k ≠ i)
    (hkrevi : k ≠ reverseBitsFin bits i) :
    (reverseBitsSwapStep bits state k) i = state i := by
  have hrev : reverseBitsFin bits k ≠ i := by
    intro h
    apply hkrevi
    calc
      k = reverseBitsFin bits (reverseBitsFin bits k) :=
        (reverseBitsFin_involutive bits k).symm
      _ = reverseBitsFin bits i := congrArg (reverseBitsFin bits) h
  by_cases hguard : k.val < (reverseBitsFin bits k).val
  · exact reverseBitsSwapStep_other bits state k i hguard
      hki.symm hrev.symm
  · have hguard' : ¬ k.val < (reverseBitsFin bits k).val := hguard
    simp only [reverseBitsFin_val] at hguard'
    simp [reverseBitsSwapStep, hguard']

/-- A finite list of guarded steps whose indices all avoid the reversal
pair of coordinate i leaves that coordinate unchanged. This is the
coordinate-local fold invariant needed to isolate the unique effective
transposition in finRange. -/
theorem reverseBitsSwapFold_preserves_coordinate
    {α : Type} (bits : Nat)
    (indices : List (Fin (2 ^ bits)))
    (state : Fin (2 ^ bits) → α)
    (i : Fin (2 ^ bits))
    (havoid : ∀ k ∈ indices,
      k ≠ i ∧ k ≠ reverseBitsFin bits i) :
    (indices.foldl (reverseBitsSwapStep bits) state) i = state i := by
  induction indices generalizing state with
  | nil =>
      rfl
  | cons k rest ih =>
      simp only [List.foldl_cons]
      have hk := havoid k (by simp)
      have hrest : ∀ q ∈ rest,
          q ≠ i ∧ q ≠ reverseBitsFin bits i := by
        intro q hq
        exact havoid q (by simp [hq])
      rw [ih (reverseBitsSwapStep bits state k) hrest]
      exact reverseBitsSwapStep_preserves_coordinate
        bits state i k hk.1 hk.2

/-- A list fold preserves one coordinate when every individual step in
the list preserves that coordinate for every incoming state. -/
theorem reverseBitsSwapFold_preserves_coordinate_of_steps
    {α : Type} {N : Nat}
    (step : (Fin N → α) → Fin N → (Fin N → α))
    (indices : List (Fin N))
    (state : Fin N → α)
    (i : Fin N)
    (hpres : ∀ k ∈ indices, ∀ current, step current k i = current i) :
    (indices.foldl step state) i = state i := by
  induction indices generalizing state with
  | nil =>
      rfl
  | cons k rest ih =>
      simp only [List.foldl_cons]
      have hrest : ∀ q ∈ rest, ∀ current,
          step current q i = current i := by
        intro q hq current
        exact hpres q (by simp [hq]) current
      rw [ih (step state k) hrest]
      exact hpres k (by simp) state

/-- Isolate a unique selected fold step. All other steps preserve both
coordinates of a pair, while the selected step sends the first coordinate
to the incoming value at the second. Nodup ensures that the selected step
occurs exactly once. This is the reusable fold decomposition needed for
the finite bit-reversal permutation theorem. -/
theorem reverseBitsSwapFold_single_selected_coordinate
    {α : Type} {N : Nat}
    (step : (Fin N → α) → Fin N → (Fin N → α))
    (indices : List (Fin N))
    (state : Fin N → α)
    (selected i j : Fin N)
    (hnodup : indices.Nodup)
    (hmem : selected ∈ indices)
    (hselected : ∀ current, step current selected i = current j)
    (hpres : ∀ k ∈ indices, k ≠ selected → ∀ current,
      step current k i = current i ∧
      step current k j = current j) :
    (indices.foldl step state) i = state j := by
  induction indices generalizing state with
  | nil =>
      simp at hmem
  | cons k rest ih =>
      simp only [List.foldl_cons]
      rcases List.nodup_cons.mp hnodup with ⟨hknot, hrestnodup⟩
      by_cases hks : k = selected
      · subst k
        have hrestpres : ∀ q ∈ rest, ∀ current,
            step current q i = current i := by
          intro q hq current
          exact (hpres q (by simp [hq]) (by
            intro heq
            exact hknot (heq ▸ hq)) current).1
        have htail :=
          reverseBitsSwapFold_preserves_coordinate_of_steps
            step rest (step state selected) i hrestpres
        calc
          (rest.foldl step (step state selected)) i =
              (step state selected) i := htail
          _ = state j := hselected state
      · have hmemrest : selected ∈ rest := by
          rcases List.mem_cons.mp hmem with hhead | htail
          · exact False.elim (hks hhead.symm)
          · exact htail
        have hpresrest : ∀ q ∈ rest, q ≠ selected → ∀ current,
            step current q i = current i ∧
            step current q j = current j := by
          intro q hq hqselected current
          exact hpres q (by simp [hq]) hqselected current
        have hresult := ih (step state k) hrestnodup hmemrest
          hpresrest
        calc
          (rest.foldl step (step state k)) i =
              (step state k) j := hresult
          _ = state j := (hpres k (by simp) hks state).2


/-- A fixed point of finite bit reversal is unchanged by the complete
ascending-index swap fold. The iteration at the coordinate itself has a
false strict guard; every other iteration preserves that coordinate. -/
theorem reverseBitsSwapLoop_fixed_coordinate
    {α : Type} (bits : Nat)
    (state : Fin (2 ^ bits) → α)
    (i : Fin (2 ^ bits))
    (hfixed : reverseBitsFin bits i = i) :
    reverseBitsSwapLoop bits state i = state i := by
  unfold reverseBitsSwapLoop
  apply reverseBitsSwapFold_preserves_coordinate_of_steps
  intro k hk current
  by_cases hki : k = i
  · subst k
    simp [reverseBitsSwapStep, hfixed]
  · have hkrevi : k ≠ reverseBitsFin bits i := by
      simpa [hfixed] using hki
    exact reverseBitsSwapStep_preserves_coordinate
      bits current i k hki hkrevi


/-- For a non-fixed coordinate, the ascending guarded-swap fold moves
the value at its reversed partner into that coordinate. The selected
index is the lower member of the reversal pair; all other indices
preserve both coordinates of the pair. -/
theorem reverseBitsSwapLoop_nonfixed_coordinate
    {α : Type} (bits : Nat)
    (state : Fin (2 ^ bits) → α)
    (i : Fin (2 ^ bits))
    (hnotfixed : reverseBitsFin bits i ≠ i) :
    reverseBitsSwapLoop bits state i =
      state (reverseBitsFin bits i) := by
  let j := reverseBitsFin bits i
  have hji : reverseBitsFin bits j = i := by
    simpa [j] using reverseBitsFin_involutive bits i
  have hij : i ≠ j := by
    intro heq
    apply hnotfixed
    exact heq.symm
  unfold reverseBitsSwapLoop
  by_cases hlt : i.val < j.val
  · apply reverseBitsSwapFold_single_selected_coordinate
      (reverseBitsSwapStep bits) (List.finRange (2 ^ bits))
      state i i j (List.nodup_finRange (2 ^ bits)) (by simp)
    · intro current
      exact reverseBitsSwapStep_left bits current i (by simpa [j] using hlt)
    · intro k hk hksel current
      by_cases hkj : k = j
      · subst k
        have hguard : ¬ j.val < (reverseBitsFin bits j).val := by
          rw [hji]
          omega
        have hstep : reverseBitsSwapStep bits current j = current := by
          change (if j.val < (reverseBitsFin bits j).val then
            swapAt current j (reverseBitsFin bits j) else current) = current
          rw [if_neg hguard]
        constructor <;> rw [hstep]
      · have hki : k ≠ i := by
          intro heq
          exact hksel heq
        have hkrevi : k ≠ reverseBitsFin bits i := by
          simpa [j] using hkj
        have hkrevj : k ≠ reverseBitsFin bits j := by
          rw [hji]
          exact hki
        constructor
        · exact reverseBitsSwapStep_preserves_coordinate
            bits current i k hki hkrevi
        · exact reverseBitsSwapStep_preserves_coordinate
            bits current j k hkj hkrevj
  · have hjlt : j.val < i.val := by
      have hne : i.val ≠ j.val := by
        intro heq
        apply hij
        exact Fin.ext heq
      omega
    apply reverseBitsSwapFold_single_selected_coordinate
      (reverseBitsSwapStep bits) (List.finRange (2 ^ bits))
      state j i j (List.nodup_finRange (2 ^ bits)) (by simp)
    · intro current
      simpa [hji] using
        (reverseBitsSwapStep_right bits current j
          (by simpa [hji] using hjlt))
    · intro k hk hksel current
      by_cases hki : k = i
      · subst k
        have hguard : ¬ i.val < (reverseBitsFin bits i).val := by
          simpa [j] using hlt
        have hstep : reverseBitsSwapStep bits current i = current := by
          change (if i.val < (reverseBitsFin bits i).val then
            swapAt current i (reverseBitsFin bits i) else current) = current
          rw [if_neg hguard]
        constructor <;> rw [hstep]
      · have hkj : k ≠ j := by
          intro heq
          exact hksel heq
        have hkrevi : k ≠ reverseBitsFin bits i := by
          simpa [j] using hkj
        have hkrevj : k ≠ reverseBitsFin bits j := by
          rw [hji]
          exact hki
        constructor
        · exact reverseBitsSwapStep_preserves_coordinate
            bits current i k hki hkrevi
        · exact reverseBitsSwapStep_preserves_coordinate
            bits current j k hkj hkrevj


/-- The complete ascending-index swap fold implements finite low-bit
reversal at every coordinate. This packages the fixed-point and
non-fixed-coordinate cases into the exact permutation semantics needed
by the next DIT correspondence layer. -/
theorem reverseBitsSwapLoop_correct
    {α : Type} (bits : Nat)
    (state : Fin (2 ^ bits) → α)
    (i : Fin (2 ^ bits)) :
    reverseBitsSwapLoop bits state i =
      state (reverseBitsFin bits i) := by
  by_cases hfixed : reverseBitsFin bits i = i
  · rw [hfixed]
    exact reverseBitsSwapLoop_fixed_coordinate bits state i hfixed
  · exact reverseBitsSwapLoop_nonfixed_coordinate bits state i hfixed

/-- One guarded swap step whose partner index is computed by the
fixed-width word loop rather than assumed to be `reverseBitsFin`. -/
def reverseBitsSwapStepWord {α : Type}
    (width bits : Nat) (hbits : bits ≤ width)
    (state : Fin (2 ^ bits) → α)
    (i : Fin (2 ^ bits)) : Fin (2 ^ bits) → α :=
  let j := reverseBitsFinWord width bits hbits i
  if i.val < j.val then swapAt state i j else state

/-- The word-width-backed step is extensionally the canonical finite step. -/
theorem reverseBitsSwapStepWord_eq_reverseBitsSwapStep
    {α : Type} (width bits : Nat) (hbits : bits ≤ width)
    (state : Fin (2 ^ bits) → α)
    (i : Fin (2 ^ bits)) :
    reverseBitsSwapStepWord width bits hbits state i =
      reverseBitsSwapStep bits state i := by
  simp [reverseBitsSwapStepWord, reverseBitsSwapStep,
    reverseBitsFinWord_eq_reverseBitsFin, reverseBitsFin_val] <;> rfl

/-- Ascending-index swap fold driven by the word-width reversal helper. -/
def reverseBitsSwapLoopWord {α : Type}
    (width bits : Nat) (hbits : bits ≤ width)
    (state : Fin (2 ^ bits) → α) : Fin (2 ^ bits) → α :=
  (List.finRange (2 ^ bits)).foldl
    (reverseBitsSwapStepWord width bits hbits) state

/-- Replacing the canonical partner index with the word-loop-backed
index leaves every guarded swap iteration, and therefore the fold,
unchanged. -/
theorem reverseBitsSwapLoopWord_eq_reverseBitsSwapLoop
    {α : Type} (width bits : Nat) (hbits : bits ≤ width)
    (state : Fin (2 ^ bits) → α) :
    reverseBitsSwapLoopWord width bits hbits state =
      reverseBitsSwapLoop bits state := by
  have hstep :
      reverseBitsSwapStepWord (α := α) width bits hbits =
        reverseBitsSwapStep (α := α) bits := by
    funext current i
    exact reverseBitsSwapStepWord_eq_reverseBitsSwapStep
      (α := α) width bits hbits current i
  change
    (List.finRange (2 ^ bits)).foldl
      (reverseBitsSwapStepWord width bits hbits) state =
    (List.finRange (2 ^ bits)).foldl
      (reverseBitsSwapStep bits) state
  rw [hstep]

/-- The complete word-width-backed swap loop implements finite low-bit
reversal at every coordinate. The remaining source refinement is from
this function-state model to Rust's mutable-slice `swap`. -/
theorem reverseBitsSwapLoopWord_correct
    {α : Type} (width bits : Nat) (hbits : bits ≤ width)
    (state : Fin (2 ^ bits) → α)
    (i : Fin (2 ^ bits)) :
    reverseBitsSwapLoopWord width bits hbits state i =
      state (reverseBitsFin bits i) := by
  rw [reverseBitsSwapLoopWord_eq_reverseBitsSwapLoop]
  exact reverseBitsSwapLoop_correct bits state i

/-- Fixed-size array state used to refine the function-state swap model
to an indexed mutable-slice abstraction. -/
abbrev DITArrayState (α : Type) (n : Nat) :=
  {xs : Array α // xs.size = n}

/-- Extensional finite-index view of a fixed-size array state. -/
def ditArrayStateToFin {α : Type} {n : Nat}
    (state : DITArrayState α n) : Fin n → α :=
  fun i => state.val[i.val]'(by simpa [state.property] using i.isLt)

/-- One bounds-checked array transposition, preserving the fixed size. -/
def ditArrayStateSwap {α : Type} {n : Nat}
    (state : DITArrayState α n) (i j : Fin n) : DITArrayState α n :=
  ⟨state.val.swap i.val j.val
      (by simpa [state.property] using i.isLt)
      (by simpa [state.property] using j.isLt),
    by simp [state.property]⟩

/-- Lean's fixed-size Array.swap has exactly the extensional semantics
of the function-state transposition used by the finite DIT model. -/
theorem ditArrayStateToFin_swap {α : Type} {n : Nat}
    (state : DITArrayState α n) (i j : Fin n) :
    ditArrayStateToFin (ditArrayStateSwap state i j) =
      swapAt (ditArrayStateToFin state) i j := by
  funext k
  simp [ditArrayStateToFin, ditArrayStateSwap, swapAt,
    Array.getElem_swap, Fin.val_inj]


/-- One word-backed guarded swap step on a fixed-size array state. -/
def reverseBitsSwapStepArrayWord {α : Type}
    (width bits : Nat) (hbits : bits ≤ width)
    (state : DITArrayState α (2 ^ bits))
    (i : Fin (2 ^ bits)) : DITArrayState α (2 ^ bits) :=
  let j := reverseBitsFinWord width bits hbits i
  if i.val < j.val then ditArrayStateSwap state i j else state

/-- Mapping the array-backed word step to finite-index functions yields
the already verified function-state word step. -/
theorem ditArrayStateToFin_reverseBitsSwapStepArrayWord
    {α : Type} (width bits : Nat) (hbits : bits ≤ width)
    (state : DITArrayState α (2 ^ bits))
    (i : Fin (2 ^ bits)) :
    ditArrayStateToFin
      (reverseBitsSwapStepArrayWord width bits hbits state i) =
      reverseBitsSwapStepWord width bits hbits
        (ditArrayStateToFin state) i := by
  dsimp [reverseBitsSwapStepArrayWord, reverseBitsSwapStepWord]
  split_ifs with h
  · exact ditArrayStateToFin_swap state i _
  · rfl

/-- The array-backed fold that follows the same ascending finite-index
order as the Rust `for i in 0..n` loop. -/
def reverseBitsSwapLoopArrayWord {α : Type}
    (width bits : Nat) (hbits : bits ≤ width)
    (state : DITArrayState α (2 ^ bits)) : DITArrayState α (2 ^ bits) :=
  (List.finRange (2 ^ bits)).foldl
    (reverseBitsSwapStepArrayWord width bits hbits) state

/-- The finite-index abstraction commutes with every finite fold of
word-backed array swap steps. -/
theorem ditArrayStateToFin_foldl_reverseBitsSwapStepArrayWord
    {α : Type} (width bits : Nat) (hbits : bits ≤ width)
    (xs : List (Fin (2 ^ bits)))
    (state : DITArrayState α (2 ^ bits)) :
    ditArrayStateToFin
      (xs.foldl (reverseBitsSwapStepArrayWord width bits hbits) state) =
      xs.foldl (reverseBitsSwapStepWord width bits hbits)
        (ditArrayStateToFin state) := by
  induction xs generalizing state with
  | nil => rfl
  | cons i xs ih =>
      simp only [List.foldl_cons]
      rw [ih (reverseBitsSwapStepArrayWord width bits hbits state i)]
      rw [ditArrayStateToFin_reverseBitsSwapStepArrayWord]

/-- The complete array-backed word loop refines the already verified
function-state word loop. -/
theorem ditArrayStateToFin_reverseBitsSwapLoopArrayWord
    {α : Type} (width bits : Nat) (hbits : bits ≤ width)
    (state : DITArrayState α (2 ^ bits)) :
    ditArrayStateToFin
      (reverseBitsSwapLoopArrayWord width bits hbits state) =
      reverseBitsSwapLoopWord width bits hbits (ditArrayStateToFin state) := by
  exact ditArrayStateToFin_foldl_reverseBitsSwapStepArrayWord
    width bits hbits (List.finRange (2 ^ bits)) state

/-- The array-backed word loop places each original coordinate at its
low-bit-reversed destination. This proves the finite array-state model;
the remaining source refinement is the `usize`/slice contract. -/
theorem ditArrayStateToFin_reverseBitsSwapLoopArrayWord_correct
    {α : Type} (width bits : Nat) (hbits : bits ≤ width)
    (state : DITArrayState α (2 ^ bits))
    (i : Fin (2 ^ bits)) :
    ditArrayStateToFin
      (reverseBitsSwapLoopArrayWord width bits hbits state) i =
      ditArrayStateToFin state (reverseBitsFin bits i) := by
  rw [ditArrayStateToFin_reverseBitsSwapLoopArrayWord]
  exact reverseBitsSwapLoopWord_correct width bits hbits
    (ditArrayStateToFin state) i


end TSCP.Formal.DEEPALI.Radix2DIT
