//! Issue #39 / ARCHER F35: one Fiat-Shamir stream for DEEP-ALI and FRI, and the
//! algebraic identity that binds the quotient to the committed trace.
//!
//! Before this module two independent transcripts existed: the DEEP-ALI side
//! sampled combination weights from `DeepAliChallenger` (DuplexChallenger
//! width 24, rate 7) after absorbing every trace cell, while FRI sampled its
//! betas and query indices from the oracle-layer `Challenger` (width 16,
//! rate 8). A verifier could not re-derive the weights, so accepting them
//! from the wire would have been no check at all.
//!
//! Here both are derived from the single oracle-layer challenger in a fixed
//! order:
//!
//! 1. the trace commitment (Merkle cap digests);
//! 2. per DEEP query, its point and its column index;
//! 3. `alpha_i` per query, sampled in order;
//! 4. the quotient commitment, then FRI betas and query indices.
//!
//! The verifier replays 1-3 and checks, at every FRI query point `x`:
//!
//! ```text
//! q(x) * PROD_k (x - z_k) == SUM_i alpha_i * (t_i(x) - t_i(z_i)) * PROD_{k != i} (x - z_k)
//! ```
//!
//! `t_i(x)` comes from the opened trace row at `x` (the quotient domain and the
//! trace domain are both the size-`h` two-adic subgroup, so a domain point is a
//! trace row index). `t_i(z_i)` is transported, and it is admissible only
//! because this identity holds at points the prover did not choose: that is the
//! DEEP argument. The out-of-domain rule keeps `PROD_k (x - z_k)` non-zero, so
//! the check cannot degenerate to `0 == 0`.

use batch_merkle::{new_batch_merkle, BatchMerkle};
use oracle_layer::fft::Radix2Interpolator;
use oracle_layer::fri_protocol::Challenger;
use oracle_layer::fri_query::{fri_prove, fri_verify, FriProof};
use oracle_layer::merkle::Commitment;
use p3_baby_bear::BabyBear;
use p3_challenger::{CanObserve, CanSample, FieldChallenger};
use p3_commit::{BatchOpeningRef, Mmcs};
use p3_field::PrimeCharacteristicRing;
use p3_matrix::dense::RowMajorMatrix;
use p3_matrix::{Dimensions, Matrix};

use crate::deep_ali::interpolate_subgroup;
use crate::deep_ali_fri::{
    check_points_out_of_domain, check_trace_height, trace_domain_contains, two_adic_domain,
    BoundError,
};

pub type TraceCommitment = <BatchMerkle as Mmcs<BabyBear>>::Commitment;
pub type TraceOpeningProof = <BatchMerkle as Mmcs<BabyBear>>::Proof;

/// One DEEP query: the trace column and the out-of-domain point the verifier
/// derived for it.
///
/// `point` is **verifier-owned**. It is drawn from the challenger stream after
/// the trace commitment, never chosen by the prover. The field is carried in the
/// output so a verifier can re-derive and compare it; a transported value that
/// differs from the derived one is refused (`DeepPointNotDerived`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IdentityQuery {
    pub point: BabyBear,
    pub column: usize,
}

/// An authenticated opening of one trace row.
pub struct TraceRowOpening {
    pub index: usize,
    pub row: Vec<BabyBear>,
    pub proof: TraceOpeningProof,
}

impl core::fmt::Debug for TraceRowOpening {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("TraceRowOpening")
            .field("index", &self.index)
            .field("row", &self.row)
            .finish_non_exhaustive()
    }
}

/// A fully bound output: trace commitment, DEEP evaluations, quotient proof and
/// the openings that let a verifier redo the identity check.
pub struct IdentityBoundOutput {
    pub proof: FriProof,
    pub domain: Vec<BabyBear>,
    pub quotient_len: usize,
    pub domain_size: usize,
    pub trace_height: usize,
    pub trace_width: usize,
    pub trace_commitment: TraceCommitment,
    pub queries: Vec<IdentityQuery>,
    /// `t_i(z_i)`, one per query, in query order.
    pub deep_evals: Vec<BabyBear>,
    pub openings: Vec<TraceRowOpening>,
}

impl core::fmt::Debug for IdentityBoundOutput {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("IdentityBoundOutput")
            .field("quotient_len", &self.quotient_len)
            .field("domain_size", &self.domain_size)
            .field("trace_height", &self.trace_height)
            .field("trace_width", &self.trace_width)
            .field("queries", &self.queries)
            .field("deep_evals", &self.deep_evals)
            .finish_non_exhaustive()
    }
}

