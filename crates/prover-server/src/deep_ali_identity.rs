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
use p3_baby_bear::BabyBear;
use p3_challenger::{CanObserve, CanSample};
use p3_commit::{BatchOpeningRef, Mmcs};
use p3_field::PrimeCharacteristicRing;
use p3_matrix::dense::RowMajorMatrix;
use p3_matrix::{Dimensions, Matrix};

use crate::deep_ali::interpolate_subgroup;
use crate::deep_ali_fri::{
    check_points_out_of_domain, check_trace_height, two_adic_domain, BoundError,
};

pub type TraceCommitment = <BatchMerkle as Mmcs<BabyBear>>::Commitment;
pub type TraceOpeningProof = <BatchMerkle as Mmcs<BabyBear>>::Proof;

/// One DEEP query: the out-of-domain point and the trace column it is drawn from.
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
    /// `quotient_len` is the quotient's degree bound. Zero means a constant
    /// quotient, which collapses to the same `expected_size` as the honest
    /// minimum (H=2, `quotient_len = 1`) and is therefore not distinguishable
    /// by the shape checks. Refused explicitly rather than arithmetically.
    QuotientLen(usize),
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
            IdentityError::QuotientLen(n) => {
                write!(f, "quotient_len {n} is not an admissible quotient degree bound")
            }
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
pub fn prove_identity_bound(
    trace: &RowMajorMatrix<BabyBear>,
    queries: &[IdentityQuery],
    challenger: &mut Challenger,
    num_queries: usize,
) -> Result<IdentityBoundOutput, IdentityError> {
    let height = trace.height();
    let width = trace.width();
    check_trace_height(height)?;
    if width == 0 {
        return Err(IdentityError::TraceWidth(width));
    }
    if queries.is_empty() {
        return Err(IdentityError::QueryAbsent);
    }
    for (i, q) in queries.iter().enumerate() {
        if q.column >= width {
            return Err(IdentityError::ColumnOutOfBounds {
                query: i,
                column: q.column,
                width,
            });
        }
    }
    let points: Vec<BabyBear> = queries.iter().map(|q| q.point).collect();
    check_points_out_of_domain(&points, height)?;

    // Stream order, step 1: the trace commitment.
    let mmcs = new_batch_merkle();
    let (commitment, prover_data) = mmcs.commit_matrix(trace.clone());
    for digest in commitment.roots() {
        challenger.observe(*digest);
    }

    // Step 2: the public query metadata.
    for q in queries {
        challenger.observe(q.point);
        challenger.observe(BabyBear::from_u64(q.column as u64));
    }

    // Step 3: the combination weights, from the same stream.
    let mut alphas: Vec<BabyBear> = Vec::with_capacity(queries.len());
    for _ in queries {
        let a: BabyBear = challenger.sample();
        alphas.push(a);
    }

    let mut quotients: Vec<Vec<BabyBear>> = Vec::with_capacity(queries.len());
    let mut deep_evals: Vec<BabyBear> = Vec::with_capacity(queries.len());
    let mut max_len = 0usize;
    for q in queries {
        let col = column_evals(trace, q.column);
        let coeffs = interpolate_subgroup(&col).expect("column interpolation");
        deep_evals.push(horner(&coeffs, q.point));
        let qi = single_quotient(&col, q.point);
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
        queries: queries.to_vec(),
        deep_evals,
        openings,
    })
}

