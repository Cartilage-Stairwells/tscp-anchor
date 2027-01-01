import Mathlib

/-!
# Natural-number model of Rust's bounded bit-reversal loop

This is the first DIT-01 proof layer. It models the loop's state transition
using quotient/remainder by two. It proves an accumulator invariant and
identifies the result with a pure low-bit-reversal specification.

It does NOT yet prove the bridge from Rust usize shifts and x & 1 to
Nat division/remainder, nor the machine-word width/bounds, swap-loop
permutation, or butterfly stages. Those remain separate obligations.
-/

namespace TSCP.Formal.DEEPALI.Radix2DIT

/-- State-transition model of the Rust loop:
r = (r << 1) | (x & 1); x >>= 1.
At the Nat level, the low-bit and right-shift operations are represented
by remainder and quotient by two. -/
def reverseBitsLoopNat : Nat → Nat → Nat → Nat
  | 0, _, accumulator => accumulator
  | bits + 1, input, accumulator =>
      reverseBitsLoopNat bits (input / 2) (2 * accumulator + input % 2)

/-- Pure specification: reverse exactly the lowest bits binary digits. -/
def reverseBitsSpec : Nat → Nat → Nat
  | 0, _ => 0
  | bits + 1, input =>
      2 ^ bits * (input % 2) + reverseBitsSpec bits (input / 2)

/-- Splitting the low-bit reversal specification on an even input
removes the newly introduced zero low bit. -/
theorem reverseBitsSpec_even_split (bits input : Nat) :
    reverseBitsSpec (bits + 1) (2 * input) =
      reverseBitsSpec bits input := by
  have hdiv : (2 * input) / 2 = input := by omega
  have hmod : (2 * input) % 2 = 0 := by omega
  simp [reverseBitsSpec, hdiv, hmod]

/-- Splitting the low-bit reversal specification on an odd input
places a one in the new high output position. -/
theorem reverseBitsSpec_odd_split (bits input : Nat) :
    reverseBitsSpec (bits + 1) (2 * input + 1) =
      2 ^ bits + reverseBitsSpec bits input := by
  have hdiv : (2 * input + 1) / 2 = input := by omega
  have hmod : (2 * input + 1) % 2 = 1 := by omega
  simp [reverseBitsSpec, hdiv, hmod]

/-- The loop accumulator consists of the already-consumed prefix, shifted
left by the number of remaining iterations, plus the reversed consumed
low-bit prefix. -/
theorem reverseBitsLoopNat_accumulator
    (bits input accumulator : Nat) :
    reverseBitsLoopNat bits input accumulator =
      2 ^ bits * accumulator + reverseBitsSpec bits input := by
  induction bits generalizing input accumulator with
  | zero =>
      simp [reverseBitsLoopNat, reverseBitsSpec]
  | succ bits ih =>
      simp only [reverseBitsLoopNat, reverseBitsSpec]
      rw [ih]
      simp only [pow_succ]
      ring

/-- Starting the Rust-style accumulator at zero computes the pure
low-bit-reversal specification. -/
def reverseBitsNat (bits input : Nat) : Nat :=
  reverseBitsLoopNat bits input 0

theorem reverseBitsNat_eq_spec (bits input : Nat) :
    reverseBitsNat bits input = reverseBitsSpec bits input := by
  simpa [reverseBitsNat] using
    (reverseBitsLoopNat_accumulator bits input 0)

