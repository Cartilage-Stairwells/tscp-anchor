import Mathlib

/-!
# DEEP-ALI polynomial reduction: exact residual lemmas

This module formalizes only algebraic consequences of the full-identity
residual. It does not formalize FRI proximity, Fiat–Shamir, or the
worst-case-to-average-case reduction.
-/

namespace TSCP.Formal.DEEPALI

open Polynomial

variable {F : Type*} [Field F]
variable {ι : Type*} [Fintype ι] [DecidableEq ι]

/-- The polynomial residual used by the multi-point DEEP identity check.
The quotient polynomial and vanishing factors are explicit inputs so this
lemma does not assume how the prover constructed them. -/
noncomputable def identityResidual
    (q z : Polynomial F)
    (alpha : ι → F)
    (t : ι → Polynomial F)
    (v : ι → F)
    (zFactors : ι → Polynomial F) : Polynomial F :=
  q * z - ∑ i : ι, C (alpha i) * (t i - C (v i)) * zFactors i

/-- At the k-th DEEP point, the residual isolates the k-th claimed-value
error, provided the common vanishing polynomial is zero there and every
other punctured factor vanishes there. -/
theorem identityResidual_eval_at
    (q z : Polynomial F)
    (alpha : ι → F)
    (t : ι → Polynomial F)
    (v : ι → F)
    (zFactors : ι → Polynomial F)
    (x : ι → F)
    (k : ι)
    (hz : eval (x k) z = 0)
    (hfactor : ∀ i, i ≠ k → eval (x k) (zFactors i) = 0) :
    eval (x k) (identityResidual q z alpha t v zFactors) =
      -(alpha k * (eval (x k) (t k) - v k) *
        eval (x k) (zFactors k)) := by
  unfold identityResidual
  rw [eval_sub, eval_mul, hz, eval_finsetSum]
  have hsum :
      (∑ i : ι, eval (x k)
        (C (alpha i) * (t i - C (v i)) * zFactors i)) =
      eval (x k) (C (alpha k) * (t k - C (v k)) * zFactors k) := by
    apply Finset.sum_eq_single k
    · intro i hi hik
      simp [hfactor i hik]
    · intro hk
      exact False.elim (hk (Finset.mem_univ k))
  rw [hsum]
  simp [eval_mul, eval_sub]

/-- A wrong DEEP value forces a nonzero residual at its own DEEP point,
provided its random coefficient and punctured product are nonzero. -/
theorem identityResidual_eval_ne_zero
    (q z : Polynomial F)
    (alpha : ι → F)
    (t : ι → Polynomial F)
    (v : ι → F)
    (zFactors : ι → Polynomial F)
    (x : ι → F)
    (k : ι)
    (hz : eval (x k) z = 0)
    (hfactor : ∀ i, i ≠ k → eval (x k) (zFactors i) = 0)
    (halpha : alpha k ≠ 0)
    (hwrong : eval (x k) (t k) ≠ v k)
    (hpunctured : eval (x k) (zFactors k) ≠ 0) :
    eval (x k) (identityResidual q z alpha t v zFactors) ≠ 0 := by
  rw [identityResidual_eval_at q z alpha t v zFactors x k hz hfactor]
  exact neg_ne_zero.mpr
    (mul_ne_zero
      (mul_ne_zero halpha (sub_ne_zero.mpr hwrong))
      hpunctured)

/-- The common DEEP vanishing polynomial, with one simple factor per point. -/
noncomputable def vanishingPolynomial (x : ι → F) : Polynomial F :=
  ∏ i : ι, (X - C (x i))

/-- The punctured vanishing polynomial omits the factor for point k. -/
noncomputable def puncturedVanishingPolynomial
    (x : ι → F) (k : ι) : Polynomial F :=
  ∏ i ∈ Finset.univ.erase k, (X - C (x i))

/-- The common vanishing polynomial is zero at every DEEP point. -/
theorem vanishingPolynomial_eval
    (x : ι → F) (k : ι) :
    eval (x k) (vanishingPolynomial x) = 0 := by
  rw [vanishingPolynomial, eval_prod]
  apply Finset.prod_eq_zero (Finset.mem_univ k)
  simp