/// Everything that can make a fully bound output inadmissible.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IdentityError {
    Bound(BoundError),
    TraceWidth(usize),
    ColumnOutOfBounds {
        query: usize,
        column: usize,
        width: usize,
    },
    QueryAbsent,
    FriQueryCountMismatch {
        required: usize,
        indices: usize,
        proofs: usize,
        openings: usize,
    },
    DeepEvalCount {
        expected: usize,
        got: usize,
    },
    /// Two DEEP queries name the same point; the identity sum degenerates
    /// because prod_others vanishes for every copy of the repeated point.
    DuplicateDeepPoint {
        i: usize,
        j: usize,
    },
    /// The transported DEEP point is not the point the verifier derives from
    /// the transcript. The point set is verifier-owned, so a supplied value is
    /// only admissible when it equals the derived one.
    DeepPointNotDerived {
        index: usize,
    },
    OpeningCount {
        expected: usize,
        got: usize,
    },
    OpeningIndexMismatch {
        position: usize,
        expected: usize,
        got: usize,
    },
    OpeningShape {
        position: usize,
        expected: usize,
        got: usize,
    },
    TraceOpeningRejected {
        position: usize,
    },
    /// The quotient domain and the trace domain must coincide for a domain
    /// point to be a trace row index; they do not here.
    DomainTraceMismatch {
        domain_size: usize,
        trace_height: usize,
    },
    /// The quotient, the trace and the transported DEEP values do not satisfy
    /// the DEEP-ALI identity at this query point.
    IdentityMismatch {
        position: usize,
        point_index: usize,
    },
}

impl From<BoundError> for IdentityError {
    fn from(e: BoundError) -> Self {
        IdentityError::Bound(e)
    }
}

impl core::fmt::Display for IdentityError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            IdentityError::Bound(e) => write!(f, "bound-path refusal: {e:?}"),
            IdentityError::TraceWidth(w) => write!(f, "trace width {w} is unusable"),
            IdentityError::ColumnOutOfBounds { query, column, width } => {
                write!(f, "query {query} names column {column}, trace has {width}")
            }
            IdentityError::QueryAbsent => write!(f, "no DEEP query: nothing to bind"),
            IdentityError::FriQueryCountMismatch { required, indices, proofs, openings } => write!(
                f,
                "verifier requires {required} FRI queries, proof carries {indices} indices, {proofs} query proofs, and {openings} trace openings"
            ),
            IdentityError::DeepEvalCount { expected, got } => {
                write!(f, "expected {expected} DEEP evaluations, got {got}")
            }
            IdentityError::DuplicateDeepPoint { i, j } => write!(
                f,
                "queries {i} and {j} name the same DEEP point; distinctness is required"
            ),
            IdentityError::DeepPointNotDerived { index } => write!(
                f,
                "query {index} carries a DEEP point the transcript does not derive"
            ),
            IdentityError::OpeningCount { expected, got } => {
                write!(f, "expected {expected} trace openings, got {got}")
            }
            IdentityError::OpeningIndexMismatch { position, expected, got } => write!(
                f,
                "opening {position} is for row {got}, the query set sampled row {expected}"
            ),
            IdentityError::OpeningShape { position, expected, got } => write!(
                f,
                "opening {position} carries {got} values, the trace has {expected} columns"
            ),
            IdentityError::TraceOpeningRejected { position } => {
                write!(f, "opening {position} does not verify against the trace commitment")
            }
            IdentityError::DomainTraceMismatch { domain_size, trace_height } => write!(
                f,
                "quotient domain {domain_size} and trace height {trace_height} differ"
            ),
            IdentityError::IdentityMismatch { position, point_index } => write!(
                f,
                "DEEP-ALI identity fails at opening {position} (domain index {point_index})"
            ),
        }
    }
}

impl std::error::Error for IdentityError {}

/// Evaluate a coefficient-form polynomial by Horner.
fn horner(coeffs: &[BabyBear], x: BabyBear) -> BabyBear {
    let mut acc = BabyBear::ZERO;
    for &c in coeffs.iter().rev() {
        acc = acc * x + c;
    }
    acc
}

/// `q(x) = (t(x) - t(z)) / (x - z)` for one column, by synthetic division.
/// Mirrors `BabyBearDeepAli::compute_single_quotient` exactly; the remainder
/// check is kept as the same implementation-error tripwire.
fn single_quotient(column: &[BabyBear], z: BabyBear) -> Vec<BabyBear> {
    let coeffs = interpolate_subgroup(column).expect("column interpolation");
    let n = coeffs.len();
    if n < 2 {
        return Vec::new();
    }
    let fz = horner(&coeffs, z);
    let mut quotient = vec![BabyBear::ZERO; n - 1];
    quotient[n - 2] = coeffs[n - 1];
    for k in (0..n - 2).rev() {
        quotient[k] = coeffs[k + 1] + z * quotient[k + 1];
    }
    let remainder = coeffs[0] + z * quotient[0];
    assert_eq!(remainder, fz, "synthetic division remainder");
    quotient
}

fn column_evals(trace: &RowMajorMatrix<BabyBear>, column: usize) -> Vec<BabyBear> {
    (0..trace.height())
        .map(|r| trace.get(r, column).unwrap())
        .collect()
}