/-- Reversing exactly bits low-order bits always yields a value in
the corresponding bits-wide unsigned range. -/
theorem reverseBitsSpec_lt (bits input : Nat) :
    reverseBitsSpec bits input < 2 ^ bits := by
  induction bits generalizing input with
  | zero =>
      simp [reverseBitsSpec]
  | succ bits ih =>
      rw [reverseBitsSpec, pow_succ]
      have hbitlt : input % 2 < 2 := Nat.mod_lt _ (by omega)
      have hbit : input % 2 ≤ 1 := by omega
      have hmul : 2 ^ bits * (input % 2) ≤ 2 ^ bits := by
        simpa using Nat.mul_le_mul_left (2 ^ bits) hbit
      have htail : reverseBitsSpec bits (input / 2) < 2 ^ bits :=
        ih (input / 2)
      calc
        2 ^ bits * (input % 2) + reverseBitsSpec bits (input / 2)
            ≤ 2 ^ bits + reverseBitsSpec bits (input / 2) :=
              Nat.add_le_add_right hmul _
        _ < 2 ^ bits + 2 ^ bits :=
          Nat.add_lt_add_left htail _
        _ = 2 ^ bits * 2 := by ring

/-- Bit-position characterization of the bounded low-bit reversal
specification. Output position `i` is input position `bits - 1 - i`. -/
theorem reverseBitsSpec_testBit (bits input i : Nat) (hi : i < bits) :
    Nat.testBit (reverseBitsSpec bits input) i =
      Nat.testBit input (bits - 1 - i) := by
  induction bits generalizing input i with
  | zero =>
      omega
  | succ bits ih =>
      rw [reverseBitsSpec]
      by_cases htop : i = bits
      · subst i
        have hdiv :
            (2 ^ bits * (input % 2) +
              reverseBitsSpec bits (input / 2)) / 2 ^ bits = input % 2 := by
          rw [Nat.mul_add_div (pow_pos (by decide) bits)
            (input % 2) (reverseBitsSpec bits (input / 2))]
          rw [Nat.div_eq_of_lt (reverseBitsSpec_lt bits (input / 2))]
          simp
        have hindex : Nat.succ bits - 1 - bits = 0 := by omega
        rw [Nat.testBit_eq_decide_div_mod_eq, hdiv, hindex,
          Nat.testBit_eq_decide_div_mod_eq]
        simp
      · have hlow : i < bits := by omega
        rcases Nat.mod_two_eq_zero_or_one input with hzero | hone
        · rw [hzero]
          simp only [Nat.mul_zero, Nat.zero_add]
          rw [ih (input / 2) i hlow]
          rw [Nat.testBit_div_two]
          congr 1
          omega
        · rw [hone, Nat.mul_one, Nat.testBit_two_pow_add_gt hlow]
          rw [ih (input / 2) i hlow]
          rw [Nat.testBit_div_two]
          congr 1
          omega

/-- Reversing the first `bits` low-order bits twice recovers every
input that fits in that finite bit width. -/
theorem reverseBitsSpec_involutive (bits input : Nat)
    (hinput : input < 2 ^ bits) :
    reverseBitsSpec bits (reverseBitsSpec bits input) = input := by
  apply Nat.eq_of_testBit_eq
  intro i
  by_cases hi : i < bits
  · rw [reverseBitsSpec_testBit bits (reverseBitsSpec bits input) i hi]
    have hinner : bits - 1 - i < bits := by omega
    rw [reverseBitsSpec_testBit bits input (bits - 1 - i) hinner]
    have hindex : bits - 1 - (bits - 1 - i) = i := by omega
    rw [hindex]
  · have hge : bits ≤ i := by omega
    have hreverse :
        reverseBitsSpec bits (reverseBitsSpec bits input) < 2 ^ bits :=
      reverseBitsSpec_lt bits _
    have hleft : Nat.testBit
        (reverseBitsSpec bits (reverseBitsSpec bits input)) i = false :=
      Nat.testBit_lt_two_pow
        (Nat.lt_of_lt_of_le hreverse
          (Nat.pow_le_pow_right Nat.zero_lt_two hge))
    have hright : Nat.testBit input i = false :=
      Nat.testBit_lt_two_pow
        (Nat.lt_of_lt_of_le hinput
          (Nat.pow_le_pow_right Nat.zero_lt_two hge))
    rw [hleft, hright]