/-- At a different DEEP point, the punctured product still contains a zero
factor, so it vanishes there. -/
theorem puncturedVanishingPolynomial_eval_eq_zero
    (x : ι → F) (i k : ι) (hik : i ≠ k) :
    eval (x k) (puncturedVanishingPolynomial x i) = 0 := by
  rw [puncturedVanishingPolynomial, eval_prod]
  apply Finset.prod_eq_zero
    (Finset.mem_erase.mpr ⟨Ne.symm hik, Finset.mem_univ k⟩)
  simp

/-- If the DEEP points are pairwise distinct, the punctured product is
nonzero at the point whose factor was omitted. -/
theorem puncturedVanishingPolynomial_eval_ne_zero
    (x : ι → F) (k : ι)
    (hinj : Function.Injective x) :
    eval (x k) (puncturedVanishingPolynomial x k) ≠ 0 := by
  rw [puncturedVanishingPolynomial, eval_prod]
  apply Finset.prod_ne_zero_iff.mpr
  intro i hi
  have hik : i ≠ k := (Finset.mem_erase.mp hi).1
  have hneq : x k ≠ x i := by
    intro h
    exact hik (hinj h).symm
  simpa using (sub_ne_zero.mpr hneq)

/-- With the concrete full and punctured vanishing products, a wrong value at
one DEEP point forces a nonzero identity residual whenever the DEEP points
are distinct and the corresponding linear-combination coefficient is nonzero.
This discharges the residual's product-vanishing side conditions; it does not
establish the Rust quotient-construction correspondence or FRI soundness. -/
theorem identityResidual_eval_ne_zero_of_distinct_deep_points
    (q : Polynomial F)
    (alpha : ι → F)
    (t : ι → Polynomial F)
    (v : ι → F)
    (x : ι → F)
    (k : ι)
    (hinj : Function.Injective x)
    (halpha : alpha k ≠ 0)
    (hwrong : eval (x k) (t k) ≠ v k) :
    eval (x k)
      (identityResidual q (vanishingPolynomial x) alpha t v
        (fun i => puncturedVanishingPolynomial x i)) ≠ 0 := by
  exact identityResidual_eval_ne_zero
    q (vanishingPolynomial x) alpha t v
    (fun i => puncturedVanishingPolynomial x i) x k
    (vanishingPolynomial_eval x k)
    (by
      intro i hik
      exact puncturedVanishingPolynomial_eval_eq_zero x i k hik)
    halpha hwrong
    (puncturedVanishingPolynomial_eval_ne_zero x k hinj)

/-- A nonzero polynomial over an integral domain has at most its degree
many distinct roots in any finite query domain. This is the exact
root-count fact used by the algebraic identity check; it is separate
from any FRI proximity error. -/
theorem query_domain_root_count_le_natDegree
    (p : Polynomial F)
    (s : Finset F)
    (hp : p ≠ 0)
    (hroots : ∀ x ∈ s, eval x p = 0) :
    s.card ≤ p.natDegree := by
  apply Polynomial.card_le_degree_of_subset_roots
  intro x hx
  rw [Polynomial.mem_roots hp]
  simpa [Polynomial.IsRoot] using hroots x (by simpa using hx)


/-- The coefficient recurrence for division by a linear factor. This is
exactly the recurrence used by Rust's descending synthetic-division loop:
q[n] = p[n+1] + a*q[n+1]. It establishes the polynomial-level recurrence;
the finite Vec/interpolation representation correspondence remains a
separate obligation. -/
theorem syntheticDivision_coeff_recurrence
    (p : Polynomial F) (a : F) (n : ℕ) :
    coeff (p /ₘ (X - C a)) n =
      coeff p (n + 1) + a * coeff (p /ₘ (X - C a)) (n + 1) := by
  exact Polynomial.coeff_divByMonic_X_sub_C_rec p a n

