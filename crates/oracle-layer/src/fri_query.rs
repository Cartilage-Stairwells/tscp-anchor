/// 2^rounds * terminal_coeff_bound(D, rounds) - 1
/// ```
///
/// and the exclusive bound is `2^rounds * terminal_coeff_bound(D, rounds)`.
///
/// **Exactness.** `terminal_coeff_bound(D, r) == ceil(D / 2^r)`, so
///
/// ```text
/// effective_degree_bound(D, r) == D  <=>  2^r * ceil(D / 2^r) == D  <=>  2^r | D
/// ```
///
/// When `2^r` does not divide `D`, the verifier silently accepts up to
/// `2^r - 1` degrees above the stated claim. That slack is invisible in the
/// terminal coefficient count, so it must be closed here or stated as a term in
/// the soundness target.
/// Saturates at `usize::MAX` when the mathematical bound does not fit in a
/// `usize`. Saturation is a reporting convenience for an unbounded quantity, so
/// **do not decide exactness from this value**: a saturated product can land
/// back on the claimed bound and read as exact when it is not. Use
/// [`terminal_bound_is_exact`], which tests divisibility directly.
pub fn effective_degree_bound(degree_bound: usize, rounds: usize) -> usize {
    if degree_bound == 0 {
        return 0;
    }
    let coeffs = terminal_coeff_bound(degree_bound, rounds);
    if coeffs == 0 {
        return 0;
    }
    if rounds >= usize::BITS as usize {
        return usize::MAX;
    }
    coeffs.saturating_mul(1usize << rounds)
}

/// Whether the enforced bound equals the claimed bound at this shape.
///
/// True exactly when `2^rounds` divides `degree_bound`. See
/// [`effective_degree_bound`] for the derivation.
pub fn terminal_bound_is_exact(degree_bound: usize, rounds: usize) -> bool {
    if degree_bound == 0 {
        return false;
    }
    // `2^rounds | D` is exactly `v2(D) >= rounds`, with no product to overflow.
    // A fold count at or above the word size cannot divide a nonzero `usize`.
    if rounds >= usize::BITS as usize {
        return false;
    }
    (degree_bound.trailing_zeros() as usize) >= rounds
}

/// The largest fold count at or below `max_rounds` that keeps the terminal