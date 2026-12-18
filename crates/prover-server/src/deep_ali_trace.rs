//! Trace-commitment binding for the bound DEEP-ALI → FRI entry.
//!
//! The bound entry (`deep_ali_fri::deep_ali_fri_prove_bound`) binds the DEEP
//! points into the FRI transcript and enforces that each point lies outside
//! the trace evaluation domain. It does not, however, make the trace a
//! commitment: the verifier never receives a commitment to the trace rows, so
//! the quotient it accepts is anchored to nothing.
//!
//! This module adds the missing anchor. The producer commits the trace rows
//! through `batch_merkle::BatchMerkle` (the commitment scheme already used
//! across the stack), observes that commitment into the FRI transcript
//! *before* the DEEP points and before the quotient commitment, and ships a
//! row opening for every query index the FRI proof actually opened. The
//! verifier replays the same observation order, verifies every row opening
//! against the commitment, and only then accepts.
//!
//! What this closes, exactly:
//!
//! 1. **The trace is now a commitment on the path.** A verifier receives a
//!    Merkle commitment to the trace rows and authenticates the opened rows
//!    against it. Before this module the trace was not committed at all.
//! 2. **The commitment is bound to the quotient.** Because the trace
//!    commitment is observed before the quotient is committed, a prover that
//!    substitutes a different trace commitment changes the FRI betas and
//!    query indices and the quotient proof no longer verifies. The trace
//!    commitment cannot be swapped after the fact.
//! 3. **The openings are tied to the queries that were actually sampled.**
//!    The verifier requires one opening per FRI query index, in the proof's
//!    own order, and refuses a set that does not match index for index.
//!
//! What this still does NOT do — stated plainly, because the difference is
//! the whole remaining soundness question:
//!
//! - It does not check the DEEP-ALI algebraic identity
//!   `q(x)·(x − z) = Σ_i α_i·(t_i(x) − t_i(z))` at the sampled points. That
//!   check needs the combination weights `α_i`, which are sampled from
//!   `DeepAliChallenger` (Poseidon2 width 24, rate 7) while FRI betas come
//!   from `Challenger` (width 16, rate 8). Until Issue #39 unifies those two
//!   transcripts the verifier cannot recompute `α_i` from the same stream the
//!   prover used, and taking them from the wire would be no check at all.
//! - It does not bind `t_i(z)` — the claimed trace evaluation at the
//!   out-of-domain point — to anything. `z` is out of domain by construction,
//!   so it is not openable from a row commitment; the identity in the bullet
//!   above is what makes those claimed values meaningful, and that identity
//!   is not checked yet.
//!
//! So: the trace is committed and the commitment is bound to the proof, but
//! the quotient is not yet proven to be the DEEP-ALI combination *of* that
//! trace. This is one soundness unit, not the last one.

use batch_merkle::{new_batch_merkle, BatchMerkle};
use oracle_layer::fri_protocol::Challenger;
use p3_baby_bear::BabyBear;
use p3_challenger::CanObserve;
use p3_commit::{BatchOpeningRef, Mmcs};
use p3_matrix::dense::RowMajorMatrix;
use p3_matrix::{Dimensions, Matrix};

use crate::deep_ali_fri::{
    deep_ali_fri_prove_bound, deep_ali_fri_verify_bound, BoundError, DeepAliFriBoundOutput,
};

/// The trace commitment: a Merkle cap over the committed trace rows.
pub type TraceCommitment = <BatchMerkle as Mmcs<BabyBear>>::Commitment;
/// The opening proof type produced by the same commitment scheme.
pub type TraceOpeningProof = <BatchMerkle as Mmcs<BabyBear>>::Proof;