/-- Bounded finite-domain representation of low-bit reversal. This packages
the already-proved range theorem into a total map on Fin (2 ^ bits).
It is only a well-typed finite map: injectivity, surjectivity, and
involution are not asserted here. -/
def reverseBitsFin (bits : Nat) : Fin (2 ^ bits) → Fin (2 ^ bits) :=
  fun input =>
    ⟨reverseBitsSpec bits input.val, reverseBitsSpec_lt bits input.val⟩

@[simp] theorem reverseBitsFin_val (bits : Nat)
    (input : Fin (2 ^ bits)) :
    (reverseBitsFin bits input).val = reverseBitsSpec bits input.val := rfl


/-- Finite-domain lift of the even-input reversal split. The quotient
is itself in the smaller finite domain by the input bound. -/
theorem reverseBitsFin_even_split (bits : Nat)
    (input : Fin (2 ^ (bits + 1)))
    (heven : input.val % 2 = 0) :
    (reverseBitsFin (bits + 1) input).val =
      (reverseBitsFin bits
        ⟨input.val / 2, by
          have hpow : 2 ^ (bits + 1) = 2 * 2 ^ bits := by
            rw [pow_succ]
            ring
          have hbound : input.val < 2 * 2 ^ bits := by
            simpa [hpow] using input.isLt
          omega⟩).val := by
  have hdecomp : input.val = 2 * (input.val / 2) := by omega
  change reverseBitsSpec (bits + 1) input.val =
    reverseBitsSpec bits (input.val / 2)
  calc
    reverseBitsSpec (bits + 1) input.val =
        reverseBitsSpec (bits + 1) (2 * (input.val / 2)) := by
          conv_lhs => rw [hdecomp]
    _ = reverseBitsSpec bits (input.val / 2) :=
      reverseBitsSpec_even_split bits (input.val / 2)

/-- Finite-domain lift of the odd-input reversal split. The quotient
is itself in the smaller finite domain by the input bound. -/
theorem reverseBitsFin_odd_split (bits : Nat)
    (input : Fin (2 ^ (bits + 1)))
    (hodd : input.val % 2 = 1) :
    (reverseBitsFin (bits + 1) input).val =
      2 ^ bits +
        (reverseBitsFin bits
          ⟨input.val / 2, by
            have hpow : 2 ^ (bits + 1) = 2 * 2 ^ bits := by
              rw [pow_succ]
              ring
            have hbound : input.val < 2 * 2 ^ bits := by
              simpa [hpow] using input.isLt
            omega⟩).val := by
  have hdecomp : input.val = 2 * (input.val / 2) + 1 := by omega
  change reverseBitsSpec (bits + 1) input.val =
    2 ^ bits + reverseBitsSpec bits (input.val / 2)
  calc
    reverseBitsSpec (bits + 1) input.val =
        reverseBitsSpec (bits + 1) (2 * (input.val / 2) + 1) := by
          conv_lhs => rw [hdecomp]
    _ = 2 ^ bits + reverseBitsSpec bits (input.val / 2) :=
      reverseBitsSpec_odd_split bits (input.val / 2)

/-- The finite low-bit reversal is an involution. -/
theorem reverseBitsFin_involutive (bits : Nat)
    (input : Fin (2 ^ bits)) :
    reverseBitsFin bits (reverseBitsFin bits input) = input := by
  apply Fin.ext
  simp only [reverseBitsFin_val]
  exact reverseBitsSpec_involutive bits input.val input.isLt

/-- For a non-fixed reversal pair, the index order selects exactly one
member as the representative: the reverse pair cannot satisfy the same
strict-less-than test in the opposite direction. -/
theorem reverseBitsFin_pair_selection_exactly_once
    (bits : Nat) (input : Fin (2 ^ bits))
    (hfixed : reverseBitsFin bits input ≠ input) :
    input.val < (reverseBitsFin bits input).val ↔
      ¬ ((reverseBitsFin bits input).val <
        (reverseBitsFin bits (reverseBitsFin bits input)).val) := by
  rw [reverseBitsFin_involutive]
  have hneq : input.val ≠ (reverseBitsFin bits input).val := by
    intro hval
    apply hfixed
    exact Fin.ext hval.symm
  omega