/// Verify a fully bound output: replay the stream, verify FRI, authenticate
/// every trace opening, and then check the DEEP-ALI identity at each sampled
/// point. Nothing here trusts a transported `alpha_i`, and nothing trusts a
/// transported quotient evaluation: `q(x)` is read from the FRI opening at an
/// index the verifier derived itself.
pub fn verify_identity_bound(
    out: &IdentityBoundOutput,
    challenger: &mut Challenger,
    num_queries: usize,
) -> Result<(), IdentityError> {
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
    // Shape metadata is not bound into the transcript, so it must not be
    // malleable into an impossible value that the arithmetic below tolerates.
    if out.quotient_len == 0 {
        return Err(IdentityError::QuotientLen(0));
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
    let points: Vec<BabyBear> = out.queries.iter().map(|q| q.point).collect();
    check_points_out_of_domain(&points, out.trace_height)?;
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

    // Replay the stream: commitment, query metadata, weights.
    for digest in out.trace_commitment.roots() {
        challenger.observe(*digest);
    }
    for q in &out.queries {
        challenger.observe(q.point);
        challenger.observe(BabyBear::from_u64(q.column as u64));
    }
    let mut alphas: Vec<BabyBear> = Vec::with_capacity(out.queries.len());
    for _ in &out.queries {
        let a: BabyBear = challenger.sample();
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

    /// 31 generates F_p^* (order p-1 = 2^27 * 15), so it lies in no proper
    /// two-adic subgroup: a point the verifier must refuse as in-domain is
    /// derived independently of the code under test.
    const OUT_OF_DOMAIN: u64 = 31;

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

    fn queries() -> Vec<IdentityQuery> {
        vec![
            IdentityQuery {
                point: BabyBear::from_u64(OUT_OF_DOMAIN),
                column: 0,
            },
            IdentityQuery {
                point: BabyBear::from_u64(OUT_OF_DOMAIN + 7),
                column: 1,
            },
        ]
    }

    fn honest() -> IdentityBoundOutput {
        let t = trace(8, 2, 0xC0FFEE);
        let mut ch = challenger();
        prove_identity_bound(&t, &queries(), &mut ch, 4).expect("honest production")
    }


    /// DEFECT PIN (2026-12-18): an honest H=2 proof whose `quotient_len` is
    /// mutated to 0 verifies. `expected_size = quotient_len.next_power_of_two().max(2)`
    /// collapses to 2 at the minimum height, which equals `domain_size` and
    /// `trace_height`, so every shape check passes and the impossible shape is
    /// indistinguishable from the honest `quotient_len = 1`.
    ///
    /// Pinned as a REGRESSION test: the guard (`IdentityError::QuotientLen`)
    /// rejects the mutated shape.
    #[test]
    fn defect_quotient_len_zero_is_accepted_at_minimum_height() {
        let t = trace(2, 2, 0xBEEF);
        let mut out = prove_identity_bound(&t, &queries(), &mut challenger(), 4)
            .expect("honest H=2 production");
        assert_eq!(out.trace_height, 2);
        assert_eq!(out.quotient_len, 1, "honest quotient_len at H=2");

        out.quotient_len = 0;
        assert_eq!(
            verify_identity_bound(&out, &mut challenger(), 4),
            Err(IdentityError::QuotientLen(0)),
            "quotient_len = 0 must be refused at H=2"
        );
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
        assert!(matches!(
            verify_identity_bound(&out, &mut ch, 4),
            Err(IdentityError::IdentityMismatch { .. })
        ));
    }

    #[test]
    fn substituted_trace_commitment_is_rejected() {
        let mut out = honest();
        let other = trace(8, 2, 0xBEEF);
        let mmcs = new_batch_merkle();
        let (other_cap, _) = mmcs.commit_matrix(other);
        out.trace_commitment = other_cap;
        let mut ch = challenger();
        assert!(matches!(
            verify_identity_bound(&out, &mut ch, 4),
            Err(IdentityError::Bound(BoundError::FriRejected))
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
    fn in_domain_point_is_refused() {
        let t = trace(8, 2, 0xC0FFEE);
        let mut ch = challenger();
        // 1 is a member of every two-adic subgroup, so it is in-domain.
        let bad = vec![IdentityQuery {
            point: BabyBear::ONE,
            column: 0,
        }];
        assert!(matches!(
            prove_identity_bound(&t, &bad, &mut ch, 4),
            Err(IdentityError::Bound(BoundError::PointInTraceDomain { .. }))
        ));
    }

    #[test]
    fn column_out_of_bounds_is_refused() {
        let t = trace(8, 2, 0xC0FFEE);
        let mut ch = challenger();
        let bad = vec![IdentityQuery {
            point: BabyBear::from_u64(OUT_OF_DOMAIN),
            column: 9,
        }];
        assert!(matches!(
            prove_identity_bound(&t, &bad, &mut ch, 4),
            Err(IdentityError::ColumnOutOfBounds { .. })
        ));
    }
}