/// Why a trace-bound call was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TraceBindError {
    /// The bound entry refused: height, domain, point or FRI failure.
    Bound(BoundError),
    /// The trace height is not a power of two in `2 ..= 2^27`.
    TraceHeight(usize),
    /// The trace has no columns, so a row commitment carries no values.
    TraceWidth(usize),
    /// The number of openings is not the number of queries the proof opened.
    OpeningCount { expected: usize, got: usize },
    /// Opening `position` is for a different row than the query it claims.
    OpeningIndexMismatch {
        position: usize,
        expected: usize,
        got: usize,
    },
    /// Opening `position` carries the wrong number of column values.
    OpeningWidth {
        position: usize,
        expected: usize,
        got: usize,
    },
    /// Opening `position` does not verify against the trace commitment.
    OpeningRejected { position: usize },
}

impl core::fmt::Display for TraceBindError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            TraceBindError::Bound(e) => write!(f, "bound entry refused: {e}"),
            TraceBindError::TraceHeight(h) => {
                write!(f, "trace height {h} is not a power of two in 2..=2^27")
            }
            TraceBindError::TraceWidth(w) => write!(f, "trace width {w} is zero"),
            TraceBindError::OpeningCount { expected, got } => write!(
                f,
                "opening count {got} does not match the {expected} FRI query indices"
            ),
            TraceBindError::OpeningIndexMismatch {
                position,
                expected,
                got,
            } => write!(
                f,
                "opening {position} is for row {got}, but the proof opened row {expected}"
            ),
            TraceBindError::OpeningWidth {
                position,
                expected,
                got,
            } => write!(
                f,
                "opening {position} carries {got} column values, expected {expected}"
            ),
            TraceBindError::OpeningRejected { position } => {
                write!(
                    f,
                    "opening {position} does not verify against the trace commitment"
                )
            }
        }
    }
}

impl core::error::Error for TraceBindError {}

impl From<BoundError> for TraceBindError {
    fn from(e: BoundError) -> Self {
        TraceBindError::Bound(e)
    }
}

/// One authenticated trace row: the row the FRI proof sampled, the values at
/// that row, and the Merkle proof tying them to the trace commitment.
pub struct TraceRowOpening {
    /// Row index, equal to the corresponding FRI query index.
    pub index: usize,
    /// Column values at that row, in column order.
    pub row: Vec<BabyBear>,
    /// Merkle opening proof for that row under the trace commitment.
    pub proof: TraceOpeningProof,
}

/// A trace-bound DEEP-ALI → FRI output: the bound output plus the trace
/// commitment it is bound to and the opened rows the queries landed on.
pub struct TraceBoundOutput {
    /// The bound DEEP-ALI → FRI output (points already observed).
    pub fri: DeepAliFriBoundOutput,
    /// Commitment to the trace rows.
    pub trace_commitment: TraceCommitment,
    /// Trace height, needed to verify the opening dimensions.
    pub trace_height: usize,
    /// Trace width, needed to verify the opening dimensions.
    pub trace_width: usize,
    /// One opening per FRI query index, in the proof's order.
    pub openings: Vec<TraceRowOpening>,
}

/// Observe a Merkle cap into a Fiat-Shamir transcript.
///
/// The cap is observed digest by digest in root order, which is the order the
/// verifier replays. `MerkleCap` iterates as digests, not as field elements,
/// so it cannot be handed to `observe` directly.
fn observe_commitment(challenger: &mut Challenger, commitment: &TraceCommitment) {
    for digest in commitment.roots() {
        challenger.observe(*digest);
    }
}

