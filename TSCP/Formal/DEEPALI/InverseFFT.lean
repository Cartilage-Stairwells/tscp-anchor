import Mathlib

/-!
# Inverse DFT correspondence for DEEP-ALI subgroup interpolation

This module states the exact evaluation-point and coefficient-order
convention used by the Rust radix-2 interpolator. It first proves the
algebraic inverse-DFT identity under a primitive-root hypothesis, then
connects that identity to coefficients of a polynomial of degree < n.

This is the closed-form mathematical specification. It does NOT yet prove
that the Rust bit-reversal/butterfly loop implements this transform, nor
does it establish the BabyBear root-construction implementation.
-/

namespace TSCP.Formal.DEEPALI.InverseFFT

open Polynomial

variable {F : Type*} [Field F]

/-- Forward DFT with evaluations ordered at 1, ω, ω², ..., ω^(n-1).
The coefficient sequence is in ascending degree order. -/
def forwardDFT (n : ℕ) (ω : F) (coeff : ℕ → F) (k : ℕ) : F :=
  ∑ i ∈ Finset.range n, coeff i * ω ^ (k * i)

/-- One coefficient of the inverse DFT used by the Rust IFFT:
multiply by ω^(-kj), sum in evaluation order, then normalize by n⁻¹. -/
def inverseDFTCoeff (n : ℕ) (ω : F) (values : ℕ → F) (j : ℕ) : F :=
  (n : F)⁻¹ * ∑ k ∈ Finset.range n, values k * (ω⁻¹) ^ (k * j)

/-- Orthogonality of distinct powers of a primitive n-th root.
This is the finite geometric-series identity underlying inverse DFT. -/
theorem primitiveRoot_orthogonality
    (n : ℕ) (ω : F) (hω : IsPrimitiveRoot ω n)
    (hn : n ≠ 0) (i j : ℕ) (hi : i < n) (hj : j < n) :
    (∑ k ∈ Finset.range n, ω ^ (k * i) * (ω⁻¹) ^ (k * j)) =
      if i = j then (n : F) else 0 := by
  have hωunit : IsUnit ω := hω.isUnit hn
  by_cases hij : i = j
  · subst j
    simp only [if_pos rfl]
    calc
      (∑ k ∈ Finset.range n, ω ^ (k * i) * (ω⁻¹) ^ (k * i))
          = ∑ k ∈ Finset.range n, (ω * ω⁻¹) ^ (k * i) := by
              apply Finset.sum_congr rfl
              intro k hk
              rw [← mul_pow]
      _ = (n : F) := by
        rw [mul_inv_cancel₀ hωunit.ne_zero]
        simp only [one_pow]
        rw [Finset.sum_const, Finset.card_range, nsmul_eq_mul, mul_one]
  · let r : F := ω ^ i * (ω ^ j)⁻¹
    have hpow : ω ^ i ≠ ω ^ j := by
      intro heq
      exact hij (hω.pow_inj hi hj heq)
    have hωj_ne : ω ^ j ≠ 0 := (hωunit.pow j).ne_zero
    have hrne : r ≠ 1 := by
      intro hr
      apply hpow
      have hmul := congrArg (fun x : F => x * ω ^ j) hr
      have hmul' : ω ^ i * ((ω ^ j)⁻¹ * ω ^ j) = ω ^ j := by
        simpa [r, mul_assoc] using hmul
      rw [inv_mul_cancel₀ hωj_ne, mul_one] at hmul'
      exact hmul'
    have hfirst : (ω ^ i) ^ n = 1 := by
      calc
        (ω ^ i) ^ n = ω ^ (i * n) := by rw [← pow_mul]
        _ = ω ^ (n * i) := by rw [Nat.mul_comm i n]
        _ = (ω ^ n) ^ i := by rw [← pow_mul]
        _ = 1 := by rw [hω.pow_eq_one, one_pow]
    have hsecond : ((ω ^ j)⁻¹) ^ n = 1 := by
      calc
        ((ω ^ j)⁻¹) ^ n = ((ω ^ j) ^ n)⁻¹ := by rw [inv_pow]
        _ = (ω ^ (j * n))⁻¹ := by rw [← pow_mul]
        _ = (ω ^ (n * j))⁻¹ := by rw [Nat.mul_comm j n]
        _ = ((ω ^ n) ^ j)⁻¹ := by rw [← pow_mul]
        _ = 1 := by rw [hω.pow_eq_one, one_pow, inv_one]
    have hrpow : r ^ n = 1 := by
      dsimp [r]
      rw [mul_pow, hfirst, hsecond, one_mul]
    have hgeom := geom_sum_mul r n
    rw [hrpow, sub_self] at hgeom
    have hsumzero : (∑ k ∈ Finset.range n, r ^ k) = 0 := by
      rcases mul_eq_zero.mp hgeom with hsum | hsub
      · exact hsum
      · exact False.elim (hrne (sub_eq_zero.mp hsub))
    have hconvert :
        (∑ k ∈ Finset.range n, ω ^ (k * i) * (ω⁻¹) ^ (k * j)) =
          ∑ k ∈ Finset.range n, r ^ k := by
      apply Finset.sum_congr rfl
      intro k hk
      calc
        ω ^ (k * i) * (ω⁻¹) ^ (k * j)
            = ω ^ (i * k) * (ω ^ (j * k))⁻¹ := by
                rw [Nat.mul_comm k i, Nat.mul_comm k j, ← inv_pow]
        _ = (ω ^ i * (ω ^ j)⁻¹) ^ k := by
                rw [mul_pow, ← pow_mul, inv_pow, ← pow_mul]
    rw [hconvert, hsumzero]
    simp [hij]

