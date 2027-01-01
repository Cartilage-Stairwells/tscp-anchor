import TSCP.Formal.DEEPALI.Radix2DIT

/-!
# Functional semantics of the guarded bit-reversal swap loop

The one-step lemmas describe the state effect of a single guarded swap.
The loop below fixes the exact ascending-index fold corresponding to
Rust's `for i in 0..n` traversal. The final permutation theorem remains
a separate obligation; defining the fold does not discharge its invariant.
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
    simp [swapAt, hij, hij.symm]
  · by_cases hkj : k = j
    · subst k
      simp [swapAt, hij, hij.symm]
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
  simp [reverseBitsSwapStep, hspec, swapAt]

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

end TSCP.Formal.DEEPALI.Radix2DIT