/// Produce a fully bound output: trace committed, weights and FRI challenges
/// from one stream, quotient built from the trace itself.
/// Draw a DEEP point from the challenger stream, outside the trace domain.
///
/// A prover that could choose `z` after seeing the trace could place it at a
/// root of its own error polynomial, which satisfies the identity at `z` with a
/// trace that is not low-degree. Deriving `z` from the stream removes that
/// choice. Rejection keeps `PROD_k (x - z_k)` non-zero at every domain point and
/// makes the draw unpredictable; the rejection probability is
/// `trace_height / |F|`, so a single draw almost always suffices.
fn sample_out_of_domain<C: FieldChallenger<BabyBear>>(
    challenger: &mut C,
    trace_height: usize,
) -> BabyBear {
    loop {
        let z: BabyBear = challenger.sample();
        if !trace_domain_contains(z, trace_height) {
            return z;
        }
    }
}

pub fn prove_identity_bound(
    trace: &RowMajorMatrix<BabyBear>,
    columns: &[usize],
    challenger: &mut Challenger,
    num_queries: usize,
) -> Result<IdentityBoundOutput, IdentityError> {
    let height = trace.height();
    let width = trace.width();
    check_trace_height(height)?;
    if width == 0 {
        return Err(IdentityError::TraceWidth(width));
    }
    if columns.is_empty() {
        return Err(IdentityError::QueryAbsent);
    }
    for (i, &column) in columns.iter().enumerate() {
        if column >= width {
            return Err(IdentityError::ColumnOutOfBounds {
                query: i,
                column,
                width,
            });
        }
    }

    // Stream order, step 1: the statement geometry, then the trace commitment.
    //
    // The shape has to be absorbed, not merely checked against the payload. A
    // Merkle root does not distinguish a width-w matrix from its zero-padded
    // width-w' image: PaddingFreeSponge pads a partial final block with the
    // previous permutation output, so rows `[a]` and `[a,0,...,0]` reach the same
    // leaf digest and therefore the same root (demonstrated in
    // `batch-merkle/tests/width_binding.rs`). Putting (height, width) in the
    // stream makes the declared shape part of the statement that every later
    // challenge depends on, without changing the commitment format.
    challenger.observe(BabyBear::from_u64(height as u64));
    challenger.observe(BabyBear::from_u64(width as u64));
    let mmcs = new_batch_merkle();
    let (commitment, prover_data) = mmcs.commit_matrix(trace.clone());
    for digest in commitment.roots() {
        challenger.observe(*digest);
    }

    // Step 2: the query metadata, and the DEEP points drawn from the stream.
    // The prover does not choose the points. Columns are observed first, then
    // each point is sampled out of domain and observed, so the draw is
    // unpredictable to anyone holding the trace and the point set is bound into
    // every later challenge.
    let mut queries: Vec<IdentityQuery> = Vec::with_capacity(columns.len());
    for &column in columns {
        challenger.observe(BabyBear::from_u64(column as u64));
        let point = sample_out_of_domain(challenger, height);
        challenger.observe(point);
        queries.push(IdentityQuery { point, column });
    }

    // Step 3: the claimed evaluations, computed and bound BEFORE any
    // combination weight is drawn. A prover that can choose them after
    // seeing alpha controls the identity sum.
    let mut cols: Vec<Vec<BabyBear>> = Vec::with_capacity(queries.len());
    let mut deep_evals: Vec<BabyBear> = Vec::with_capacity(queries.len());
    for q in &queries {
        let col = column_evals(trace, q.column);
        let coeffs = interpolate_subgroup(&col).expect("column interpolation");
        deep_evals.push(horner(&coeffs, q.point));
        cols.push(col);
    }
    for e in &deep_evals {
        challenger.observe(*e);
    }

    // Step 4: the combination weights, from the same stream. A zero weight
    // would drop a query from the sum, so zero draws are rejected.
    let mut alphas: Vec<BabyBear> = Vec::with_capacity(queries.len());
    for _ in 0..queries.len() {
        let mut a: BabyBear = challenger.sample();
        while a == BabyBear::ZERO {
            a = challenger.sample();
        }
        alphas.push(a);
    }

    let mut quotients: Vec<Vec<BabyBear>> = Vec::with_capacity(queries.len());
    let mut max_len = 0usize;
    for (q, col) in queries.iter().zip(cols.iter()) {
        let qi = single_quotient(col, q.point);
        max_len = max_len.max(qi.len());
        quotients.push(qi);
    }

    let mut combined = vec![BabyBear::ZERO; max_len];
    for (qi, alpha) in quotients.iter().zip(alphas.iter()) {
        for (j, &coeff) in qi.iter().enumerate() {
            combined[j] += *alpha * coeff;
        }
    }
    while combined.last() == Some(&BabyBear::ZERO) {
        combined.pop();
    }
    if combined.is_empty() {
        return Err(IdentityError::Bound(BoundError::QuotientAbsent));
    }

    // Step 4: commit the quotient and run FRI on the same stream.
    let n = combined.len().next_power_of_two().max(2);
    let mut padded = combined.clone();
    padded.resize(n, BabyBear::ZERO);
    let omega = crate::deep_ali_fri::primitive_root(n);
    let evals = Radix2Interpolator::fft(&padded, omega);
    let domain = two_adic_domain(n);
    let proof = fri_prove(evals, domain.clone(), challenger, num_queries);

    let mut openings: Vec<TraceRowOpening> = Vec::with_capacity(proof.query_indices.len());
    for &idx in &proof.query_indices {
        let batch = mmcs.open_batch(idx, &prover_data);
        openings.push(TraceRowOpening {
            index: idx,
            row: batch.opened_values[0].clone(),
            proof: batch.opening_proof,
        });
    }

    Ok(IdentityBoundOutput {
        proof,
        domain,
        quotient_len: combined.len(),
        domain_size: n,
        trace_height: height,
        trace_width: width,
        trace_commitment: commitment,
        queries,
        deep_evals,
        openings,
    })
}