/// Prove, committing the trace first and binding that commitment into the
/// transcript ahead of the DEEP points and the quotient commitment.
pub fn deep_ali_fri_prove_trace_bound(
    trace: &RowMajorMatrix<BabyBear>,
    quotient_coeffs: &[BabyBear],
    deep_points: &[BabyBear],
    challenger: &mut Challenger,
    num_queries: usize,
) -> Result<TraceBoundOutput, TraceBindError> {
    let height = trace.height();
    let width = trace.width();
    if height < 2 || !height.is_power_of_two() {
        return Err(TraceBindError::TraceHeight(height));
    }
    if width == 0 {
        return Err(TraceBindError::TraceWidth(width));
    }

    let mmcs = new_batch_merkle();
    let (trace_commitment, prover_data) = mmcs.commit_matrix(trace.clone());

    // Binding step 1: the trace commitment enters the transcript before
    // anything else, so every later challenge depends on it.
    observe_commitment(challenger, &trace_commitment);

    // Binding step 2: the bound entry observes the DEEP points and commits the
    // quotient into the same transcript.
    let fri = deep_ali_fri_prove_bound(
        quotient_coeffs,
        deep_points,
        height,
        challenger,
        num_queries,
    )?;

    // Binding step 3: open the rows the FRI queries actually landed on.
    let mut openings = Vec::with_capacity(fri.proof.query_indices.len());
    for &index in &fri.proof.query_indices {
        let batch_opening = mmcs.open_batch(index, &prover_data);
        let row = batch_opening
            .opened_values
            .first()
            .cloned()
            .unwrap_or_default();
        openings.push(TraceRowOpening {
            index,
            row,
            proof: batch_opening.opening_proof,
        });
    }

    Ok(TraceBoundOutput {
        fri,
        trace_commitment,
        trace_height: height,
        trace_width: width,
        openings,
    })
}

/// Verify a trace-bound output: replay the transcript in the producer's order,
/// check the bound entry, then authenticate every opened row against the trace
/// commitment.
pub fn deep_ali_fri_verify_trace_bound(
    out: &TraceBoundOutput,
    challenger: &mut Challenger,
    num_queries: usize,
) -> Result<(), TraceBindError> {
    if out.trace_width == 0 {
        return Err(TraceBindError::TraceWidth(out.trace_width));
    }

    // Same order as the producer: commitment, then points, then quotient.
    observe_commitment(challenger, &out.trace_commitment);
    deep_ali_fri_verify_bound(&out.fri, challenger, num_queries)?;

    let expected_indices = &out.fri.proof.query_indices;
    if out.openings.len() != expected_indices.len() {
        return Err(TraceBindError::OpeningCount {
            expected: expected_indices.len(),
            got: out.openings.len(),
        });
    }

    let mmcs = new_batch_merkle();
    let dimensions = [Dimensions {
        width: out.trace_width,
        height: out.trace_height,
    }];

    for (position, opening) in out.openings.iter().enumerate() {
        let expected = expected_indices[position];
        if opening.index != expected {
            return Err(TraceBindError::OpeningIndexMismatch {
                position,
                expected,
                got: opening.index,
            });
        }
        if opening.row.len() != out.trace_width {
            return Err(TraceBindError::OpeningWidth {
                position,
                expected: out.trace_width,
                got: opening.row.len(),
            });
        }

        let batch = [opening.row.clone()];
        let batch_ref = BatchOpeningRef::new(&batch, &opening.proof);
        mmcs.verify_batch(&out.trace_commitment, &dimensions, opening.index, batch_ref)
            .map_err(|_| TraceBindError::OpeningRejected { position })?;
    }

    Ok(())
}

#[cfg(test)]
mod trace_tests {
    use super::*;
    use p3_baby_bear::default_babybear_poseidon2_16;
    use p3_field::PrimeCharacteristicRing;

    /// 31 generates `F_p^*`, so it lies in no proper two-adic subgroup: an
    /// out-of-domain point independent of the code under test.
    const OUT_OF_DOMAIN: u64 = 31;

    fn challenger() -> Challenger {
        Challenger::new(default_babybear_poseidon2_16())
    }

    fn trace(height: usize, width: usize) -> RowMajorMatrix<BabyBear> {
        let values = (0..height * width)
            .map(|i| BabyBear::from_u64((i as u64) * 7 + 3))
            .collect();
        RowMajorMatrix::new(values, width)
    }

    fn quotient() -> Vec<BabyBear> {
        (1u64..=4).map(BabyBear::from_u64).collect()
    }

    fn points() -> Vec<BabyBear> {
        vec![
            BabyBear::from_u64(OUT_OF_DOMAIN),
            BabyBear::from_u64(OUT_OF_DOMAIN + 1),
        ]
    }