/-- Exact polynomial identity underlying synthetic division:
p(X) = p(a) + (X-a) * quotient(X). -/
theorem syntheticDivision_identity
    (p : Polynomial F) (a : F) :
    C (eval a p) + (X - C a) * (p /ₘ (X - C a)) = p := by
  rw [← Polynomial.modByMonic_X_sub_C_eq_C_eval p a]
  exact Polynomial.modByMonic_add_div p (X - C a)


/-- The quotient by the monic linear factor has the expected truncated
coefficient support. The hypothesis `p.natDegree < n` models an input
coefficient vector of length n; for n ≥ 2, every quotient coefficient at
index n-1 or above is zero, so the quotient is representable by n-1 slots.
This is the polynomial-level length argument for Rust's output Vec. It does
not yet prove the Rust interpolation routine's coefficient order or loop
execution. -/
theorem syntheticDivision_quotient_support
    (p : Polynomial F) (a : F) (n : ℕ)
    (hn : 2 ≤ n) (hp : p.natDegree < n)
    (i : ℕ) (hi : n - 1 ≤ i) :
    coeff (p /ₘ (X - C a)) i = 0 := by
  apply Polynomial.coeff_eq_zero_of_natDegree_lt
  rw [Polynomial.natDegree_divByMonic p (Polynomial.monic_X_sub_C a)]
  have hlinear : (X - C a : Polynomial F).natDegree = 1 :=
    Polynomial.natDegree_X_sub_C a
  rw [hlinear]
  omega

/-- A polynomial packaged with the strict degree bound corresponding
to an input coefficient vector of length n. The bound is part of the
representation, not an external convention. -/
structure DegreeBoundedPolynomial (n : ℕ) where
  val : Polynomial F
  degree_lt : val.natDegree < n

/-- A finite coefficient view of the quotient with exactly n-1 output slots.
The input's degree bound is carried by its type, so the finite view cannot
silently truncate an arbitrary polynomial. -/
noncomputable def syntheticDivisionOutput
    (p : DegreeBoundedPolynomial (F := F) n) (a : F) (_hn : 2 ≤ n) :
    Fin (n - 1) → F :=
  fun i => coeff (p.val /ₘ (X - C a)) i.val

/-- Each in-range output slot is the corresponding coefficient of the
mathematical quotient polynomial. -/
theorem syntheticDivisionOutput_coeff
    (p : DegreeBoundedPolynomial (F := F) n) (a : F) (hn : 2 ≤ n)
    (i : Fin (n - 1)) :
    syntheticDivisionOutput p a hn i =
      coeff (p.val /ₘ (X - C a)) i.val := rfl

/-- Coefficients outside the finite output range vanish, establishing that
the n-1 slots represent the entire quotient polynomial. -/
theorem syntheticDivisionOutput_support
    (p : DegreeBoundedPolynomial (F := F) n) (a : F) (hn : 2 ≤ n)
    (i : ℕ) (hi : n - 1 ≤ i) :
    coeff (p.val /ₘ (X - C a)) i = 0 :=
  syntheticDivision_quotient_support p.val a n hn p.degree_lt i hi


/-- The finite quotient view follows the exact descending recurrence used by
the Rust Vec loop. For every non-final slot k, the next slot is k+1 and the
input coefficient is c[k+1]. -/
theorem syntheticDivisionOutput_step
    (p : DegreeBoundedPolynomial (F := F) n) (a : F) (hn : 2 ≤ n)
    (i : Fin (n - 2)) :
    syntheticDivisionOutput p a hn ⟨i.val, by
      have hi := i.isLt
      omega⟩ =
      coeff p.val (i.val + 1) +
        a * syntheticDivisionOutput p a hn ⟨i.val + 1, by
          have hi := i.isLt
          omega⟩ := by
  have hrec :=
    syntheticDivision_coeff_recurrence p.val a i.val
  simpa [syntheticDivisionOutput] using hrec