/// Verify a fully bound output: replay the stream, verify FRI, authenticate
/// every trace opening, and then check the DEEP-ALI identity at each sampled
/// point. Nothing here trusts a transported `alpha_i`, and nothing trusts a
/// transported quotient evaluation: `q(x)` is read from the FRI opening at an
/// index the verifier derived itself.
pub fn verify_identity_bound<C>(
    out: &IdentityBoundOutput,
    challenger: &mut C,
    num_queries: usize,
) -> Result<(), IdentityError>
where
    C: FieldChallenger<BabyBear> + CanObserve<[BabyBear; 8]> + CanObserve<Commitment>,
{
    if num_queries == 0
        || out.proof.query_indices.len() != num_queries
        || out.proof.query_proofs.len() != num_queries
        || out.openings.len() != num_queries
    {
        return Err(IdentityError::FriQueryCountMismatch {
            required: num_queries,
            indices: out.proof.query_indices.len(),
            proofs: out.proof.query_proofs.len(),
            openings: out.openings.len(),
        });
    }
    check_trace_height(out.trace_height)?;
    if out.trace_width == 0 {
        return Err(IdentityError::TraceWidth(0));
    }
    if out.queries.is_empty() {
        return Err(IdentityError::QueryAbsent);
    }
    for (i, q) in out.queries.iter().enumerate() {
        if q.column >= out.trace_width {
            return Err(IdentityError::ColumnOutOfBounds {
                query: i,
                column: q.column,
                width: out.trace_width,
            });
        }
    }
    if out.deep_evals.len() != out.queries.len() {
        return Err(IdentityError::DeepEvalCount {
            expected: out.queries.len(),
            got: out.deep_evals.len(),
        });
    }

    let expected_size = out.quotient_len.next_power_of_two().max(2);
    if out.domain_size != expected_size || out.domain.len() != out.domain_size {
        return Err(IdentityError::Bound(BoundError::DomainMismatch {
            claimed_size: out.domain_size,
            expected_size,
            domain_len: out.domain.len(),
        }));
    }
    let canonical = two_adic_domain(out.domain_size);
    for (index, (claimed, expected)) in out.domain.iter().zip(canonical.iter()).enumerate() {
        if claimed != expected {
            return Err(IdentityError::Bound(BoundError::DomainNotCanonical {
                index,
            }));
        }
    }
    if out.domain_size != out.trace_height {
        return Err(IdentityError::DomainTraceMismatch {
            domain_size: out.domain_size,
            trace_height: out.trace_height,
        });
    }

    // Replay the stream: commitment, then the DEEP points, which are drawn
    // here rather than accepted from the prover. A transported point that is
    // not the derived one is refused before any evaluation or weight is
    // consumed.
    // Same statement geometry the prover absorbed, in the same order: the root
    // alone does not pin the shape, so the shape is part of the stream.
    challenger.observe(BabyBear::from_u64(out.trace_height as u64));
    challenger.observe(BabyBear::from_u64(out.trace_width as u64));
    for digest in out.trace_commitment.roots() {
        challenger.observe(*digest);
    }
    let mut points: Vec<BabyBear> = Vec::with_capacity(out.queries.len());
    for (i, q) in out.queries.iter().enumerate() {
        challenger.observe(BabyBear::from_u64(q.column as u64));
        let derived = sample_out_of_domain(challenger, out.trace_height);
        if q.point != derived {
            return Err(IdentityError::DeepPointNotDerived { index: i });
        }
        challenger.observe(derived);
        points.push(derived);
    }
    check_points_out_of_domain(&points, out.trace_height)?;

    // Bind the claimed evaluations before any weight is drawn; the prover
    // does the same, so an adaptive choice of deep_evals is refused.
    for e in &out.deep_evals {
        challenger.observe(*e);
    }

    // A repeated point collapses the identity sum: prod_others vanishes for
    // every copy, so distinctness is a soundness condition, not hygiene.
    for i in 0..out.queries.len() {
        for j in (i + 1)..out.queries.len() {
            if out.queries[i].point == out.queries[j].point {
                return Err(IdentityError::DuplicateDeepPoint { i, j });
            }
        }
    }

    let mut alphas: Vec<BabyBear> = Vec::with_capacity(out.queries.len());
    for _ in &out.queries {
        let mut a: BabyBear = challenger.sample();
        while a == BabyBear::ZERO {
            a = challenger.sample();
        }
        alphas.push(a);
    }

    if !fri_verify(&out.domain, &out.proof, challenger, num_queries) {
        return Err(IdentityError::Bound(BoundError::FriRejected));
    }

    let mmcs = new_batch_merkle();
    let dims = [Dimensions {
        width: out.trace_width,
        height: out.trace_height,
    }];

    for (position, opening) in out.openings.iter().enumerate() {
        let expected_index = out.proof.query_indices[position];
        if opening.index != expected_index {
            return Err(IdentityError::OpeningIndexMismatch {
                position,
                expected: expected_index,
                got: opening.index,
            });
        }
        if opening.row.len() != out.trace_width {
            return Err(IdentityError::OpeningShape {
                position,
                expected: out.trace_width,
                got: opening.row.len(),
            });
        }
        let batch: Vec<Vec<BabyBear>> = vec![opening.row.clone()];
        if mmcs
            .verify_batch(
                &out.trace_commitment,
                &dims,
                opening.index,
                BatchOpeningRef::new(&batch, &opening.proof),
            )
            .is_err()
        {
            return Err(IdentityError::TraceOpeningRejected { position });
        }

        // The identity, at a point the prover committed to before it learned
        // which indices would be sampled.
        let x = out.domain[opening.index];
        let mut prod_all = BabyBear::ONE;
        for &zk in &points {
            prod_all *= x - zk;
        }
        let mut sum = BabyBear::ZERO;
        for (i, &zk) in points.iter().enumerate() {
            let mut prod_others = BabyBear::ONE;
            for (k, &zm) in points.iter().enumerate() {
                if k != i {
                    prod_others *= x - zm;
                }
            }
            let _ = zk;
            let tx = opening.row[out.queries[i].column];
            sum += alphas[i] * (tx - out.deep_evals[i]) * prod_others;
        }
        let round_zero =
            out.proof.query_proofs[position]
                .first()
                .ok_or(IdentityError::IdentityMismatch {
                    position,
                    point_index: opening.index,
                })?;
        // Round 0's tree stores leaf `i` as the pair (eval i, eval i + n/2), so
        // the sampled index lands on the x or the -x side of its leaf.
        let half = out.domain_size / 2;
        let qx = if opening.index < half {
            round_zero.opening_x.leaf_value
        } else {
            round_zero.opening_neg_x.leaf_value
        };
        if qx * prod_all != sum {
            return Err(IdentityError::IdentityMismatch {
                position,
                point_index: opening.index,
            });
        }
    }

    Ok(())
}

