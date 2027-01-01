import TSCP.Formal.DEEPALI.Radix2DIT

/-!
# Lookup semantics for one guarded bit-reversal swap

This module isolates the pointwise state effects of one iteration.
It does not yet prove the ascending loop fold or its final permutation.
-/

namespace TSCP.Formal.DEEPALI.Radix2DIT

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

end TSCP.Formal.DEEPALI.Radix2DIT
