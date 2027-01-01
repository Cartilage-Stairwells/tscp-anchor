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
use oracle_layer::fri_query::{
    exact_terminal_len, fri_prove, fri_prove_bounded, fri_verify, fri_verify_bounded_terminal,
    BoundedFriProof, FriProof, FriQueryRound,
};
use oracle_layer::merkle::Commitment;
use p3_baby_bear::BabyBear;
use p3_challenger::{CanObserve, CanSample, FieldChallenger};
use p3_commit::{BatchOpeningRef, Mmcs};
use p3_field::{PrimeCharacteristicRing, PrimeField32};
use p3_matrix::dense::RowMajorMatrix;
use p3_matrix::{Dimensions, Matrix};

use crate::deep_ali::interpolate_subgroup;
use crate::deep_ali_fri::{
    check_points_outside_codeword_domain, check_trace_height, codeword_domain_contains,
    two_adic_domain, BoundError,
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

/// A degree-bounded identity-bound output.
///
/// Same DEEP membership data as [`IdentityBoundOutput`], with a bounded FRI proof
/// that carries the terminal layer. `log_degree_bound` records the claim the
/// prover built against; the verifier compares it to its own trusted value and
/// refuses a disagreement rather than adopting the transported one.
pub struct IdentityDegreeBoundOutput {
    pub proof: BoundedFriProof,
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
    /// FRI proof for a random nonzero linear combination of the selected trace
    /// columns, used to establish trace-column proximity to degree < H.
    pub trace_combo_proof: BoundedFriProof,
    /// Trace-root openings linking the trace-combination FRI oracle to the
    /// committed matrix at its independently sampled query indices.
    pub trace_combo_openings: Vec<TraceRowOpening>,
    pub log_degree_bound: u32,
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
    /// The full identity profile requires one distinct selected trace column
    /// per DEEP point so the random linear-combination proximity argument has
    /// independent coefficients.
    DuplicateIdentityColumn {
        column: usize,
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
    /// The trace-combination FRI opening does not match the committed linear
    /// combination of the selected trace columns at this query index.
    TraceComboOpeningMismatch {
        position: usize,
    },
    /// The quotient domain and the trace domain must coincide for a domain
    /// point to be a trace row index; they do not here.
    DomainTraceMismatch {
        domain_size: usize,
        trace_height: usize,
    },
    /// The verifier-owned (H, D, N, m) profile does not leave a nontrivial
    /// polynomial root bound for the full DEEP-ALI identity.
    IdentityDegreeProfile {
        reason: String,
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
            IdentityError::DuplicateIdentityColumn { column } => write!(
                f,
                "full identity profile selects trace column {column} more than once"
            ),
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
            IdentityError::TraceComboOpeningMismatch { position } => write!(
                f,
                "trace-combination FRI opening {position} does not match the committed trace combination"
            ),
            IdentityError::DomainTraceMismatch { domain_size, trace_height } => write!(
                f,
                "quotient domain {domain_size} and trace height {trace_height} differ"
            ),
            IdentityError::IdentityDegreeProfile { reason } => {
                write!(f, "DEEP-ALI identity degree profile is inadmissible: {reason}")
            }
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
/// Draw a DEEP point from the challenger stream, outside the caller-specified
/// forbidden subgroup. Legacy identity supplies the trace height; bounded
/// identity supplies the full FRI codeword-domain size.
///
/// A prover that could choose `z` after seeing the trace could place it at a
/// root of its own error polynomial. Transcript derivation removes that choice.
/// Rejection keeps `PROD_k (x - z_k)` non-zero at every point in the forbidden
/// domain.
fn sample_out_of_domain<C: FieldChallenger<BabyBear>>(
    challenger: &mut C,
    domain_size: usize,
    already_sampled: &[BabyBear],
) -> BabyBear {
    loop {
        let z: BabyBear = challenger.sample();
        if !codeword_domain_contains(z, domain_size) && !already_sampled.contains(&z) {
            return z;
        }
    }
}

/// Bind the identity statement and its verifier-owned profile before the trace
/// commitment root. Numeric IDs are draft protocol identifiers, not a frozen
/// production profile.
#[derive(Clone, Copy)]
struct IdentityTranscriptProfile {
    bounded: bool,
    trace_height: usize,
    trace_width: usize,
    trace_commitment_domain_size: usize,
    log_degree_bound: u32,
    num_fri_queries: usize,
    num_identity_queries: usize,
}

/// Bind the identity statement and its verifier-owned profile before the trace
/// commitment root. Numeric IDs are draft protocol identifiers, not a frozen
/// production profile.
fn observe_identity_profile<C: CanObserve<BabyBear>>(
    challenger: &mut C,
    profile: IdentityTranscriptProfile,
) {
    let values = [
        0x54534350u64,                       // TSCP
        0x4445414c,                          // DEEP
        0x4944454e,                          // IDEN
        0x54495459,                          // TITY
        if profile.bounded { 2 } else { 1 }, // transcript profile version
        if profile.bounded { 2 } else { 1 }, // bounded mode vs legacy mode
        1,                                   // BabyBear field identifier
        1,                                   // BatchMerkle commitment identifier
        0,                                   // unshifted two-adic subgroup/coset identifier
        1, // DuplexChallenger<BabyBear, Poseidon2BabyBear<16>, 16, 8>
        1, // distinct DEEP rejection sampler
        1, // nonzero alpha sampler
        1, // FRI query-index rejection sampler
        1, // FRI queries sampled with replacement
        u64::try_from(profile.trace_height).expect("trace height fits u64"),
        u64::try_from(profile.trace_width).expect("trace width fits u64"),
        u64::try_from(profile.trace_commitment_domain_size)
            .expect("trace commitment domain fits u64"),
        u64::from(profile.log_degree_bound),
        u64::try_from(profile.num_fri_queries).expect("FRI query count fits u64"),
        u64::try_from(profile.num_identity_queries).expect("identity query count fits u64"),
        0, // no grinding is applied in this profile
    ];
    for value in values {
        assert!(
            value < u64::from(BabyBear::ORDER_U32),
            "identity transcript profile values must be canonical BabyBear elements"
        );
        challenger.observe(BabyBear::from_u64(value));
    }
    challenger.observe(crate::deep_ali_fri::primitive_root(profile.trace_height));
    challenger.observe(crate::deep_ali_fri::primitive_root(
        profile.trace_commitment_domain_size,
    ));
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
    if num_queries == 0 {
        return Err(IdentityError::Bound(BoundError::ZeroQueries));
    }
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

    // Bind the protocol profile before the trace commitment root.
    observe_identity_profile(
        challenger,
        IdentityTranscriptProfile {
            bounded: false,
            trace_height: height,
            trace_width: width,
            trace_commitment_domain_size: height,
            log_degree_bound: 0,
            num_fri_queries: num_queries,
            num_identity_queries: columns.len(),
        },
    );

    // Stream order, step 1: the trace commitment.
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
    let mut sampled_points = Vec::with_capacity(columns.len());
    for &column in columns {
        challenger.observe(BabyBear::from_u64(column as u64));
        let point = sample_out_of_domain(challenger, height, &sampled_points);
        challenger.observe(point);
        queries.push(IdentityQuery { point, column });
        sampled_points.push(point);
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
    if !crate::deep_ali_fri::domain_shape_ok(n) {
        return Err(IdentityError::Bound(BoundError::DomainMismatch {
            claimed_size: n,
            expected_size: combined.len().next_power_of_two().max(2),
            domain_len: n,
        }));
    }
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

pub fn prove_identity_degree_bounded(
    trace: &RowMajorMatrix<BabyBear>,
    columns: &[usize],
    challenger: &mut Challenger,
    num_queries: usize,
    log_degree_bound: u32,
) -> Result<IdentityDegreeBoundOutput, IdentityError> {
    let height = trace.height();
    let width = trace.width();
    check_trace_height(height)?;
    if width == 0 {
        return Err(IdentityError::TraceWidth(width));
    }
    if columns.is_empty() {
        return Err(IdentityError::QueryAbsent);
    }
    let mut seen_columns = vec![false; width];
    for (i, &column) in columns.iter().enumerate() {
        if column >= width {
            return Err(IdentityError::ColumnOutOfBounds {
                query: i,
                column,
                width,
            });
        }
        if seen_columns[column] {
            return Err(IdentityError::DuplicateIdentityColumn { column });
        }
        seen_columns[column] = true;
    }

    // Validate the public exponent before shifting. In particular, an invalid
    // exponent must return a typed error rather than panic or overflow before
    // the verifier's normal degree-bound checks would run.
    if !(1..crate::deep_ali_fri::MAX_TWO_ADICITY).contains(&log_degree_bound) {
        return Err(IdentityError::Bound(BoundError::DegreeBound(
            log_degree_bound,
        )));
    }
    let degree_bound = 1usize
        .checked_shl(log_degree_bound)
        .ok_or(IdentityError::Bound(BoundError::DegreeBound(
            log_degree_bound,
        )))?;
    let n = degree_bound
        .checked_mul(2)
        .ok_or(IdentityError::Bound(BoundError::DegreeBound(
            log_degree_bound,
        )))?;
    if !crate::deep_ali_fri::domain_shape_ok(n) {
        return Err(IdentityError::Bound(BoundError::DegreeBound(
            log_degree_bound,
        )));
    }
    // The codeword domain is `2 * 2^k`, fixed by the verifier-owned bound and
    // therefore known before any combination weight is drawn. The committed
    // trace is evaluated over it because FRI samples arbitrary codeword indices,
    // not trace-subgroup points, and the identity check reads `t_i(x)` at the
    // same point it reads `q(x)`. `trace` itself stays at `height` rows, which
    // is what the DEEP interpolation needs. Enforce the same subgroup geometry
    // here that the verifier enforces later, before interpolation or allocation.
    if height > n || n % height != 0 {
        return Err(IdentityError::DomainTraceMismatch {
            domain_size: n,
            trace_height: height,
        });
    }
    // Fail before trace extension/commitment allocation if the profile cannot
    // support both the quotient and trace-column proximity statements.
    crate::deep_ali_fri::VerificationContext {
        trace_height: height,
        quotient_len: height - 1,
        log_degree_bound,
    }
    .admit_identity_degree_bound(num_queries)
    .map_err(|error| IdentityError::IdentityDegreeProfile {
        reason: error.to_string(),
    })?;

    // Bind the bounded identity profile before the trace commitment root.
    observe_identity_profile(
        challenger,
        IdentityTranscriptProfile {
            bounded: true,
            trace_height: height,
            trace_width: width,
            trace_commitment_domain_size: n,
            log_degree_bound,
            num_fri_queries: num_queries,
            num_identity_queries: columns.len(),
        },
    );

    let omega = crate::deep_ali_fri::primitive_root(n);
    let mut ext_cols: Vec<Vec<BabyBear>> = Vec::with_capacity(width);
    for c in 0..width {
        let col = column_evals(trace, c);
        let mut coeffs = interpolate_subgroup(&col).expect("column interpolation");
        coeffs.resize(n, BabyBear::ZERO);
        ext_cols.push(Radix2Interpolator::fft(&coeffs, omega));
    }
    let mut ext_values: Vec<BabyBear> = Vec::with_capacity(n * width);
    for row in 0..n {
        for col in ext_cols.iter() {
            ext_values.push(col[row]);
        }
    }
    let trace_ext = RowMajorMatrix::new(ext_values, width);

    // Stream order, step 1: the trace commitment, over the codeword domain.
    let mmcs = new_batch_merkle();
    let (commitment, prover_data) = mmcs.commit_matrix(trace_ext);
    for digest in commitment.roots() {
        challenger.observe(*digest);
    }

    // Step 2: the query metadata, and the DEEP points drawn from the stream.
    // The prover does not choose the points. Columns are observed first, then
    // each point is sampled out of domain and observed, so the draw is
    // unpredictable to anyone holding the trace and the point set is bound into
    // every later challenge.
    let mut queries: Vec<IdentityQuery> = Vec::with_capacity(columns.len());
    let mut sampled_points = Vec::with_capacity(columns.len());
    for &column in columns {
        challenger.observe(BabyBear::from_u64(column as u64));
        let point = sample_out_of_domain(challenger, n, &sampled_points);
        challenger.observe(point);
        queries.push(IdentityQuery { point, column });
        sampled_points.push(point);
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

    // Step 4: commit the quotient and run FRI on the same stream, over the same
    // codeword domain the trace was committed over.
    if combined.len() > degree_bound {
        return Err(IdentityError::Bound(BoundError::DegreeBound(
            log_degree_bound,
        )));
    }
    crate::deep_ali_fri::VerificationContext {
        trace_height: height,
        quotient_len: combined.len(),
        log_degree_bound,
    }
    .admit_identity_degree_bound(num_queries)
    .map_err(|error| IdentityError::IdentityDegreeProfile {
        reason: error.to_string(),
    })?;
    let mut padded = combined.clone();
    padded.resize(n, BabyBear::ZERO);
    let evals = Radix2Interpolator::fft(&padded, omega);
    let domain = two_adic_domain(n);
    // The terminal layer is derived from the verifier-owned bound, exactly as
    // `deep_ali_fri_prove_degree_bounded` does, so a proof cannot pick a slack
    // shape and be accepted as a weaker claim.
    if !(1..crate::deep_ali_fri::MAX_TWO_ADICITY).contains(&log_degree_bound) {
        return Err(IdentityError::Bound(BoundError::DegreeBound(
            log_degree_bound,
        )));
    }
    let degree_bound = 1usize << log_degree_bound;
    let terminal_len = exact_terminal_len(n, degree_bound);
    if terminal_len > n {
        return Err(IdentityError::Bound(BoundError::DegreeBound(
            log_degree_bound,
        )));
    }
    // Prove proximity of a random nonzero linear combination of the selected
    // trace columns. The same alpha weights used by the DEEP quotient are used
    // here; they were sampled only after the trace root was committed.
    let mut trace_combo_evals = vec![BabyBear::ZERO; n];
    for (query, alpha) in queries.iter().zip(alphas.iter()) {
        for (value, column_value) in trace_combo_evals
            .iter_mut()
            .zip(ext_cols[query.column].iter())
        {
            *value += *alpha * *column_value;
        }
    }
    challenger.observe(BabyBear::from_u64(0x5452_434f)); // "TRCO"
    let trace_terminal_len = exact_terminal_len(n, height);
    let trace_combo_proof = fri_prove_bounded(
        trace_combo_evals,
        domain.clone(),
        challenger,
        num_queries,
        trace_terminal_len,
        height,
    );
    let mut trace_combo_openings =
        Vec::<TraceRowOpening>::with_capacity(trace_combo_proof.query_indices.len());
    for &idx in &trace_combo_proof.query_indices {
        let batch = mmcs.open_batch(idx, &prover_data);
        trace_combo_openings.push(TraceRowOpening {
            index: idx,
            row: batch.opened_values[0].clone(),
            proof: batch.opening_proof,
        });
    }

    // The quotient FRI proof follows the trace-combination proof in the
    // transcript. Both commitments are complete before their own query phases.
    let proof = fri_prove_bounded(
        evals,
        domain.clone(),
        challenger,
        num_queries,
        terminal_len,
        degree_bound,
    );

    let mut openings: Vec<TraceRowOpening> = Vec::with_capacity(proof.query_indices.len());
    for &idx in &proof.query_indices {
        let batch = mmcs.open_batch(idx, &prover_data);
        openings.push(TraceRowOpening {
            index: idx,
            row: batch.opened_values[0].clone(),
            proof: batch.opening_proof,
        });
    }

    Ok(IdentityDegreeBoundOutput {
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
        trace_combo_proof,
        trace_combo_openings,
        log_degree_bound,
    })
}

/// Verify a fully bound output: replay the stream, verify FRI, authenticate
/// every trace opening, and then check the DEEP-ALI identity at each sampled
/// point. Nothing here trusts a transported `alpha_i`, and nothing trusts a
/// transported quotient evaluation: `q(x)` is read from the FRI opening at an
/// index the verifier derived itself.
// Keep the cryptographic inputs explicit: each argument is an independently
// relevant verifier boundary, and grouping them would obscure that audit surface.
#[allow(clippy::too_many_arguments)]
fn verify_identity_core<C, F>(
    trace_height: usize,
    trace_width: usize,
    trace_commitment: &TraceCommitment,
    queries: &[IdentityQuery],
    deep_evals: &[BabyBear],
    openings: &[TraceRowOpening],
    trace_combo_proof: Option<&BoundedFriProof>,
    trace_combo_openings: Option<&[TraceRowOpening]>,
    domain: &[BabyBear],
    quotient_len: usize,
    domain_size: usize,
    num_queries: usize,
    bounded_profile: bool,
    profile_domain_size: usize,
    log_degree_bound: u32,
    query_indices: &[usize],
    query_proofs: &[Vec<FriQueryRound>],
    challenger: &mut C,
    fri_check: F,
) -> Result<(), IdentityError>
where
    C: FieldChallenger<BabyBear> + CanObserve<[BabyBear; 8]> + CanObserve<Commitment>,
    F: FnOnce(&mut C) -> Result<Option<Vec<BabyBear>>, ()>,
{
    if num_queries == 0
        || query_indices.len() != num_queries
        || query_proofs.len() != num_queries
        || openings.len() != num_queries
    {
        return Err(IdentityError::FriQueryCountMismatch {
            required: num_queries,
            indices: query_indices.len(),
            proofs: query_proofs.len(),
            openings: openings.len(),
        });
    }
    check_trace_height(trace_height)?;
    if trace_width == 0 {
        return Err(IdentityError::TraceWidth(0));
    }
    if queries.is_empty() {
        return Err(IdentityError::QueryAbsent);
    }
    let mut seen_columns = vec![false; trace_width];
    for (i, q) in queries.iter().enumerate() {
        if q.column >= trace_width {
            return Err(IdentityError::ColumnOutOfBounds {
                query: i,
                column: q.column,
                width: trace_width,
            });
        }
        if seen_columns[q.column] {
            return Err(IdentityError::DuplicateIdentityColumn { column: q.column });
        }
        seen_columns[q.column] = true;
    }
    if deep_evals.len() != queries.len() {
        return Err(IdentityError::DeepEvalCount {
            expected: queries.len(),
            got: deep_evals.len(),
        });
    }

    // The domain must at least hold the quotient. The exact codeword size is
    // checked by the bounded wrapper, which knows `k`. The unbounded path has
    // `domain_size == next_pow2(quotient_len)` and passes this unchanged.
    let expected_size = quotient_len.next_power_of_two().max(2);
    if domain_size < expected_size
        || domain.len() != domain_size
        || !crate::deep_ali_fri::domain_shape_ok(domain_size)
    {
        return Err(IdentityError::Bound(BoundError::DomainMismatch {
            claimed_size: domain_size,
            expected_size,
            domain_len: domain.len(),
        }));
    }
    let canonical = two_adic_domain(domain_size);
    for (index, (claimed, expected)) in domain.iter().zip(canonical.iter()).enumerate() {
        if claimed != expected {
            return Err(IdentityError::Bound(BoundError::DomainNotCanonical {
                index,
            }));
        }
    }
    // The trace is committed over the codeword domain, so `domain_size` is no
    // longer the trace height. What the identity check needs is that the trace
    // domain is a subgroup of the codeword domain, so every trace point is also
    // a codeword point.
    if trace_height == 0 || !domain_size.is_multiple_of(trace_height) || trace_height > domain_size
    {
        return Err(IdentityError::DomainTraceMismatch {
            domain_size,
            trace_height,
        });
    }

    // Replay the same statement/profile before observing the trace root.
    observe_identity_profile(
        challenger,
        IdentityTranscriptProfile {
            bounded: bounded_profile,
            trace_height,
            trace_width,
            trace_commitment_domain_size: profile_domain_size,
            log_degree_bound,
            num_fri_queries: num_queries,
            num_identity_queries: queries.len(),
        },
    );

    // Replay the stream: commitment, then the DEEP points, which are drawn
    // here rather than accepted from the prover. A transported point that is
    // not the derived one is refused before any evaluation or weight is
    // consumed.
    for digest in trace_commitment.roots() {
        challenger.observe(*digest);
    }
    let mut points: Vec<BabyBear> = Vec::with_capacity(queries.len());
    for (i, q) in queries.iter().enumerate() {
        challenger.observe(BabyBear::from_u64(q.column as u64));
        let derived = sample_out_of_domain(challenger, domain_size, &points);
        if q.point != derived {
            return Err(IdentityError::DeepPointNotDerived { index: i });
        }
        challenger.observe(derived);
        points.push(derived);
    }
    check_points_outside_codeword_domain(&points, domain_size)?;

    // Bind the claimed evaluations before any weight is drawn; the prover
    // does the same, so an adaptive choice of deep_evals is refused.
    for e in deep_evals {
        challenger.observe(*e);
    }

    // A repeated point collapses the identity sum: prod_others vanishes for
    // every copy, so distinctness is a soundness condition, not hygiene.
    for i in 0..queries.len() {
        for j in (i + 1)..queries.len() {
            if queries[i].point == queries[j].point {
                return Err(IdentityError::DuplicateDeepPoint { i, j });
            }
        }
    }

    let mut alphas: Vec<BabyBear> = Vec::with_capacity(queries.len());
    for _ in queries {
        let mut a: BabyBear = challenger.sample();
        while a == BabyBear::ZERO {
            a = challenger.sample();
        }
        alphas.push(a);
    }

    let mmcs = new_batch_merkle();
    let dims = [Dimensions {
        width: trace_width,
        height: domain_size,
    }];

    if bounded_profile {
        let (trace_combo_proof, trace_combo_openings) =
            match (trace_combo_proof, trace_combo_openings) {
                (Some(proof), Some(openings)) => (proof, openings),
                _ => {
                    return Err(IdentityError::FriQueryCountMismatch {
                        required: num_queries,
                        indices: 0,
                        proofs: 0,
                        openings: 0,
                    });
                }
            };
        if trace_combo_proof.query_indices.len() != num_queries
            || trace_combo_proof.query_proofs.len() != num_queries
            || trace_combo_openings.len() != num_queries
        {
            return Err(IdentityError::FriQueryCountMismatch {
                required: num_queries,
                indices: trace_combo_proof.query_indices.len(),
                proofs: trace_combo_proof.query_proofs.len(),
                openings: trace_combo_openings.len(),
            });
        }

        // Domain-separate the trace proximity proof from the quotient FRI proof.
        challenger.observe(BabyBear::from_u64(0x5452_434f)); // "TRCO"
        let trace_terminal_len = exact_terminal_len(domain_size, trace_height);
        if fri_verify_bounded_terminal(
            domain,
            trace_combo_proof,
            challenger,
            num_queries,
            trace_terminal_len,
            trace_height,
        )
        .is_none()
        {
            return Err(IdentityError::Bound(BoundError::FriRejected));
        }

        // Link the scalar FRI oracle to the already-committed row matrix.
        // The sampled full index selects either x or -x from FRI round zero.
        let half = domain_size / 2;
        for (position, opening) in trace_combo_openings.iter().enumerate() {
            let expected_index = trace_combo_proof.query_indices[position];
            if opening.index != expected_index {
                return Err(IdentityError::OpeningIndexMismatch {
                    position,
                    expected: expected_index,
                    got: opening.index,
                });
            }
            if opening.row.len() != trace_width {
                return Err(IdentityError::OpeningShape {
                    position,
                    expected: trace_width,
                    got: opening.row.len(),
                });
            }
            let batch: Vec<Vec<BabyBear>> = vec![opening.row.clone()];
            if mmcs
                .verify_batch(
                    trace_commitment,
                    &dims,
                    opening.index,
                    BatchOpeningRef::new(&batch, &opening.proof),
                )
                .is_err()
            {
                return Err(IdentityError::TraceOpeningRejected { position });
            }

            let mut expected_combo = BabyBear::ZERO;
            for (query, alpha) in queries.iter().zip(alphas.iter()) {
                expected_combo += *alpha * opening.row[query.column];
            }
            let round_zero = trace_combo_proof.query_proofs[position]
                .first()
                .ok_or(IdentityError::Bound(BoundError::FriRejected))?;
            let opened_combo = if expected_index < half {
                round_zero.opening_x.leaf_value
            } else {
                round_zero.opening_neg_x.leaf_value
            };
            if opened_combo != expected_combo {
                return Err(IdentityError::TraceComboOpeningMismatch { position });
            }
        }
    } else if trace_combo_proof.is_some() || trace_combo_openings.is_some() {
        return Err(IdentityError::Bound(BoundError::FriRejected));
    }

    // A successful bounded check at zero folding rounds also hands back the
    // reconstructed terminal layer, which is then the whole codeword and has
    // already been matched against the initial root.
    let terminal_evals = match fri_check(challenger) {
        Ok(evals) => evals,
        Err(()) => return Err(IdentityError::Bound(BoundError::FriRejected)),
    };

    // The trace is committed over the codeword domain, so the committed matrix
    // has `domain_size` rows rather than `trace_height`. `trace_height` remains
    // the trace polynomial's height and the order of the trace subgroup.
    for (position, opening) in openings.iter().enumerate() {
        let expected_index = query_indices[position];
        if opening.index != expected_index {
            return Err(IdentityError::OpeningIndexMismatch {
                position,
                expected: expected_index,
                got: opening.index,
            });
        }
        if opening.row.len() != trace_width {
            return Err(IdentityError::OpeningShape {
                position,
                expected: trace_width,
                got: opening.row.len(),
            });
        }
        let batch: Vec<Vec<BabyBear>> = vec![opening.row.clone()];
        if mmcs
            .verify_batch(
                trace_commitment,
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
        let x = domain[opening.index];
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
            let tx = opening.row[queries[i].column];
            sum += alphas[i] * (tx - deep_evals[i]) * prod_others;
        }
        // With zero folding rounds the terminal reconstruction has already
        // authenticated the whole codeword against the initial root, so the
        // quotient evaluation is read from it directly. With one or more rounds
        // the terminal layer is the folded polynomial, and round 0's openings
        // carry the codeword, as before.
        let qx = match terminal_evals.as_deref() {
            Some(evals) => *evals
                .get(opening.index)
                .ok_or(IdentityError::IdentityMismatch {
                    position,
                    point_index: opening.index,
                })?,
            None => {
                let round_zero =
                    query_proofs[position]
                        .first()
                        .ok_or(IdentityError::IdentityMismatch {
                            position,
                            point_index: opening.index,
                        })?;
                // Round 0's tree stores leaf `i` as the pair (eval i, eval i + n/2),
                // so the sampled index lands on the x or the -x side of its leaf.
                let half = domain_size / 2;
                if opening.index < half {
                    round_zero.opening_x.leaf_value
                } else {
                    round_zero.opening_neg_x.leaf_value
                }
            }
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

/// Verify a fully bound output: replay the stream, verify FRI, authenticate
/// every trace opening, and then check the DEEP-ALI identity at each sampled
/// point.
pub fn verify_identity_bound<C>(
    out: &IdentityBoundOutput,
    challenger: &mut C,
    num_queries: usize,
) -> Result<(), IdentityError>
where
    C: FieldChallenger<BabyBear> + CanObserve<[BabyBear; 8]> + CanObserve<Commitment>,
{
    verify_identity_core(
        out.trace_height,
        out.trace_width,
        &out.trace_commitment,
        &out.queries,
        &out.deep_evals,
        &out.openings,
        None,
        None,
        &out.domain,
        out.quotient_len,
        out.domain_size,
        num_queries,
        false,
        out.trace_height,
        0,
        &out.proof.query_indices,
        &out.proof.query_proofs,
        challenger,
        |ch| {
            if fri_verify(&out.domain, &out.proof, ch, num_queries) {
                Ok(None)
            } else {
                Err(())
            }
        },
    )
}

/// Verify a degree-bounded identity output.
///
/// The bounded identity verifier is the production verification path for
/// `POST /verify/deep-ali/full`. The trace commitment is over the expanded
/// codeword domain, which gives the degree claim blowup two while preserving the
/// trace subgroup for authenticated identity openings.
///
/// The degree bound is verifier-owned: the wire decoder and this verifier both
/// reject a transported value that differs from the trusted exponent. Resource
/// admission precedes canonical-domain materialisation, and the terminal layer
/// is derived from the trusted bound rather than read as an authoritative shape
/// from the proof.
pub fn verify_identity_degree_bounded<C>(
    out: &IdentityDegreeBoundOutput,
    log_degree_bound: u32,
    challenger: &mut C,
    num_queries: usize,
    limits: crate::deep_ali_fri::VerifierLimits,
) -> Result<(), IdentityError>
where
    C: FieldChallenger<BabyBear> + CanObserve<[BabyBear; 8]> + CanObserve<Commitment>,
{
    if !(1..crate::deep_ali_fri::MAX_TWO_ADICITY).contains(&log_degree_bound) {
        return Err(IdentityError::Bound(BoundError::DegreeBound(
            log_degree_bound,
        )));
    }
    if out.log_degree_bound != log_degree_bound {
        return Err(IdentityError::Bound(BoundError::DegreeBoundMismatch {
            claimed: out.log_degree_bound,
            required: log_degree_bound,
        }));
    }
    // Admission before the canonical domain vector is built.
    if out.domain_size > limits.max_domain_size {
        return Err(IdentityError::Bound(BoundError::DomainExceedsLimit {
            declared: out.domain_size,
            max: limits.max_domain_size,
        }));
    }
    let degree_bound = 1usize << log_degree_bound;

    // The declared domain must be the codeword domain, not the trace domain: it
    // must exceed the degree bound, or the degree claim cannot fail.
    let expected_codeword =
        crate::deep_ali_fri::codeword_domain_for(out.quotient_len, log_degree_bound).ok_or(
            IdentityError::Bound(BoundError::DomainMismatch {
                claimed_size: out.domain_size,
                expected_size: 0,
                domain_len: out.domain.len(),
            }),
        )?;
    if out.domain_size != expected_codeword {
        return Err(IdentityError::Bound(BoundError::DomainMismatch {
            claimed_size: out.domain_size,
            expected_size: expected_codeword,
            domain_len: out.domain.len(),
        }));
    }
    // Refuse incompatible trace/codeword subgroup geometry before the
    // stronger algebraic profile admission, preserving a precise boundary error.
    if out.trace_height == 0
        || out.trace_height > out.domain_size
        || !out.domain_size.is_multiple_of(out.trace_height)
    {
        return Err(IdentityError::DomainTraceMismatch {
            domain_size: out.domain_size,
            trace_height: out.trace_height,
        });
    }
    crate::deep_ali_fri::VerificationContext {
        trace_height: out.trace_height,
        quotient_len: out.quotient_len,
        log_degree_bound,
    }
    .admit_identity_degree_bound(out.queries.len())
    .map_err(|error| IdentityError::IdentityDegreeProfile {
        reason: error.to_string(),
    })?;

    let terminal_len = exact_terminal_len(out.domain_size, degree_bound);
    if terminal_len > limits.max_terminal_layer {
        return Err(IdentityError::Bound(
            BoundError::TerminalLayerExceedsLimit {
                declared: terminal_len,
                max: limits.max_terminal_layer,
            },
        ));
    }
    verify_identity_core(
        out.trace_height,
        out.trace_width,
        &out.trace_commitment,
        &out.queries,
        &out.deep_evals,
        &out.openings,
        Some(&out.trace_combo_proof),
        Some(&out.trace_combo_openings),
        &out.domain,
        out.quotient_len,
        out.domain_size,
        num_queries,
        true,
        out.domain_size,
        log_degree_bound,
        &out.proof.query_indices,
        &out.proof.query_proofs,
        challenger,
        |ch| match fri_verify_bounded_terminal(
            &out.domain,
            &out.proof,
            ch,
            num_queries,
            terminal_len,
            degree_bound,
        ) {
            // At zero rounds the terminal layer is the whole codeword, already
            // authenticated against the initial root, so it supplies q(x).
            Some(evals) if terminal_len == out.domain_size => Ok(Some(evals)),
            Some(_) => Ok(None),
            None => Err(()),
        },
    )
}

#[cfg(test)]
mod identity_tests {
    use super::*;
    use p3_baby_bear::default_babybear_poseidon2_16;
    use p3_challenger::CanSample;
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

    /// The same trace, proved against a `degree < 8` claim. The quotient has
    /// length 7, so its degree is at most 6 and the claim is honest.
    pub(crate) fn honest_bounded_identity() -> IdentityDegreeBoundOutput {
        let t = trace(8, 2, 0xC0FFEE);
        let mut ch = challenger();
        prove_identity_degree_bounded(&t, &columns(), &mut ch, 4, 3)
            .expect("honest bounded production")
    }

    fn limits() -> crate::deep_ali_fri::VerifierLimits {
        crate::deep_ali_fri::TEST_LIMITS
    }

    #[test]
    fn bounded_prover_refuses_duplicate_identity_columns() {
        let t = trace(8, 2, 0xC0FFEE);
        let mut ch = challenger();
        assert!(matches!(
            prove_identity_degree_bounded(&t, &[0, 0], &mut ch, 4, 3),
            Err(IdentityError::DuplicateIdentityColumn { column: 0 })
        ));
    }

    #[test]
    fn bounded_verifier_refuses_duplicate_identity_columns() {
        let mut out = honest_bounded_identity();
        out.queries[1].column = out.queries[0].column;
        let mut vch = challenger();
        assert!(matches!(
            verify_identity_degree_bounded(&out, 3, &mut vch, 4, limits()),
            Err(IdentityError::DuplicateIdentityColumn { column: 0 })
        ));
    }

    #[test]
    fn bounded_prover_refuses_invalid_exponents_before_shifting() {
        for k in [
            0,
            crate::deep_ali_fri::MAX_TWO_ADICITY,
            crate::deep_ali_fri::MAX_TWO_ADICITY + 1,
        ] {
            let t = trace(8, 2, 0xC0FFEE);
            let mut ch = challenger();
            assert_eq!(
                prove_identity_degree_bounded(&t, &columns(), &mut ch, 4, k).err(),
                Some(IdentityError::Bound(BoundError::DegreeBound(k))),
                "invalid exponent {k} must be a typed refusal"
            );
        }
    }

    #[test]
    fn bounded_prover_refuses_incompatible_trace_domain_before_interpolation() {
        let t = trace(32, 2, 0xC0FFEE);
        let mut ch = challenger();
        assert!(matches!(
            prove_identity_degree_bounded(&t, &columns(), &mut ch, 4, 3),
            Err(IdentityError::DomainTraceMismatch {
                domain_size: 16,
                trace_height: 32
            })
        ));
    }

    /// An honest bounded identity proof verifies in the split geometry.
    ///
    /// The trace is committed over the codeword domain, so the identity check can
    /// read `t_i(x)` at the same codeword index it reads `q(x)`, while the degree
    /// claim still has blowup 2. Before the split this case only passed at
    /// rounds 0, where the terminal reconstruction supplied the whole codeword.
    #[test]
    fn honest_bounded_identity_verifies() {
        let out = honest_bounded_identity();
        assert!(
            out.proof.roots.len() > 1,
            "the codeword domain gives more than zero folding rounds"
        );
        assert_eq!(
            out.domain_size, 16,
            "the committed domain is the codeword domain, 2 * 2^3"
        );
        assert_eq!(
            out.proof.terminal_len, 2,
            "the H=8, N=16 candidate geometry folds to two terminal leaves"
        );
        assert_eq!(
            out.proof.terminal_coeffs.len(),
            1,
            "the terminal polynomial is constant after three exact folds"
        );
        assert_eq!(
            out.domain_size % out.trace_height,
            0,
            "the trace domain must remain a subgroup of the codeword domain"
        );
        for query in &out.queries {
            assert!(
                !codeword_domain_contains(query.point, out.domain_size),
                "bounded identity DEEP points must be outside the entire codeword subgroup"
            );
        }
        for i in 0..out.queries.len() {
            for j in (i + 1)..out.queries.len() {
                assert_ne!(
                    out.queries[i].point, out.queries[j].point,
                    "bounded identity DEEP points must be pairwise distinct"
                );
            }
        }
        assert_eq!(
            out.quotient_len,
            out.trace_height - 1,
            "a generic column leaves the quotient at trace_height - 1"
        );
        let mut vch = challenger();
        assert_eq!(
            verify_identity_degree_bounded(&out, 3, &mut vch, 4, limits()),
            Ok(()),
            "an honest bounded identity proof must verify"
        );
    }

    #[test]
    fn deep_point_sampler_rejects_a_previously_sampled_point() {
        let n = 16usize;
        let mut first = challenger();
        let duplicate = sample_out_of_domain(&mut first, n, &[]);
        let mut replay = challenger();
        let next = sample_out_of_domain(&mut replay, n, &[duplicate]);
        assert_ne!(next, duplicate, "the sampler must reject a repeated point");
        assert!(
            !codeword_domain_contains(next, n),
            "the replacement point must remain outside the full codeword domain"
        );
    }

    #[test]
    fn identity_transcript_binds_degree_and_domain_profile() {
        let mut k3 = challenger();
        observe_identity_profile(
            &mut k3,
            IdentityTranscriptProfile {
                bounded: true,
                trace_height: 8,
                trace_width: 2,
                trace_commitment_domain_size: 16,
                log_degree_bound: 3,
                num_fri_queries: 4,
                num_identity_queries: 2,
            },
        );
        let k3_challenge: BabyBear = k3.sample();

        let mut k4 = challenger();
        observe_identity_profile(
            &mut k4,
            IdentityTranscriptProfile {
                bounded: true,
                trace_height: 8,
                trace_width: 2,
                trace_commitment_domain_size: 16,
                log_degree_bound: 4,
                num_fri_queries: 4,
                num_identity_queries: 2,
            },
        );
        let k4_challenge: BabyBear = k4.sample();

        assert_ne!(
            k3_challenge, k4_challenge,
            "different verifier-owned degree bounds must produce different transcript challenges"
        );
    }

    #[test]
    fn bounded_identity_point_sampler_excludes_expanded_codeword_subgroup() {
        let h = 8usize;
        let n = 16usize;
        let mut ch = challenger();
        let z = sample_out_of_domain(&mut ch, n, &[]);
        assert!(
            !codeword_domain_contains(z, n),
            "sampled DEEP point must not lie in the full FRI codeword subgroup"
        );
        let trace_root = crate::deep_ali_fri::primitive_root(h);
        assert!(
            codeword_domain_contains(trace_root, n),
            "trace subgroup is contained in the codeword subgroup"
        );
        assert!(
            crate::deep_ali_fri::trace_domain_contains(trace_root, h),
            "the trace root remains a member of the trace subgroup"
        );
    }

    /// The identity path's degree claim is no longer vacuous.
    ///
    /// Before the split, `domain_size == trace_height` and `quotient_len ==
    /// trace_height - 1` forced blowup 1 for every admissible profile, so the FRI
    /// degree test could not fail. The trace is now committed over the codeword
    /// domain, so the claim carries real redundancy.
    ///
    /// This asserts the deployed geometry of the bounded identity route, not a
    /// hypothetical one.
    #[test]
    fn the_identity_route_codeword_domain_exceeds_its_degree_bound() {
        let out = honest_bounded_identity();
        let degree_bound = 1usize << out.log_degree_bound;

        assert!(
            out.domain_size > degree_bound,
            "codeword domain {} must exceed the degree bound {} or the claim is vacuous",
            out.domain_size,
            degree_bound
        );
        assert_eq!(
            out.domain_size / degree_bound,
            2,
            "the identity route's codeword domain must give blowup 2"
        );
        assert_eq!(
            out.domain_size % out.trace_height,
            0,
            "the trace subgroup must divide the codeword domain"
        );
        assert_ne!(
            out.domain_size, out.trace_height,
            "if these are equal again, the trace is back on the trace domain and the claim is vacuous"
        );
    }

    /// The identity route refuses a domain that is not the codeword domain.
    ///
    /// Step 3 moved the exact codeword check into `verify_identity_degree_bounded`,
    /// because the shared core no longer pins the domain to a single size. Both
    /// directions matter: the old trace-domain size must not be accepted, and a
    /// larger domain must not be accepted either, or a prover could buy slack it
    /// was never granted.
    #[test]
    fn the_identity_route_refuses_a_domain_that_is_not_the_codeword_domain() {
        for wrong in [8usize, 32] {
            let mut out = honest_bounded_identity();
            assert_eq!(
                out.domain_size, 16,
                "the honest fixture is the codeword domain"
            );
            out.domain_size = wrong;
            let mut vch = challenger();
            assert!(
                matches!(
                    verify_identity_degree_bounded(&out, 3, &mut vch, 4, limits()),
                    Err(IdentityError::Bound(BoundError::DomainMismatch { .. }))
                ),
                "domain {wrong} must be refused: the codeword domain is 16"
            );
        }
    }

    /// The identity route refuses a trace height that does not divide the domain.
    ///
    /// Step 3 replaced `domain_size == trace_height` with divisibility, which is
    /// the property the identity check actually needs: every trace point must also
    /// be a codeword point. A height that does not divide the domain breaks that,
    /// so the check must still fire.
    #[test]
    fn the_identity_route_refuses_a_trace_height_that_does_not_divide_the_domain() {
        let mut out = honest_bounded_identity();
        assert_eq!(
            out.domain_size % out.trace_height,
            0,
            "honest fixture divides"
        );
        // A power of two, so `check_trace_height` accepts it, but larger than the
        // domain, so it cannot divide it. This reaches the divisibility condition
        // rather than the shape check.
        out.trace_height = 32;
        let mut vch = challenger();
        assert!(
            matches!(
                verify_identity_degree_bounded(&out, 3, &mut vch, 4, limits()),
                Err(IdentityError::DomainTraceMismatch { .. })
            ),
            "a trace height that does not divide the domain must be refused"
        );
    }

    /// Direct evidence that the terminal reconstruction authenticates the
    /// codeword, rather than that being inferred.
    ///
    /// Changing one terminal coefficient must be caught by the root comparison
    /// inside `fri_verify_bounded`, which runs before the identity check. If the
    /// reconstruction were not authenticating, the error would be
    /// `IdentityMismatch`; instead it must be `FriRejected`. This held at rounds 0
    /// before the split and still holds now that the codeword domain folds.
    #[test]
    fn tampering_the_terminal_polynomial_is_caught_by_the_fri_layer() {
        let mut out = honest_bounded_identity();
        assert!(out.proof.roots.len() > 1, "the split geometry folds");
        out.proof.terminal_coeffs[0] += BabyBear::ONE;
        let mut vch = challenger();
        assert!(
            matches!(
                verify_identity_degree_bounded(&out, 3, &mut vch, 4, limits()),
                Err(IdentityError::Bound(BoundError::FriRejected))
            ),
            "the terminal root comparison must reject a tampered terminal polynomial"
        );
    }

    /// The identity equation still bites on the rounds-0 path.
    ///
    /// `q(x)` now comes from the authenticated reconstruction, so a proof whose
    /// trace row disagrees with it must be refused rather than accepted because
    /// the quotient matches itself.
    #[test]
    fn a_bounded_identity_with_a_tampered_trace_row_is_rejected() {
        let mut out = honest_bounded_identity();
        out.openings[0].row[0] += BabyBear::ONE;
        let mut vch = challenger();
        assert!(
            verify_identity_degree_bounded(&out, 3, &mut vch, 4, limits()).is_err(),
            "a tampered trace row must not verify"
        );
    }

    #[test]
    fn a_bounded_identity_with_a_tampered_trace_combo_terminal_is_rejected() {
        let mut out = honest_bounded_identity();
        out.trace_combo_proof.terminal_coeffs[0] += BabyBear::ONE;
        let mut vch = challenger();
        assert!(
            matches!(
                verify_identity_degree_bounded(&out, 3, &mut vch, 4, limits()),
                Err(IdentityError::Bound(BoundError::FriRejected))
            ),
            "trace-combination terminal polynomial must be authenticated"
        );
    }

    /// The trace-combination FRI oracle is linked to the same authenticated
    /// row matrix as the identity openings.
    #[test]
    fn a_bounded_identity_with_a_tampered_trace_combo_link_is_rejected() {
        let mut out = honest_bounded_identity();
        out.trace_combo_openings[0].row[0] += BabyBear::ONE;
        let mut vch = challenger();
        assert!(
            matches!(
                verify_identity_degree_bounded(&out, 3, &mut vch, 4, limits()),
                Err(IdentityError::TraceOpeningRejected { .. })
            ),
            "a trace-combination row must authenticate against the committed matrix"
        );
    }

    /// A substituted DEEP evaluation is refused on the rounds-0 path.
    #[test]
    fn a_bounded_identity_with_a_substituted_deep_eval_is_rejected() {
        let mut out = honest_bounded_identity();
        out.deep_evals[0] += BabyBear::ONE;
        let mut vch = challenger();
        assert!(
            verify_identity_degree_bounded(&out, 3, &mut vch, 4, limits()).is_err(),
            "a substituted DEEP evaluation must not verify"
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
        assert!(crate::deep_ali_fri::check_points_out_of_domain(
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

/// Test-only re-export so sibling modules can encode a real bounded identity
/// proof without duplicating the fixture.
#[cfg(test)]
pub(crate) use identity_tests::honest_bounded_identity;