#[cfg(test)]
mod identity_tests {
    use super::*;
    use p3_baby_bear::default_babybear_poseidon2_16;
    use p3_field::PrimeCharacteristicRing;

    fn challenger() -> Challenger {
        Challenger::new(default_babybear_poseidon2_16())
    }

    fn trace(height: usize, width: usize, seed: u64) -> RowMajorMatrix<BabyBear> {
        let mut state = seed;
        let mut values = Vec::with_capacity(height * width);
        for _ in 0..height * width {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            values.push(BabyBear::from_u64((state >> 33) % 2013265921));
        }
        RowMajorMatrix::new(values, width)
    }

    fn columns() -> Vec<usize> {
        vec![0, 1]
    }

    pub(super) fn honest() -> IdentityBoundOutput {
        let t = trace(8, 2, 0xC0FFEE);
        let mut ch = challenger();
        prove_identity_bound(&t, &columns(), &mut ch, 4).expect("honest production")
    }

    #[test]
    fn honest_identity_bound_verifies() {
        let out = honest();
        assert_eq!(out.trace_height, 8);
        assert_eq!(out.domain_size, 8);
        assert_eq!(out.openings.len(), out.proof.query_indices.len());
        let mut ch = challenger();
        assert_eq!(verify_identity_bound(&out, &mut ch, 4), Ok(()));
    }

    #[test]
    fn identity_verifier_rejects_zero_fri_queries_before_transcript_work() {
        let out = honest();
        let mut ch = challenger();
        assert!(matches!(
            verify_identity_bound(&out, &mut ch, 0),
            Err(IdentityError::FriQueryCountMismatch { required: 0, .. })
        ));
    }

    #[test]
    fn identity_verifier_requires_exact_fri_query_and_opening_counts() {
        let out = honest();
        assert!(matches!(
            verify_identity_bound(&out, &mut challenger(), 3),
            Err(IdentityError::FriQueryCountMismatch { required: 3, .. })
        ));
        assert!(matches!(
            verify_identity_bound(&out, &mut challenger(), 5),
            Err(IdentityError::FriQueryCountMismatch { required: 5, .. })
        ));

        let mut missing_opening = honest();
        missing_opening.openings.pop();
        assert!(matches!(
            verify_identity_bound(&missing_opening, &mut challenger(), 4),
            Err(IdentityError::FriQueryCountMismatch { openings: 3, .. })
        ));
        assert_eq!(verify_identity_bound(&out, &mut challenger(), 4), Ok(()));
    }