/-- Functional semantics for exchanging two positions in a finite state.
This is the pure state counterpart of Rust's mutable-slice `swap`. -/
def swapAt {α : Type} {n : Nat}
    (state : Fin n → α) (i j : Fin n) : Fin n → α :=
  fun k => if k = i then state j else if k = j then state i else state k

@[simp] theorem swapAt_left {α : Type} {n : Nat}
    (state : Fin n → α) (i j : Fin n) :
    swapAt state i j i = state j := by
  simp [swapAt]

@[simp] theorem swapAt_right {α : Type} {n : Nat}
    (state : Fin n → α) (i j : Fin n) (hij : i ≠ j) :
    swapAt state i j j = state i := by
  simp [swapAt, hij, hij.symm]

theorem swapAt_other {α : Type} {n : Nat}
    (state : Fin n → α) (i j k : Fin n)
    (hki : k ≠ i) (hkj : k ≠ j) :
    swapAt state i j k = state k := by
  simp [swapAt, hki, hkj]

/-- One guarded iteration of the Rust bit-reversal permutation loop.
The index is exchanged with its reversed partner only when it is the
strictly smaller member of a non-fixed pair. -/
def reverseBitsSwapStep (bits : Nat)
    (state : Fin (2 ^ bits) → α)
    (i : Fin (2 ^ bits)) : Fin (2 ^ bits) → α :=
  let j := reverseBitsFin bits i
  if i.val < j.val then swapAt state i j else state

/-- The finite low-bit reversal as a self-inverse equivalence. -/
def reverseBitsFinEquiv (bits : Nat) :
    Fin (2 ^ bits) ≃ Fin (2 ^ bits) where
  toFun := reverseBitsFin bits
  invFun := reverseBitsFin bits
  left_inv := reverseBitsFin_involutive bits
  right_inv := reverseBitsFin_involutive bits

/-- The finite Nat-level reversal agrees with Lean's canonical
width-indexed bitvector reversal. This is the formal fixed-width bridge. -/
theorem reverseBitsFin_eq_bitVecReverse (bits : Nat)
    (input : Fin (2 ^ bits)) :
    (BitVec.ofFin input).reverse.toFin = reverseBitsFin bits input := by
  apply Fin.ext
  simp only [BitVec.val_toFin, reverseBitsFin_val]
  apply Nat.eq_of_testBit_eq
  intro i
  by_cases hi : i < bits
  · rw [← BitVec.getElem_eq_testBit_toNat
      (BitVec.ofFin input).reverse i hi]
    rw [BitVec.getElem_reverse (BitVec.ofFin input) hi]
    simp [BitVec.getMsbD_eq_getLsbD, hi]
    exact (reverseBitsSpec_testBit bits input.val i hi).symm
  · have hge : bits ≤ i := by omega
    have hleftBound : ((BitVec.ofFin input).reverse).toNat < 2 ^ bits := by
      simpa only [BitVec.val_toFin] using
        ((BitVec.ofFin input).reverse.toFin).isLt
    have hrightBound :
        reverseBitsSpec bits input.val < 2 ^ bits :=
      reverseBitsSpec_lt bits input.val
    have hleft :
        Nat.testBit ((BitVec.ofFin input).reverse).toNat i = false :=
      Nat.testBit_lt_two_pow
        (Nat.lt_of_lt_of_le hleftBound
          (Nat.pow_le_pow_right Nat.zero_lt_two hge))
    have hright :
        Nat.testBit (reverseBitsSpec bits input.val) i = false :=
      Nat.testBit_lt_two_pow
        (Nat.lt_of_lt_of_le hrightBound
          (Nat.pow_le_pow_right Nat.zero_lt_two hge))
    rw [hleft, hright]

