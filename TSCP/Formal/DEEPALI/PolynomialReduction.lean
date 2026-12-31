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


end TSCP.Formal.DEEPALI