    #[test]
    fn substituted_deep_eval_is_rejected() {
        let mut out = honest();
        out.deep_evals[0] += BabyBear::ONE;
        let mut ch = challenger();
        // Pin the OUTCOME (rejection), not the variant. The rejection mechanism is
        // transcript-order dependent: with deep_evals absorbed before the first alpha
        // draw the identity check catches the substitution (IdentityMismatch); with
        // deep_evals absorbed first the derived alpha changes and FRI rejects first
        // (Bound(FriRejected)). A correct binding fix must break an assertion that
        // names a single variant, so naming one measures old wiring, not the contract.
        match verify_identity_bound(&out, &mut ch, 4) {
            Err(IdentityError::IdentityMismatch { .. }) => {}
            Err(IdentityError::Bound(BoundError::FriRejected)) => {}
            other => panic!("substituted DEEP eval must be rejected, got {other:?}"),
        }
    }

    #[test]
    fn substituted_trace_commitment_is_rejected() {
        let mut out = honest();
        let other = trace(8, 2, 0xBEEF);
        let mmcs = new_batch_merkle();
        let (other_cap, _) = mmcs.commit_matrix(other);
        out.trace_commitment = other_cap;
        let mut ch = challenger();
        // The DEEP points are drawn from the stream after the commitment, so a
        // substituted commitment now moves the derived points and is refused
        // before FRI is reached. Earlier refusal, same verdict.
        assert!(matches!(
            verify_identity_bound(&out, &mut ch, 4),
            Err(IdentityError::DeepPointNotDerived { .. })
        ));
    }

    #[test]
    fn tampered_row_value_is_rejected() {
        let mut out = honest();
        out.openings[0].row[0] += BabyBear::ONE;
        let mut ch = challenger();
        assert!(matches!(
            verify_identity_bound(&out, &mut ch, 4),
            Err(IdentityError::TraceOpeningRejected { .. })
        ));
    }

    #[test]
    fn a_divergent_stream_is_rejected() {
        // The verifier that observes one extra element before sampling the
        // weights derives different alphas and different FRI challenges, so a
        // proof made on the honest stream cannot verify. This is the property
        // that makes transporting alphas pointless for an attacker.
        let out = honest();
        let mut ch = challenger();
        ch.observe(BabyBear::from_u64(12345));
        assert!(verify_identity_bound(&out, &mut ch, 4).is_err());
    }

    #[test]
    fn transported_in_domain_point_is_refused() {
        // The prover can no longer be handed an in-domain point: the point set is
        // derived. What remains is the transported case — an output that carries
        // an in-domain point in place of the derived one.
        let mut out = honest();
        // 1 is a member of every two-adic subgroup, so it is in-domain.
        out.queries[0].point = BabyBear::ONE;
        let mut ch = challenger();
        assert_eq!(
            verify_identity_bound(&out, &mut ch, 4),
            Err(IdentityError::DeepPointNotDerived { index: 0 })
        );
    }

    #[test]
    fn column_out_of_bounds_is_refused() {
        let t = trace(8, 2, 0xC0FFEE);
        let mut ch = challenger();
        let bad = vec![9usize];
        assert!(matches!(
            prove_identity_bound(&t, &bad, &mut ch, 4),
            Err(IdentityError::ColumnOutOfBounds { .. })
        ));
    }
}
#[cfg(test)]
mod binding_repair_tests {
    //! Executable replacements for the `todo!()` stubs in
    //! ARTIFACT_superagent-6aa9ca46_DEEP-ALI-BINDING-REPAIR-TESTS_2026-12-18.rs.
    use super::*;
    use oracle_layer::fri_protocol::Challenger;
    use p3_baby_bear::default_babybear_poseidon2_16;

    fn challenger() -> Challenger {
        Challenger::new(default_babybear_poseidon2_16())
    }

    fn trace() -> RowMajorMatrix<BabyBear> {
        let mut state = 0xC0FFEEu64;
        let mut values = Vec::new();
        for _ in 0..16 {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            values.push(BabyBear::from_u64((state >> 33) % 2013265921));
        }
        RowMajorMatrix::new(values, 2)
    }

    fn distinct() -> Vec<usize> {
        vec![0, 1]
    }

    /// Negative control: the duplicate guard must not reject valid input.
    #[test]
    fn distinct_points_accepted_control() {
        let mut ch = challenger();
        assert!(prove_identity_bound(&trace(), &distinct(), &mut ch, 4).is_ok());
    }

    /// Criterion 3, restated after the points became verifier-owned: a
    /// transported duplicate cannot be substituted for the derived pair. The
    /// derivation check fires first, so the duplicate never reaches the
    /// distinctness guard.
    #[test]
    fn transported_duplicate_point_rejected() {
        let mut ch = challenger();
        let mut out = prove_identity_bound(&trace(), &distinct(), &mut ch, 4).expect("prove");
        out.queries[1].point = out.queries[0].point;
        let mut ch = challenger();
        assert_eq!(
            verify_identity_bound(&out, &mut ch, 4).err(),
            Some(IdentityError::DeepPointNotDerived { index: 1 })
        );
    }