/-- The inverse DFT exactly recovers every entry of a finite coefficient
sequence from its forward DFT, provided ω has exact order n and n is
nonzero in the field. -/
theorem inverseDFT_forwardDFT
    (n : ℕ) (ω : F) (coeff : ℕ → F)
    (hω : IsPrimitiveRoot ω n) (hn : n ≠ 0)
    (hnF : (n : F) ≠ 0)
    (j : ℕ) (hj : j < n) :
    inverseDFTCoeff n ω (forwardDFT n ω coeff) j = coeff j := by
  have hsingle :
      (∑ i ∈ Finset.range n,
        coeff i * (if i = j then (n : F) else 0)) =
        coeff j * (n : F) := by
    calc
      (∑ i ∈ Finset.range n,
        coeff i * (if i = j then (n : F) else 0))
          = coeff j * (if j = j then (n : F) else 0) := by
              apply Finset.sum_eq_single j
              · intro i hi hij
                simp [hij]
              · intro hjmem
                exact False.elim (hjmem (Finset.mem_range.mpr hj))
      _ = coeff j * (n : F) := by simp
  unfold inverseDFTCoeff
  calc
    (n : F)⁻¹ *
        (∑ k ∈ Finset.range n,
          (∑ i ∈ Finset.range n, coeff i * ω ^ (k * i)) *
            (ω⁻¹) ^ (k * j))
      = (n : F)⁻¹ *
          ∑ k ∈ Finset.range n, ∑ i ∈ Finset.range n,
            coeff i * (ω ^ (k * i) * (ω⁻¹) ^ (k * j)) := by
          congr 1
          apply Finset.sum_congr rfl
          intro k hk
          rw [Finset.sum_mul]
          apply Finset.sum_congr rfl
          intro i hi
          ring
    _ = (n : F)⁻¹ *
          ∑ i ∈ Finset.range n,
            ∑ k ∈ Finset.range n,
              coeff i * (ω ^ (k * i) * (ω⁻¹) ^ (k * j)) := by
          congr 1
          rw [Finset.sum_comm]
    _ = (n : F)⁻¹ *
          ∑ i ∈ Finset.range n,
            coeff i * ∑ k ∈ Finset.range n,
              ω ^ (k * i) * (ω⁻¹) ^ (k * j) := by
          congr 1
          apply Finset.sum_congr rfl
          intro i hi
          symm
          exact Finset.mul_sum _ _ _
    _ = (n : F)⁻¹ *
          ∑ i ∈ Finset.range n,
            coeff i * (if i = j then (n : F) else 0) := by
          congr 1
          apply Finset.sum_congr rfl
          intro i hi
          rw [primitiveRoot_orthogonality n ω hω hn i j
            (Finset.mem_range.mp hi) hj]
    _ = (n : F)⁻¹ * (coeff j * (n : F)) := by rw [hsingle]
    _ = coeff j := by
          field_simp [hnF]

/-- The polynomial specialization: evaluating a degree-<n polynomial at
ω^k and applying the inverse DFT recovers its ascending-order coefficient
at every index j<n. -/
theorem inverseDFT_recovers_polynomial_coeff
    (n : ℕ) (ω : F) (p : Polynomial F)
    (hω : IsPrimitiveRoot ω n) (hn : n ≠ 0)
    (hnF : (n : F) ≠ 0)
    (hp : p.natDegree < n)
    (j : ℕ) (hj : j < n) :
    inverseDFTCoeff n ω (fun k => p.eval (ω ^ k)) j = p.coeff j := by
  have hforward (k : ℕ) :
      forwardDFT n ω (fun i => p.coeff i) k = p.eval (ω ^ k) := by
    unfold forwardDFT
    rw [Polynomial.eval_eq_sum_range' hp]
    apply Finset.sum_congr rfl
    intro i hi
    rw [← pow_mul]
  have hvalues :
      (fun k => p.eval (ω ^ k)) =
        forwardDFT n ω (fun i => p.coeff i) := by
    funext k
    exact (hforward k).symm
  rw [hvalues]
  exact inverseDFT_forwardDFT n ω (fun i => p.coeff i)
    hω hn hnF j hj

end TSCP.Formal.DEEPALI.InverseFFT