/-- The final finite slot is seeded with the highest input coefficient,
matching the Rust implementation's quotient[n - 2] = coeffs[n - 1]. -/
theorem syntheticDivisionOutput_last
    (p : DegreeBoundedPolynomial (F := F) n) (a : F) (hn : 2 ≤ n) :
    syntheticDivisionOutput p a hn ⟨n - 2, by omega⟩ =
      coeff p.val (n - 1) := by
  have hidx : n - 2 + 1 = n - 1 := by omega
  have hrec :=
    syntheticDivision_coeff_recurrence p.val a (n - 2)
  rw [hidx] at hrec
  have hzero :=
    syntheticDivision_quotient_support p.val a n hn p.degree_lt
      (n - 1) (by omega)
  rw [hzero, mul_zero, add_zero] at hrec
  simpa [syntheticDivisionOutput] using hrec

/-- Evaluating the synthetic-division identity at zero gives the exact
constant-term remainder relation checked by Rust:
p(0) + a * quotient(0) = p(a).
This is polynomial-level; a separate coefficient-vector/Horner lemma is
still needed to identify both evaluations with the concrete Vec routine. -/
theorem syntheticDivision_remainder_identity
    (p : Polynomial F) (a : F) :
    eval 0 p + a * eval 0 (p /ₘ (X - C a)) = eval a p := by
  have hid := congrArg (fun r : Polynomial F => eval 0 r)
    (syntheticDivision_identity p a)
  simp only [eval_add, eval_C, eval_mul, eval_sub, eval_X, eval_zero] at hid
  linear_combination -hid


/-- The polynomial represented by a coefficient list in ascending degree
order. Thus [c₀, c₁, ..., cₙ] denotes c₀ + c₁ X + ... + cₙ Xⁿ.
This definition makes the coefficient-order convention explicit rather
than relying on an implicit array/list API. -/
noncomputable def coefficientListPolynomial (coeffs : List F) : Polynomial F :=
  coeffs.foldr (fun c p => C c + X * p) 0

/-- Evaluating the coefficient-list polynomial is the usual ascending-order
polynomial fold: c₀ + x(c₁ + x(...)). -/
theorem eval_coefficientListPolynomial (coeffs : List F) (x : F) :
    eval x (coefficientListPolynomial coeffs) =
      coeffs.foldr (fun c acc => c + x * acc) 0 := by
  induction coeffs with
  | nil =>
      simp [coefficientListPolynomial]
  | cons c cs ih =>
      change eval x (C c + X * coefficientListPolynomial cs) =
        c + x * List.foldr (fun c acc => c + x * acc) 0 cs
      simp only [eval_add, eval_C, eval_mul, eval_X]
      rw [ih]

/-- The exact Rust loop shape: iterate over the coefficient list in reverse
and update acc := acc*x + c, starting at zero. -/
def rustHornerList (coeffs : List F) (x : F) : F :=
  coeffs.reverse.foldl (fun acc c => acc * x + c) 0

/-- Reversing the coefficient list and applying the Rust fold-left loop is
equal to the ascending-order fold-right polynomial evaluation. -/
theorem foldl_reverse_horner_eq_foldr (coeffs : List F) (x : F) :
    coeffs.reverse.foldl (fun acc c => acc * x + c) 0 =
      coeffs.foldr (fun c acc => c + x * acc) 0 := by
  induction coeffs with
  | nil =>
      rfl
  | cons c cs ih =>
      simp only [List.reverse_cons, List.foldl_append, List.foldl_cons,
        List.foldl_nil, List.foldr_cons]
      rw [ih]
      ring

/-- Horner correspondence for the concrete Rust list traversal:
the reverse/fold-left implementation evaluates exactly the polynomial
whose coefficient list is in ascending degree order. This includes the
empty list (zero polynomial) and singleton lists (constant polynomials). -/
theorem rustHornerList_eq_polynomial_eval
    (coeffs : List F) (x : F) :
    rustHornerList coeffs x =
      eval x (coefficientListPolynomial coeffs) := by
  rw [rustHornerList, foldl_reverse_horner_eq_foldr]
  rw [← eval_coefficientListPolynomial]

end TSCP.Formal.DEEPALI