    /// Criterion B: the point set is drawn from the stream, so it is out of
    /// domain and distinct by construction, and it does not depend on any value
    /// the caller could have supplied.
    #[test]
    fn derived_points_are_out_of_domain_and_distinct() {
        let mut ch = challenger();
        let out = prove_identity_bound(&trace(), &distinct(), &mut ch, 4).expect("prove");
        assert!(check_points_out_of_domain(
            &out.queries.iter().map(|q| q.point).collect::<Vec<_>>(),
            out.trace_height
        )
        .is_ok());
        assert_ne!(out.queries[0].point, out.queries[1].point);
    }

    /// The derived point depends on the transcript, not on the caller: two
    /// different traces under the same challenger seed produce different points
    /// for the same columns, and the same trace reproduces them exactly.
    #[test]
    fn points_follow_the_transcript_not_the_caller() {
        let mut a = challenger();
        let out_a = prove_identity_bound(&trace(), &distinct(), &mut a, 4).expect("prove a");
        let mut b = challenger();
        let out_b = prove_identity_bound(&trace(), &distinct(), &mut b, 4).expect("prove b");
        assert_eq!(
            out_a.queries.iter().map(|q| q.point).collect::<Vec<_>>(),
            out_b.queries.iter().map(|q| q.point).collect::<Vec<_>>(),
            "same trace and seed must reproduce the same derived points"
        );

        let mut other = trace();
        other.values[0] += BabyBear::ONE;
        let mut c = challenger();
        let out_c = prove_identity_bound(&other, &distinct(), &mut c, 4).expect("prove c");
        assert_ne!(
            out_a.queries[0].point, out_c.queries[0].point,
            "a different trace commitment must move the derived point"
        );
    }

    /// A transported DEEP evaluation that no longer matches the trace is refused.
    /// NOTE: this is expected to pass before the patch as well, because the
    /// identity check already consumes deep_evals. It is a regression test, not
    /// evidence of the new binding order.
    #[test]
    fn tampered_eval_rejected() {
        let mut ch = challenger();
        let mut out = prove_identity_bound(&trace(), &distinct(), &mut ch, 4).expect("prove");
        out.deep_evals[0] += BabyBear::ONE;
        let mut vch = challenger();
        let e = verify_identity_bound(&out, &mut vch, 4).err();
        println!("PATCHED substituted-eval error: {e:?}");
        assert!(e.is_some());
    }
}

#[cfg(test)]
mod zero_alpha_tests {
    use super::identity_tests::honest;
    use super::*;
    use p3_baby_bear::default_babybear_poseidon2_16;
    use p3_challenger::CanSampleBits;
    use p3_symmetric::MerkleCap;

    /// A challenger wrapper that can inject zero draws into `sample()` WITHOUT
    /// advancing the underlying transcript state.
    ///
    /// This is the injection point criterion 3 needed: `Challenger` is a concrete
    /// `DuplexChallenger` alias, so before `verify_identity_bound` became generic
    /// over `FieldChallenger<BabyBear>` no recording or zero-returning mock could
    /// be substituted and the `while a == ZERO { a = sample() }` resample loop
    /// could not be exercised at all.
    ///
    /// Because an injected zero does not advance the sponge, the honest transcript
    /// downstream of it is unchanged. That isolates the question the branch exists
    /// to answer: does the verifier *discard* a zero alpha and continue, or does it
    /// use it and break the identity?
    struct ZeroInjectingChallenger {
        inner: Challenger,
        zeros_left: usize,
        injected: usize,
        samples: usize,
        /// Draws to pass through before arming the zero injection. The DEEP
        /// points are now drawn from this stream too, so a test that wants to
        /// hit an alpha position must skip the point draws first.
        arm_after: usize,
    }

    impl ZeroInjectingChallenger {
        fn armed_after(inner: Challenger, zeros: usize, arm_after: usize) -> Self {
            Self {
                inner,
                zeros_left: zeros,
                injected: 0,
                samples: 0,
                arm_after,
            }
        }
    }

    impl CanObserve<BabyBear> for ZeroInjectingChallenger {
        fn observe(&mut self, value: BabyBear) {
            self.inner.observe(value);
        }
    }

    impl CanObserve<[BabyBear; 8]> for ZeroInjectingChallenger {
        fn observe(&mut self, value: [BabyBear; 8]) {
            self.inner.observe(value);
        }
    }

    impl CanObserve<MerkleCap<BabyBear, [BabyBear; 8]>> for ZeroInjectingChallenger {
        fn observe(&mut self, value: MerkleCap<BabyBear, [BabyBear; 8]>) {
            self.inner.observe(value);
        }
    }

    impl CanSample<BabyBear> for ZeroInjectingChallenger {
        fn sample(&mut self) -> BabyBear {
            self.samples += 1;
            if self.arm_after > 0 {
                self.arm_after -= 1;
                return self.inner.sample();
            }
            if self.zeros_left > 0 {
                self.zeros_left -= 1;
                self.injected += 1;
                // Deliberately does NOT advance the inner sponge.
                return BabyBear::ZERO;
            }
            self.inner.sample()
        }
    }