theorem reverseBitsFin_injective (bits : Nat) :
    Function.Injective (reverseBitsFin bits) :=
  (reverseBitsFinEquiv bits).injective

theorem reverseBitsFin_surjective (bits : Nat) :
    Function.Surjective (reverseBitsFin bits) :=
  (reverseBitsFinEquiv bits).surjective


/-- Unsigned fixed-width right shift by one is Nat division by two
when observed through the bitvector's natural-number value. This is the
machine-word shift component of the Rust loop bridge. -/
theorem bitVec_ushiftRight_one_toNat (bits : Nat) (input : BitVec bits) :
    (input >>> 1).toNat = input.toNat / 2 := by
  simp [BitVec.ushiftRight, Nat.shiftRight_eq_div_pow]

/-- Masking a fixed-width word with its low-bit mask agrees with
remainder modulo two after observing the unsigned natural value. -/
theorem bitVec_lowBitMask_toNat (bits : Nat) (input : BitVec bits) :
    (input &&& (1 : BitVec bits)).toNat = input.toNat % 2 := by
  cases bits with
  | zero => simp [BitVec.toNat]
  | succ bits => simp [BitVec.toNat_and, Nat.and_one_is_mod]


/-- One Rust-style reverse-bit loop iteration agrees with the Nat
transition when the fixed-width accumulator does not overflow. The
explicit bound is essential: BitVec left shift truncates at its width. -/
theorem bitVec_reverseStep_toNat
    (bits : Nat) (acc input : BitVec bits)
    (hbound : 2 * acc.toNat + input.toNat % 2 < 2 ^ bits) :
    (((acc <<< 1) ||| (input &&& (1 : BitVec bits))).toNat) =
      2 * acc.toNat + input.toNat % 2 := by
  have hlow : input.toNat % 2 < 2 := Nat.mod_lt _ (by omega)
  have hmul : acc.toNat * 2 < 2 ^ bits := by omega
  have hshift : (acc <<< 1).toNat = 2 * acc.toNat := by
    calc
      (acc <<< 1).toNat = (acc.toNat <<< 1) % 2 ^ bits := by simp
      _ = (acc.toNat * 2) % 2 ^ bits := by
        simp [Nat.shiftLeft_eq]
      _ = acc.toNat * 2 := Nat.mod_eq_of_lt hmul
      _ = 2 * acc.toNat := by omega
  calc
    (((acc <<< 1) ||| (input &&& (1 : BitVec bits))).toNat)
        = (acc <<< 1).toNat ||| (input &&& (1 : BitVec bits)).toNat := by
          simp
    _ = (2 * acc.toNat) ||| (input.toNat % 2) := by
          rw [hshift, bitVec_lowBitMask_toNat]
    _ = 2 * acc.toNat + input.toNat % 2 := by
          simpa [pow_one] using
            (Nat.two_pow_add_eq_or_of_lt (i := 1) hlow acc.toNat).symm


/-- Fixed-width model of the imperative Rust loop. The word width is kept
separate from the number of iterations, so the proof can state the required
machine-width bound instead of identifying words with unbounded naturals. -/
def reverseBitsLoopBitVec (width : Nat) :
    Nat → BitVec width → BitVec width → BitVec width
  | 0, _, accumulator => accumulator
  | steps + 1, input, accumulator =>
      reverseBitsLoopBitVec width steps (input >>> 1)
        ((accumulator <<< 1) ||| (input &&& (1 : BitVec width)))