    fn honest() -> TraceBoundOutput {
        let t = trace(8, 2);
        let mut ch = challenger();
        deep_ali_fri_prove_trace_bound(&t, &quotient(), &points(), &mut ch, 4)
            .expect("honest trace-bound prove")
    }

    #[test]
    fn honest_trace_bound_output_verifies() {
        let out = honest();
        assert_eq!(out.openings.len(), out.fri.proof.query_indices.len());
        assert_eq!(out.trace_height, 8);
        assert_eq!(out.trace_width, 2);
        let mut ch = challenger();
        assert_eq!(deep_ali_fri_verify_trace_bound(&out, &mut ch, 4), Ok(()));
    }

    #[test]
    fn tampered_row_value_is_rejected() {
        let mut out = honest();
        out.openings[0].row[0] += BabyBear::ONE;
        let mut ch = challenger();
        assert_eq!(
            deep_ali_fri_verify_trace_bound(&out, &mut ch, 4),
            Err(TraceBindError::OpeningRejected { position: 0 })
        );
    }

    #[test]
    fn opening_for_the_wrong_row_is_rejected() {
        let mut out = honest();
        let other = (out.openings[0].index + 1) % out.trace_height;
        out.openings[0].index = other;
        let mut ch = challenger();
        assert!(matches!(
            deep_ali_fri_verify_trace_bound(&out, &mut ch, 4),
            Err(TraceBindError::OpeningIndexMismatch { position: 0, .. })
        ));
    }

    #[test]
    fn swapped_trace_commitment_is_rejected() {
        // A commitment to a different trace changes the transcript, so the FRI
        // proof produced for the original commitment no longer verifies. This
        // is the property that makes the trace commitment binding rather than
        // decorative.
        let mut out = honest();
        // A different trace: same shape, different values, so the commitment
        // differs. (A same-valued matrix would commit identically and the test
        // would pass vacuously.)
        let values = (0..8 * 2)
            .map(|i| BabyBear::from_u64((i as u64) * 13 + 101))
            .collect();
        let other = RowMajorMatrix::new(values, 2);
        let mmcs = new_batch_merkle();
        let (other_commitment, _) = mmcs.commit_matrix(other);
        out.trace_commitment = other_commitment;
        let mut ch = challenger();
        assert!(matches!(
            deep_ali_fri_verify_trace_bound(&out, &mut ch, 4),
            Err(TraceBindError::Bound(_))
        ));
    }

    #[test]
    fn missing_openings_are_rejected() {
        let mut out = honest();
        out.openings.pop();
        let mut ch = challenger();
        assert!(matches!(
            deep_ali_fri_verify_trace_bound(&out, &mut ch, 4),
            Err(TraceBindError::OpeningCount { .. })
        ));
    }

    #[test]
    fn wrong_width_row_is_rejected() {
        let mut out = honest();
        out.openings[0].row.push(BabyBear::ZERO);
        let mut ch = challenger();
        assert!(matches!(
            deep_ali_fri_verify_trace_bound(&out, &mut ch, 4),
            Err(TraceBindError::OpeningWidth { position: 0, .. })
        ));
    }

    #[test]
    fn zero_width_trace_is_refused_on_verify() {
        // A zero-width matrix has height zero, so the producer refuses it as a
        // bad height before width is ever consulted. The width guard is
        // therefore exercised where it is reachable: on a decoded output whose
        // declared width is zero.
        let mut out = honest();
        out.trace_width = 0;
        let mut ch = challenger();
        assert_eq!(
            deep_ali_fri_verify_trace_bound(&out, &mut ch, 4),
            Err(TraceBindError::TraceWidth(0))
        );
    }

    #[test]
    fn empty_matrix_is_refused_as_a_bad_height() {
        let t = RowMajorMatrix::new(Vec::new(), 0);
        let mut ch = challenger();
        assert!(matches!(
            deep_ali_fri_prove_trace_bound(&t, &quotient(), &points(), &mut ch, 4),
            Err(TraceBindError::TraceHeight(0))
        ));
    }
}