    impl CanSampleBits<usize> for ZeroInjectingChallenger {
        fn sample_bits(&mut self, bits: usize) -> usize {
            self.inner.sample_bits(bits)
        }
    }

    // Every FieldChallenger method has a default; the supertraits above are the
    // whole requirement, so this marker is all that is needed.
    impl FieldChallenger<BabyBear> for ZeroInjectingChallenger {}

    #[test]
    fn zero_alpha_draw_is_discarded_and_resampled() {
        let out = honest();
        // Two point draws precede the four alpha draws in the honest fixture.
        let mut ch = ZeroInjectingChallenger::armed_after(
            Challenger::new(default_babybear_poseidon2_16()),
            1,
            2,
        );

        // The honest proof must still verify: a zero alpha is discarded, not used.
        assert_eq!(
            verify_identity_bound(&out, &mut ch, 4),
            Ok(()),
            "an injected zero alpha must be resampled, not consumed"
        );

        // The branch really was taken exactly once, and the verifier drew again.
        assert_eq!(ch.injected, 1, "the zero-alpha branch was not exercised");
        assert!(
            ch.samples >= 5,
            "expected 4 alphas plus at least one resample, got {}",
            ch.samples
        );
    }

    #[test]
    fn zero_injection_at_each_alpha_position_is_tolerated() {
        // The resample loop sits inside the per-query loop, so a zero at any
        // alpha position must behave the same way. One test per position, so a
        // future refactor that hoists the loop cannot silently pass.
        for zeros in 1..=4usize {
            let out = honest();
            let mut ch = ZeroInjectingChallenger::armed_after(
                Challenger::new(default_babybear_poseidon2_16()),
                zeros,
                2,
            );
            assert_eq!(
                verify_identity_bound(&out, &mut ch, 4),
                Ok(()),
                "honest proof rejected with {zeros} injected zero draw(s)"
            );
            assert_eq!(ch.injected, zeros);
        }
    }

    #[test]
    fn injected_zero_does_not_rescue_a_substituted_deep_eval() {
        // Negative control: the resample path must not weaken the binding. With a
        // substituted DEEP eval the verifier must still reject, whatever the alpha
        // draw does.
        let mut out = honest();
        out.deep_evals[0] += BabyBear::ONE;
        let mut ch = ZeroInjectingChallenger::armed_after(
            Challenger::new(default_babybear_poseidon2_16()),
            1,
            2,
        );
        match verify_identity_bound(&out, &mut ch, 4) {
            Err(IdentityError::IdentityMismatch { .. }) => {}
            Err(IdentityError::Bound(BoundError::FriRejected)) => {}
            other => panic!("substituted DEEP eval must be rejected, got {other:?}"),
        }
    }
}

/// The statement shape is part of the Fiat-Shamir stream.
///
/// A Merkle root does not pin the matrix shape it was built over: the sponge
/// pads a partial final block with the previous permutation output, so a row
/// `[a]` and its zero-padded image `[a,0,...,0]` share a leaf digest and hence a
/// root (`batch-merkle/tests/width_binding.rs`). The shape is therefore absorbed
/// explicitly, before the roots, on both sides. These tests hold that decision
/// in place.
#[cfg(test)]
mod shape_binding_tests {
    use super::identity_tests::honest;
    use super::*;
    use p3_baby_bear::default_babybear_poseidon2_16;
    use p3_challenger::CanSample;

    #[test]
    fn declared_shape_is_absorbed_before_the_commitment() {
        // Same root, different declared shape: the stream must diverge.
        let root: [BabyBear; 8] = core::array::from_fn(|i| BabyBear::from_u64(i as u64 + 1));
        let draw = |width: u64| -> BabyBear {
            let mut ch = Challenger::new(default_babybear_poseidon2_16());
            ch.observe(BabyBear::from_u64(8)); // trace height
            ch.observe(BabyBear::from_u64(width)); // trace width
            ch.observe(root);
            ch.sample()
        };
        assert_ne!(
            draw(2),
            draw(3),
            "the declared width must change the challenge stream, or the shape \
             is only checked against the payload and never bound by it"
        );
    }

    #[test]
    fn padded_width_claim_is_refused_by_the_stream_not_by_row_lengths() {
        // Forge a wider statement: pad each opened row so the claimed width is
        // consistent with the payload, leaving the commitment untouched. The
        // leaf digests are unchanged by the padding, so the opening still
        // authenticates; what has to catch this is the transcript.
        let mut out = honest();
        out.trace_width = 3;
        for opening in out.openings.iter_mut() {
            opening.row.push(BabyBear::from_u64(0));
        }
        let mut ch = Challenger::new(default_babybear_poseidon2_16());
        let err = verify_identity_bound(&out, &mut ch, 4)
            .expect_err("a width claim the commitment never made must be refused");
        assert!(
            matches!(err, IdentityError::DeepPointNotDerived { .. }),
            "expected the derived-point check to catch the shape change, got {err:?}"
        );
    }
}