/-- The fixed-width loop agrees with the Nat transition for any state whose
accumulator has enough remaining headroom. If there are `steps` iterations
left, the accumulator must fit in the low `width - steps` bits. -/
theorem reverseBitsLoopBitVec_toNat
    (width steps : Nat) (input accumulator : BitVec width)
    (hsteps : steps ≤ width)
    (hacc : accumulator.toNat < 2 ^ (width - steps)) :
    (reverseBitsLoopBitVec width steps input accumulator).toNat =
      reverseBitsLoopNat steps input.toNat accumulator.toNat := by
  induction steps generalizing input accumulator with
  | zero =>
      simp [reverseBitsLoopBitVec, reverseBitsLoopNat]
  | succ steps ih =>
      simp only [reverseBitsLoopBitVec, reverseBitsLoopNat]
      have hlow : input.toNat % 2 < 2 :=
        Nat.mod_lt _ (by omega)
      have hexp : width - (steps + 1) + 1 = width - steps := by omega
      have hstepbound :
          2 * accumulator.toNat + input.toNat % 2 <
            2 ^ (width - steps) := by
        have hsum :
            2 * accumulator.toNat + input.toNat % 2 <
              2 * 2 ^ (width - (steps + 1)) := by omega
        calc
          2 * accumulator.toNat + input.toNat % 2
              < 2 * 2 ^ (width - (steps + 1)) := hsum
          _ = 2 ^ (width - (steps + 1) + 1) := by
            rw [pow_succ]
            ring
          _ = 2 ^ (width - steps) := by rw [hexp]
      have hbound :
          2 * accumulator.toNat + input.toNat % 2 < 2 ^ width :=
        lt_of_lt_of_le hstepbound
          (Nat.pow_le_pow_right Nat.zero_lt_two (by omega))
      have hnext :
          ((accumulator <<< 1) |||
            (input &&& (1 : BitVec width))).toNat <
              2 ^ (width - steps) := by
        rw [bitVec_reverseStep_toNat width accumulator input hbound]
        exact hstepbound
      rw [ih (input >>> 1)
        ((accumulator <<< 1) ||| (input &&& (1 : BitVec width)))
        (by omega) hnext]
      rw [bitVec_ushiftRight_one_toNat]
      rw [bitVec_reverseStep_toNat width accumulator input hbound]


/-- With word width and iteration count kept independent, a zero
accumulator computes reversal of exactly the requested low-order bits.
The input need not itself be restricted to the low-bit domain: the loop
consumes only its lowest `steps` bits. -/
theorem reverseBitsLoopBitVec_zero_eq_spec
    (width steps : Nat) (input : BitVec width)
    (hsteps : steps ≤ width) :
    (reverseBitsLoopBitVec width steps input
      (0 : BitVec width)).toNat =
      reverseBitsSpec steps input.toNat := by
  have hacc :
      (0 : BitVec width).toNat < 2 ^ (width - steps) := by
    simp
  rw [reverseBitsLoopBitVec_toNat width steps input 0 hsteps hacc]
  simpa [reverseBitsNat] using
    (reverseBitsNat_eq_spec steps input.toNat)

/-- A word-width loop with at least `bits` bits computes the same
bounded finite reversal on inputs from `Fin (2 ^ bits)`. This connects the
arbitrary-width machine-word model to the finite reversal map; it does not
yet model the mutable-slice swap loop. -/
theorem reverseBitsLoopBitVec_word_eq_reverseBitsFin_val
    (width bits : Nat) (hbits : bits ≤ width)
    (input : Fin (2 ^ bits)) :
    (reverseBitsLoopBitVec width bits
      (BitVec.ofNat width input.val) (0 : BitVec width)).toNat =
      (reverseBitsFin bits input).val := by
  have hinput : (BitVec.ofNat width input.val).toNat = input.val := by
    simp only [BitVec.toNat_ofNat]
    exact Nat.mod_eq_of_lt
      (Nat.lt_of_lt_of_le input.isLt
        (Nat.pow_le_pow_right Nat.zero_lt_two hbits))
  rw [reverseBitsLoopBitVec_zero_eq_spec width bits
    (BitVec.ofNat width input.val) hbits]
  simpa [hinput, reverseBitsFin_val]

/-- Finite index produced by the fixed-width word loop. The range proof
uses the word-width correspondence theorem above, so the machine-word
result is admitted as a `Fin (2 ^ bits)` only after its bound is established. -/
def reverseBitsFinWord
    (width bits : Nat) (hbits : bits ≤ width)
    (input : Fin (2 ^ bits)) : Fin (2 ^ bits) :=
  ⟨
    (reverseBitsLoopBitVec width bits
      (BitVec.ofNat width input.val) (0 : BitVec width)).toNat,
    by
      rw [reverseBitsLoopBitVec_word_eq_reverseBitsFin_val
        width bits hbits input]
      exact (reverseBitsFin bits input).isLt
  ⟩

/-- The word-width-backed finite index is exactly the canonical reversal map. -/
theorem reverseBitsFinWord_eq_reverseBitsFin
    (width bits : Nat) (hbits : bits ≤ width)
    (input : Fin (2 ^ bits)) :
    reverseBitsFinWord width bits hbits input =
      reverseBitsFin bits input := by
  apply Fin.ext
  exact reverseBitsLoopBitVec_word_eq_reverseBitsFin_val
    width bits hbits input

/-- Starting the fixed-width loop with a zero accumulator computes the
bounded Nat reversal specification for every input in the width-sized range. -/
theorem reverseBitsLoopBitVec_eq_reverseBitsFin
    (bits : Nat) (input : Fin (2 ^ bits)) :
    (reverseBitsLoopBitVec bits bits (BitVec.ofFin input)
      (0 : BitVec bits)).toFin = reverseBitsFin bits input := by
  apply Fin.ext
  simp only [BitVec.val_toFin, reverseBitsFin_val]
  have hacc : (0 : BitVec bits).toNat < 2 ^ (bits - bits) := by simp
  have hloop := reverseBitsLoopBitVec_toNat bits bits
    (BitVec.ofFin input) (0 : BitVec bits) le_rfl hacc
  have hloopNat :
      (reverseBitsLoopBitVec bits bits (BitVec.ofFin input)
        (0 : BitVec bits)).toNat = reverseBitsNat bits input.val := by
    simpa [reverseBitsNat] using hloop
  rw [hloopNat, reverseBitsNat_eq_spec]

/-- The imperative fixed-width loop, initialized at zero, agrees with
Lean's canonical BitVec reversal on every input in the finite domain. -/
theorem reverseBitsLoopBitVec_eq_bitVecReverse
    (bits : Nat) (input : Fin (2 ^ bits)) :
    (reverseBitsLoopBitVec bits bits (BitVec.ofFin input)
      (0 : BitVec bits)).toFin = (BitVec.ofFin input).reverse.toFin := by
  rw [reverseBitsLoopBitVec_eq_reverseBitsFin]
  exact (reverseBitsFin_eq_bitVecReverse bits input).symm


/-- A local natural-number specification for counting factors of two.
It returns zero at zero by convention; the Rust usize intrinsic instead
returns the word width at zero. The FFT entry path rejects zero and returns
early for lengths at most one, so this model is used only for positive
power-of-two transform lengths. -/
def natTrailingZerosSpec (n : Nat) : Nat :=
  if hzero : n = 0 then 0
  else if n % 2 = 0 then natTrailingZerosSpec (n / 2) + 1 else 0
termination_by n
decreasing_by
  have hn : 0 < n := Nat.pos_of_ne_zero hzero
  omega

/-- For every exponent, the local natural-number trailing-zero specification
of a power-of-two length is exactly its exponent. -/
theorem natTrailingZerosSpec_pow_two (bits : Nat) :
    natTrailingZerosSpec (2 ^ bits) = bits := by
  induction bits with
  | zero =>
      simp [natTrailingZerosSpec]
  | succ bits ih =>
      rw [Nat.pow_succ']
      have hne : 2 * 2 ^ bits ≠ 0 := by positivity
      have hmod : (2 * 2 ^ bits) % 2 = 0 := by simp
      have hdiv : (2 * 2 ^ bits) / 2 = 2 ^ bits := by simp
      simp [natTrailingZerosSpec, hne, hmod, hdiv, ih]

/-- If a power-of-two transform length is representable in a fixed-width
unsigned word, the Nat view of that word reports the same local
trailing-zero count. The strict width bound excludes the unrepresentable
2^width case. This models the arithmetic side of usize trailing_zeros;
it does not prove the Rust intrinsic or slice implementation. -/
theorem bitVec_toNat_natTrailingZerosSpec_pow_two
    (width bits : Nat) (hbits : bits < width) :
    natTrailingZerosSpec ((BitVec.ofNat width (2 ^ bits)).toNat) = bits := by
  have hpow : 2 ^ bits < 2 ^ width :=
    (Nat.pow_lt_pow_iff_right (by decide : 1 < 2)).2 hbits
  rw [show (BitVec.ofNat width (2 ^ bits)).toNat = 2 ^ bits by
    simp only [BitVec.toNat_ofNat]
    exact Nat.mod_eq_of_lt hpow]
  exact natTrailingZerosSpec_pow_two bits


/-- Compose the fixed-width reversal loop with the power-of-two
trailing-zero specification. This is the arithmetic boundary used by
Rust's `log_n = n.trailing_zeros()` when the positive `usize` length is
represented by a width-`width` word equal to `2 ^ bits`.

The strict inequality `bits < width` is the representability condition:
`2 ^ bits` fits in an unsigned `width`-bit word. The theorem deliberately
uses the explicit Nat specification of trailing zeros; it does not claim
that Lean has verified Rust's compiler intrinsic or the target ABI. -/
theorem reverseBitsLoopBitVec_usize_pow_two_eq_reverseBitsFin_val
    (width bits : Nat) (hbits : bits < width)
    (input : Fin (2 ^ bits)) :
    (reverseBitsLoopBitVec width
      (natTrailingZerosSpec
        (BitVec.ofNat width (2 ^ bits)).toNat)
      (BitVec.ofNat width input.val) (0 : BitVec width)).toNat =
        (reverseBitsFin bits input).val := by
  rw [bitVec_toNat_natTrailingZerosSpec_pow_two width bits hbits]
  exact reverseBitsLoopBitVec_word_eq_reverseBitsFin_val
    width bits (Nat.le_of_lt hbits) input

/-- The finite word-backed reversal index used by the guarded swap model
is the same index obtained when its iteration count is derived from a
representable power-of-two machine-word length. -/
theorem reverseBitsFinWord_usize_pow_two_eq_reverseBitsFin
    (width bits : Nat) (hbits : bits < width)
    (input : Fin (2 ^ bits)) :
    reverseBitsFinWord width bits (Nat.le_of_lt hbits) input =
      reverseBitsFin bits input := by
  exact reverseBitsFinWord_eq_reverseBitsFin
    width bits (Nat.le_of_lt hbits) input


/-- A power-of-two length bounded by the signed pointer-width maximum
has an exponent strictly below the signed width. The premise is the
mathematical slice-size bound 2^bits ≤ 2^(width-1)-1; the theorem does
not itself establish Rust's isize/usize ABI relationship or that a
particular slice allocation satisfies this bound. -/
theorem pow_two_le_signed_max_implies_bits_lt_signed_width
    (width bits : Nat) (hwidth : 1 ≤ width)
    (hslice : 2 ^ bits ≤ 2 ^ (width - 1) - 1) :
    bits < width - 1 := by
  by_contra h
  have hpow : 2 ^ (width - 1) ≤ 2 ^ bits :=
    Nat.pow_le_pow_right Nat.zero_lt_two (by omega)
  omega


end TSCP.Formal.DEEPALI.Radix2DIT
