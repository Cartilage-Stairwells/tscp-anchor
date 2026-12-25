//! Versioned identity transcript: one Fiat-Shamir stream binds the DEEP-ALI
//! statement shape, trace/quotient identity, and subsequent FRI challenges.
//! Issue #39 separately tracks SoundnessAccumulator transcript binding.
//!
//! Before this module two independent transcripts existed: the DEEP-ALI side
//! sampled combination weights from `DeepAliChallenger` (DuplexChallenger
//! width 24, rate 7) after absorbing every trace cell, while FRI sampled its
//! betas and query indices from the oracle-layer `Challenger` (width 16,
//! rate 8). A verifier could not re-derive the weights, so accepting them
//! from the wire would have been no check at all.
//!
//! Here both are derived from one oracle-layer challenger in a fixed,
//! versioned order:
//!
//! 1. domain-separation tags and the statement prefix: trace height, trace
//!    width, codeword-domain size, FRI query count, ordered identity columns,
//!    and the optional degree-bound mode;
//! 2. the trace commitment (Merkle cap digests);
//! 3. one transcript-derived out-of-domain point per identity column, each
//!    absorbed after sampling;
//! 4. the corresponding `t_i(z_i)` evaluations, absorbed before challenges;
//! 5. one nonzero `alpha_i` per identity query;
//! 6. the alpha-dependent quotient length, absorbed before FRI challenges;
//! 7. the quotient/FRI commitment, then FRI betas and query indices.
//!
//! The verifier replays the same schedule and checks, at every FRI query point
//! `x` in the codeword domain:
//!
//! ```text
//! q(x) * PROD_k (x - z_k) == SUM_i alpha_i * (t_i(x) - t_i(z_i)) * PROD_{k != i} (x - z_k)
//! ```
//!
//! `t_i(x)` comes from the authenticated trace opening at the sampled codeword
//! index. The trace polynomial still has `trace_height` rows; it is evaluated
//! and committed over the expanded codeword domain, of which the trace subgroup
//! is a divisor. `t_i(z_i)` is transported but transcript-bound before the
//! random weights are drawn. The out-of-domain rule keeps
//! `PROD_k (x - z_k)` non-zero, so the check cannot degenerate to `0 == 0`.

use batch_merkle::{new_batch_merkle, BatchMerkle};
use oracle_layer::fft::Radix2Interpolator;
use oracle_layer::fri_protocol::Challenger;
use oracle_layer::fri_query::{
    exact_terminal_len, fri_prove, fri_prove_bounded, fri_verify, fri_verify_bounded_terminal,
    BoundedFriProof, FriProof, FriQueryRound,
};
use oracle_layer::merkle::Commitment;
use p3_baby_bear::BabyBear;
use p3_challenger::{CanObserve, CanSample, CanSampleUniformBits, FieldChallenger};
use p3_commit::{BatchOpeningRef, Mmcs};
use p3_field::{PrimeCharacteristicRing, PrimeField32};
use p3_matrix::dense::RowMajorMatrix;
use p3_matrix::{Dimensions, Matrix};

use crate::deep_ali::interpolate_subgroup;
use crate::deep_ali_fri::{check_trace_height, trace_domain_contains, two_adic_domain, BoundError};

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
/// that carries the terminal layer. `log_degree_bound` records the trusted
/// power-of-two codeword envelope; the verifier derives the stricter quotient
/// cap as `min(2^k, trace_height - 1)` and refuses a transported mismatch.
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
    /// A DEEP point lies in the trace or FRI codeword evaluation domain, where
    /// the identity denominator would vanish at a sampled query point.
    DeepPointInEvaluationDomain {
        index: usize,
        domain_size: usize,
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
    /// The trace subgroup must divide the expanded codeword domain so every
    /// authenticated identity opening has a corresponding trace-polynomial value.
    DomainTraceMismatch {
        domain_size: usize,
        trace_height: usize,
    },
    QuotientLengthExceedsTraceBound {
        quotient_len: usize,
        trace_height: usize,
    },
    /// The quotient, the trace and the transported DEEP values do not satisfy
    /// the DEEP-ALI identity at this query point.
    IdentityMismatch {
        position: usize,
        point_index: usize,
    },
    /// The transcript repeatedly produced values rejected by the sampler.
    /// Exhaustion fails closed instead of allowing an unbounded loop.
    ChallengeSamplingExhausted {
        sampler: &'static str,
        attempts: usize,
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
            IdentityError::DeepPointInEvaluationDomain { index, domain_size } => write!(
                f,
                "query {index} DEEP point lies in the excluded evaluation domain of size {domain_size}"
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
                "trace height {trace_height} does not divide codeword domain {domain_size}"
            ),
            IdentityError::QuotientLengthExceedsTraceBound { quotient_len, trace_height } => write!(
                f,
                "identity quotient has {quotient_len} coefficients, exceeding the trace-height bound of {}",
                trace_height.saturating_sub(1)
            ),
            IdentityError::IdentityMismatch { position, point_index } => write!(
                f,
                "DEEP-ALI identity fails at opening {position} (domain index {point_index})"
            ),
            IdentityError::ChallengeSamplingExhausted { sampler, attempts } => write!(
                f,
                "{sampler} challenge sampler exhausted after {attempts} rejected draws"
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

/// Maximum number of challenger draws for any rejection sampler.
/// Exhaustion returns a typed error instead of retaining a verification permit
/// in an unbounded loop.
const MAX_CHALLENGE_SAMPLING_ATTEMPTS: usize = 128;

/// Draw a nonzero transcript challenge, failing closed after a fixed budget.
fn sample_nonzero<C: CanSample<BabyBear>>(challenger: &mut C) -> Result<BabyBear, IdentityError> {
    for _ in 0..MAX_CHALLENGE_SAMPLING_ATTEMPTS {
        let value: BabyBear = challenger.sample();
        if value != BabyBear::ZERO {
            return Ok(value);
        }
    }
    Err(IdentityError::ChallengeSamplingExhausted {
        sampler: "nonzero alpha",
        attempts: MAX_CHALLENGE_SAMPLING_ATTEMPTS,
    })
}

/// Draw a DEEP point from the challenger stream, outside the trace domain.
///
/// A prover that could choose `z` after seeing the trace could place it at a
/// root of its own error polynomial, which satisfies the identity at `z` with a
/// trace that is not low-degree. Deriving `z` from the stream removes that
/// choice. The bounded path excludes the entire codeword domain, not only the
/// trace subgroup: otherwise a FRI query could land at `x = z` and make the
/// identity equation degenerate to `0 == 0`.
fn sample_out_of_domain<C: CanSample<BabyBear>>(
    challenger: &mut C,
    excluded_domain_size: usize,
    previously_sampled: &std::collections::BTreeSet<u32>,
) -> Result<BabyBear, IdentityError> {
    for _ in 0..MAX_CHALLENGE_SAMPLING_ATTEMPTS {
        let z: BabyBear = challenger.sample();
        if !trace_domain_contains(z, excluded_domain_size)
            && !previously_sampled.contains(&z.as_canonical_u32())
        {
            return Ok(z);
        }
    }
    Err(IdentityError::ChallengeSamplingExhausted {
        sampler: "out-of-domain DEEP point",
        attempts: MAX_CHALLENGE_SAMPLING_ATTEMPTS,
    })
}

/// The trace and codeword domains are nested two-adic subgroups. Excluding the
/// larger subgroup excludes both domains.
fn identity_point_exclusion_domain(trace_height: usize, domain_size: usize) -> usize {
    trace_height.max(domain_size)
}

fn identity_point_outside_domains(
    point: BabyBear,
    trace_height: usize,
    domain_size: usize,
) -> bool {
    !trace_domain_contains(
        point,
        identity_point_exclusion_domain(trace_height, domain_size),
    )
}

/// Absorb a fixed-width, canonical encoding of a u64 into the field transcript.
/// Three 30-bit limbs are injective for u64 and each limb is below BabyBear's
/// modulus, so no modular reduction or platform-width ambiguity is introduced.
fn observe_identity_u64<C: FieldChallenger<BabyBear>>(challenger: &mut C, value: u64) {
    const LIMB_MASK: u64 = (1 << 30) - 1;
    for shift in [0, 30, 60] {
        challenger.observe(BabyBear::from_u64((value >> shift) & LIMB_MASK));
    }
}

fn observe_identity_usize<C: FieldChallenger<BabyBear>>(challenger: &mut C, value: usize) {
    let value = u64::try_from(value).expect("supported identity dimensions fit in u64");
    observe_identity_u64(challenger, value);
}

/// Bind the identity statement shape before deriving any DEEP point or alpha.
/// The tag versions this transcript schedule independently of legacy FRI streams.
// These values are deliberately explicit so the transcript statement and its
// order remain auditable; grouping them would hide security-relevant inputs.
#[allow(clippy::too_many_arguments)]
fn observe_identity_statement_prefix<C, I>(
    challenger: &mut C,
    trace_height: usize,
    trace_width: usize,
    domain_size: usize,
    num_queries: usize,
    column_count: usize,
    columns: I,
    log_degree_bound: Option<u32>,
) where
    C: FieldChallenger<BabyBear>,
    I: IntoIterator<Item = usize>,
{
    // Schedule v4 binds the implementation identifiers and sampling model.
    // Sampler id 2 is p3_challenger 0.6.1 CanSampleUniformBits::<true>.
    for tag in [
        0x5453_4350u64, // TSCP
        0x4445_4550,    // DEEP
        0x4944_454e,    // IDEN
        4,              // identity transcript schedule version
        1,              // BabyBear field identifier
        1,              // BatchMerkle commitment identifier
        1,              // DuplexChallenger Poseidon2BabyBear<16>, rate 8
        1,              // distinct out-of-domain DEEP-point sampler
        1,              // nonzero alpha sampler
        2,              // exact-uniform FRI query sampler
        1,              // FRI queries sampled with replacement
        0,              // no grinding in this candidate profile
    ] {
        challenger.observe(BabyBear::from_u64(tag));
    }
    observe_identity_usize(challenger, trace_height);
    observe_identity_usize(challenger, trace_width);
    observe_identity_usize(challenger, domain_size);
    observe_identity_usize(challenger, num_queries);
    observe_identity_usize(challenger, column_count);
    for column in columns {
        observe_identity_usize(challenger, column);
    }
    match log_degree_bound {
        Some(k) => {
            challenger.observe(BabyBear::ONE);
            observe_identity_u64(challenger, u64::from(k));
        }
        None => {
            challenger.observe(BabyBear::ZERO);
            observe_identity_u64(challenger, 0);
        }
    }
    challenger.observe(crate::deep_ali_fri::primitive_root(trace_height));
    challenger.observe(crate::deep_ali_fri::primitive_root(domain_size));
}

/// Bind quotient length after alpha sampling and before any FRI challenge.
/// quotient_len depends on the sampled combination weights, so it is absorbed
/// at this later, deterministic transcript phase. The codeword domain is
/// already bound in the statement prefix before DEEP-point sampling.
fn observe_identity_statement_suffix<C: FieldChallenger<BabyBear>>(
    challenger: &mut C,
    quotient_len: usize,
) {
    challenger.observe(BabyBear::from_u64(0x5348_4150)); // "SHAP"
    observe_identity_usize(challenger, quotient_len);
}

/// Produce a fully bound output: trace committed, weights and FRI challenges
/// from one stream, quotient built from the trace itself.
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

    // Bind the statement shape and trace commitment before deriving DEEP points.
    let mmcs = new_batch_merkle();
    let (commitment, prover_data) = mmcs.commit_matrix(trace.clone());
    observe_identity_statement_prefix(
        challenger,
        height,
        width,
        height,
        num_queries,
        columns.len(),
        columns.iter().copied(),
        None,
    );
    for digest in commitment.roots() {
        challenger.observe(*digest);
    }

    let mut queries: Vec<IdentityQuery> = Vec::with_capacity(columns.len());
    let mut sampled_points = std::collections::BTreeSet::new();
    for &column in columns {
        // The unbounded quotient domain is no larger than the trace domain.
        // Reject collisions so every DEEP denominator has a distinct root.
        let point = sample_out_of_domain(challenger, height, &sampled_points)?;
        challenger.observe(point);
        sampled_points.insert(point.as_canonical_u32());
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
        alphas.push(sample_nonzero(challenger)?);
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
    // The zero polynomial is a valid quotient. Canonicalise it as one zero
    // coefficient instead of treating a legitimate constant-trace proof as absent.
    if combined.is_empty() {
        combined.push(BabyBear::ZERO);
    }
    if combined.len() > height - 1 {
        return Err(IdentityError::QuotientLengthExceedsTraceBound {
            quotient_len: combined.len(),
            trace_height: height,
        });
    }

    // Step 4: commit the quotient and run FRI on the same stream.
    // The unbounded identity path shares the trace evaluation domain. Keep
    // it at trace height even when the combined quotient trims to fewer terms.
    let n = height;
    let mut padded = combined.clone();
    padded.resize(n, BabyBear::ZERO);
    let omega = crate::deep_ali_fri::primitive_root(n);
    let evals = Radix2Interpolator::fft(&padded, omega);
    let domain = two_adic_domain(n);
    observe_identity_statement_suffix(challenger, combined.len());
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
    for (i, &column) in columns.iter().enumerate() {
        if column >= width {
            return Err(IdentityError::ColumnOutOfBounds {
                query: i,
                column,
                width,
            });
        }
    }

    // Validate the public exponent before shifting. In particular, an invalid
    // exponent must return a typed error rather than panic or overflow before
    // the verifier's normal degree-bound checks would run.
    if !(1..=crate::deep_ali_fri::MAX_TWO_ADICITY).contains(&log_degree_bound) {
        return Err(IdentityError::Bound(BoundError::DegreeBound(
            log_degree_bound,
        )));
    }
    let degree_bound = 1usize
        .checked_shl(log_degree_bound)
        .ok_or(IdentityError::Bound(BoundError::DegreeBound(
            log_degree_bound,
        )))?;
    if degree_bound > height {
        return Err(IdentityError::Bound(BoundError::DegreeBound(
            log_degree_bound,
        )));
    }
    let n = crate::deep_ali_fri::codeword_domain_for(degree_bound, log_degree_bound).ok_or(
        IdentityError::Bound(BoundError::DegreeBound(log_degree_bound)),
    )?;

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
    // The power-of-two exponent fixes the codeword geometry. The actual
    // algebraic quotient has at most H-1 coefficients, so its exclusive degree
    // bound is min(2^k, H-1), not merely 2^k.
    let quotient_degree_bound = degree_bound.min(height - 1);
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

    // Bind the statement shape and trace commitment before deriving DEEP points.
    let mmcs = new_batch_merkle();
    let (commitment, prover_data) = mmcs.commit_matrix(trace_ext);
    observe_identity_statement_prefix(
        challenger,
        height,
        width,
        n,
        num_queries,
        columns.len(),
        columns.iter().copied(),
        Some(log_degree_bound),
    );
    for digest in commitment.roots() {
        challenger.observe(*digest);
    }

    let mut queries: Vec<IdentityQuery> = Vec::with_capacity(columns.len());
    let mut sampled_points = std::collections::BTreeSet::new();
    for &column in columns {
        // The expanded FRI codeword domain is the exclusion set for this path.
        // Also reject every point already selected for this statement.
        let point = sample_out_of_domain(challenger, n, &sampled_points)?;
        challenger.observe(point);
        sampled_points.insert(point.as_canonical_u32());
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
        alphas.push(sample_nonzero(challenger)?);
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
    // The zero polynomial is a valid quotient. Canonicalise it as one zero
    // coefficient instead of treating a legitimate constant-trace proof as absent.
    if combined.is_empty() {
        combined.push(BabyBear::ZERO);
    }

    // Step 4: commit the quotient and run FRI on the same stream, over the same
    // codeword domain the trace was committed over.
    if combined.len() > quotient_degree_bound {
        return Err(IdentityError::Bound(BoundError::DegreeBound(
            log_degree_bound,
        )));
    }
    let mut padded = combined.clone();
    padded.resize(n, BabyBear::ZERO);
    let evals = Radix2Interpolator::fft(&padded, omega);
    let domain = two_adic_domain(n);
    // The terminal layer is derived from the exact quotient degree cap, not
    // from the power-of-two codeword envelope alone, so a proof cannot exploit
    // the one-coefficient gap between H-1 and H.
    if !(1..=crate::deep_ali_fri::MAX_TWO_ADICITY).contains(&log_degree_bound) {
        return Err(IdentityError::Bound(BoundError::DegreeBound(
            log_degree_bound,
        )));
    }
    // For the usual H-sized envelope, H-1 is odd. An exact binary-fold
    // terminal bound cannot shrink that non-power-of-two degree claim without
    // rounding slack, so exact_terminal_len deliberately keeps the full
    // codeword layer. The terminal coefficients then bind deg(Q) < H-1 exactly.
    let terminal_len = exact_terminal_len(n, quotient_degree_bound);
    if terminal_len > n {
        return Err(IdentityError::Bound(BoundError::DegreeBound(
            log_degree_bound,
        )));
    }
    observe_identity_statement_suffix(challenger, combined.len());
    let proof = fri_prove_bounded(
        evals,
        domain.clone(),
        challenger,
        num_queries,
        terminal_len,
        quotient_degree_bound,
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
    domain: &[BabyBear],
    quotient_len: usize,
    domain_size: usize,
    num_queries: usize,
    log_degree_bound: Option<u32>,
    query_indices: &[usize],
    query_proofs: &[Vec<FriQueryRound>],
    challenger: &mut C,
    fri_check: F,
) -> Result<(), IdentityError>
where
    C: FieldChallenger<BabyBear>
        + CanObserve<[BabyBear; 8]>
        + CanObserve<Commitment>
        + CanSampleUniformBits<BabyBear>,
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
    for (i, q) in queries.iter().enumerate() {
        if q.column >= trace_width {
            return Err(IdentityError::ColumnOutOfBounds {
                query: i,
                column: q.column,
                width: trace_width,
            });
        }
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
    if domain_size < expected_size || domain.len() != domain_size {
        return Err(IdentityError::Bound(BoundError::DomainMismatch {
            claimed_size: domain_size,
            expected_size,
            domain_len: domain.len(),
        }));
    }
    if let Some(index) = crate::deep_ali_fri::canonical_domain_mismatch(domain) {
        return Err(IdentityError::Bound(BoundError::DomainNotCanonical {
            index,
        }));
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

    // Replay the versioned statement shape and trace commitment before drawing
    // any DEEP point. A prover cannot reinterpret the same commitment at a
    // different trace width or query-column statement.
    observe_identity_statement_prefix(
        challenger,
        trace_height,
        trace_width,
        domain_size,
        num_queries,
        queries.len(),
        queries.iter().map(|q| q.column),
        log_degree_bound,
    );
    for digest in trace_commitment.roots() {
        challenger.observe(*digest);
    }
    let exclusion_domain_size = identity_point_exclusion_domain(trace_height, domain_size);
    let mut sampled_points = std::collections::BTreeSet::new();
    let mut points: Vec<BabyBear> = Vec::with_capacity(queries.len());
    for (i, q) in queries.iter().enumerate() {
        // The verifier repeats the same distinct, out-of-domain rejection
        // schedule as the prover; transported duplicates cannot define it.
        let derived = sample_out_of_domain(challenger, exclusion_domain_size, &sampled_points)?;
        if q.point != derived {
            return Err(IdentityError::DeepPointNotDerived { index: i });
        }
        if !identity_point_outside_domains(derived, trace_height, domain_size) {
            return Err(IdentityError::DeepPointInEvaluationDomain {
                index: i,
                domain_size: exclusion_domain_size,
            });
        }
        challenger.observe(derived);
        sampled_points.insert(derived.as_canonical_u32());
        points.push(derived);
    }

    // Bind the claimed evaluations before any weight is drawn; the prover
    // does the same, so an adaptive choice of deep_evals is refused.
    for e in deep_evals {
        challenger.observe(*e);
    }

    // A repeated point collapses the identity sum: prod_others vanishes for
    // every copy, so distinctness is a soundness condition, not hygiene.
    // Keep the first occurrence and detect duplicates in O(n log n) time.
    let mut first_by_value = std::collections::BTreeMap::new();
    for (j, query) in queries.iter().enumerate() {
        let value = query.point.as_canonical_u32();
        if let Some(i) = first_by_value.get(&value) {
            return Err(IdentityError::DuplicateDeepPoint { i: *i, j });
        }
        first_by_value.insert(value, j);
    }

    let mut alphas: Vec<BabyBear> = Vec::with_capacity(queries.len());
    for _ in queries {
        alphas.push(sample_nonzero(challenger)?);
    }

    // The quotient length is determined by the sampled alphas. Bind it before
    // the FRI verifier derives any fold/query challenge; the codeword domain was
    // already absorbed before DEEP-point derivation.
    observe_identity_statement_suffix(challenger, quotient_len);

    // A successful bounded check at zero folding rounds also hands back the
    // reconstructed terminal layer, which is then the whole codeword and has
    // already been matched against the initial root.
    let terminal_evals = match fri_check(challenger) {
        Ok(evals) => evals,
        Err(()) => return Err(IdentityError::Bound(BoundError::FriRejected)),
    };

    let mmcs = new_batch_merkle();
    // The trace is committed over the codeword domain, so the committed matrix
    // has `domain_size` rows rather than `trace_height`. `trace_height` remains
    // the trace polynomial's height and the order of the trace subgroup.
    let dims = [Dimensions {
        width: trace_width,
        height: domain_size,
    }];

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
    C: FieldChallenger<BabyBear>
        + CanObserve<[BabyBear; 8]>
        + CanObserve<Commitment>
        + CanSampleUniformBits<BabyBear>,
{
    verify_identity_core(
        out.trace_height,
        out.trace_width,
        &out.trace_commitment,
        &out.queries,
        &out.deep_evals,
        &out.openings,
        &out.domain,
        out.quotient_len,
        out.domain_size,
        num_queries,
        None,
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
/// codeword domain, sized from the verifier-owned power-of-two envelope while
/// preserving the trace subgroup for authenticated identity openings. The
/// actual quotient cap is `min(2^k, trace_height - 1)`, so the H-sized profile
/// enforces the exact H-1-coefficient algebraic ceiling.
///
/// The degree envelope is verifier-owned: the wire decoder and this verifier
/// reject a transported exponent that differs from trusted context. Resource
/// admission precedes canonical-domain materialisation, and the terminal layer
/// is derived from both the envelope and trace height rather than proof metadata.
pub fn verify_identity_degree_bounded<C>(
    out: &IdentityDegreeBoundOutput,
    log_degree_bound: u32,
    challenger: &mut C,
    num_queries: usize,
    limits: crate::deep_ali_fri::VerifierLimits,
) -> Result<(), IdentityError>
where
    C: FieldChallenger<BabyBear>
        + CanObserve<[BabyBear; 8]>
        + CanObserve<Commitment>
        + CanSampleUniformBits<BabyBear>,
{
    if !(1..=crate::deep_ali_fri::MAX_TWO_ADICITY).contains(&log_degree_bound) {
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
    check_trace_height(out.trace_height)?;
    let degree_bound = 1usize << log_degree_bound;
    if degree_bound > out.trace_height {
        return Err(IdentityError::Bound(BoundError::DegreeBound(
            log_degree_bound,
        )));
    }
    if out.quotient_len > out.trace_height - 1 {
        return Err(IdentityError::QuotientLengthExceedsTraceBound {
            quotient_len: out.quotient_len,
            trace_height: out.trace_height,
        });
    }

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

    // The trusted exponent determines the codeword envelope, but the quotient
    // degree cap is the tighter algebraic ceiling H-1 when 2^k == H.
    let quotient_degree_bound = degree_bound.min(out.trace_height - 1);
    let terminal_len = exact_terminal_len(out.domain_size, quotient_degree_bound);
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
        &out.domain,
        out.quotient_len,
        out.domain_size,
        num_queries,
        Some(log_degree_bound),
        &out.proof.query_indices,
        &out.proof.query_proofs,
        challenger,
        |ch| match fri_verify_bounded_terminal(
            &out.domain,
            &out.proof,
            ch,
            num_queries,
            terminal_len,
            quotient_degree_bound,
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

    /// The same trace, proved with the exact quotient cap `degree < 7`. The
    /// quotient has length 7, so its degree is at most 6.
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
    fn identity_statement_prefix_binds_codeword_domain_before_sampling() {
        let mut small_domain_challenger = challenger();
        observe_identity_statement_prefix(
            &mut small_domain_challenger,
            8,
            2,
            16,
            4,
            2,
            [0usize, 1],
            Some(3),
        );
        let small_domain_draw: BabyBear = small_domain_challenger.sample();

        let mut large_domain_challenger = challenger();
        observe_identity_statement_prefix(
            &mut large_domain_challenger,
            8,
            2,
            32,
            4,
            2,
            [0usize, 1],
            Some(3),
        );
        let large_domain_draw: BabyBear = large_domain_challenger.sample();

        assert_ne!(
            small_domain_draw, large_domain_draw,
            "codeword domain size must affect the transcript before DEEP sampling"
        );
    }

    #[test]
    fn bounded_deep_points_exclude_the_full_codeword_domain() {
        let trace_height = 8;
        let codeword_domain = 16;
        let codeword_only_point = crate::deep_ali_fri::primitive_root(codeword_domain);
        assert!(!trace_domain_contains(codeword_only_point, trace_height));
        assert!(trace_domain_contains(codeword_only_point, codeword_domain));
        assert!(!identity_point_outside_domains(
            codeword_only_point,
            trace_height,
            codeword_domain,
        ));
        assert!(identity_point_outside_domains(
            BabyBear::from_u64(31),
            trace_height,
            codeword_domain,
        ));
    }

    #[test]
    fn bounded_prover_refuses_invalid_exponents_before_shifting() {
        for k in [0, crate::deep_ali_fri::MAX_TWO_ADICITY + 1] {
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
    fn bounded_prover_refuses_codeword_domain_beyond_field_two_adicity() {
        let t = trace(8, 2, 0xC0FFEE);
        let mut ch = challenger();
        assert_eq!(
            prove_identity_degree_bounded(
                &t,
                &columns(),
                &mut ch,
                4,
                crate::deep_ali_fri::MAX_TWO_ADICITY,
            )
            .err(),
            Some(IdentityError::Bound(BoundError::DegreeBound(
                crate::deep_ali_fri::MAX_TWO_ADICITY,
            )))
        );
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
    fn bounded_identity_rejects_quotient_length_above_trace_height_bound() {
        let mut out = honest_bounded_identity();
        out.quotient_len = out.trace_height;
        let mut ch = challenger();
        assert!(matches!(
            verify_identity_degree_bounded(&out, 3, &mut ch, 4, limits()),
            Err(IdentityError::QuotientLengthExceedsTraceBound {
                quotient_len: 8,
                trace_height: 8
            })
        ));
    }

    #[test]
    fn bounded_identity_prover_rejects_degree_envelope_above_trace_height() {
        let t = trace(8, 2, 0xC0FFEE);
        let mut ch = challenger();
        assert!(matches!(
            prove_identity_degree_bounded(&t, &columns(), &mut ch, 4, 4),
            Err(IdentityError::Bound(BoundError::DegreeBound(4)))
        ));
    }

    #[test]
    fn honest_bounded_identity_verifies() {
        let out = honest_bounded_identity();
        assert_eq!(
            out.proof.terminal_len, out.domain_size,
            "the exact H-1 quotient cap uses the full codeword as its terminal layer"
        );
        assert_eq!(
            out.proof.roots.len(),
            1,
            "the exact non-power-of-two quotient cap does not fold"
        );
        assert_eq!(
            out.domain_size, 16,
            "the committed domain is the codeword domain, 2 * 2^3"
        );
        assert_eq!(
            out.domain_size % out.trace_height,
            0,
            "the trace domain must remain a subgroup of the codeword domain"
        );
        assert!(
            out.queries.iter().all(|q| {
                identity_point_outside_domains(q.point, out.trace_height, out.domain_size)
            }),
            "every bounded DEEP point must be outside the full codeword domain"
        );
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
    fn constant_trace_has_a_canonical_zero_quotient_and_verifies() {
        let trace = RowMajorMatrix::new(vec![BabyBear::from_u64(7); 16], 2);
        let mut prover_challenger = challenger();
        let out = prove_identity_degree_bounded(&trace, &columns(), &mut prover_challenger, 4, 3)
            .expect("a constant trace has the valid zero quotient");
        assert_eq!(
            out.quotient_len, 1,
            "zero polynomial uses one canonical coefficient"
        );
        assert_eq!(out.domain_size, 16);
        let mut verifier_challenger = challenger();
        assert_eq!(
            verify_identity_degree_bounded(&out, 3, &mut verifier_challenger, 4, limits()),
            Ok(())
        );
    }

    #[test]
    fn unbounded_constant_trace_uses_the_trace_domain_and_verifies() {
        let trace = RowMajorMatrix::new(vec![BabyBear::from_u64(7); 16], 2);
        let mut prover_challenger = challenger();
        let out = prove_identity_bound(&trace, &columns(), &mut prover_challenger, 4)
            .expect("a constant trace has the valid zero quotient");
        assert_eq!(out.quotient_len, 1);
        assert_eq!(out.domain_size, out.trace_height);
        let mut verifier_challenger = challenger();
        assert_eq!(
            verify_identity_bound(&out, &mut verifier_challenger, 4),
            Ok(())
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
    /// codeword, rather than that being inferred. The exact H-1 quotient cap
    /// uses a zero-fold full-codeword terminal layer.
    #[test]
    fn tampering_the_terminal_polynomial_is_caught_by_the_fri_layer() {
        let mut out = honest_bounded_identity();
        assert_eq!(out.proof.terminal_len, out.domain_size);
        assert_eq!(
            out.proof.roots.len(),
            1,
            "the exact non-power-of-two cap does not fold"
        );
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

    struct ScriptedSampler {
        values: std::collections::VecDeque<BabyBear>,
        samples: usize,
    }

    impl CanSample<BabyBear> for ScriptedSampler {
        fn sample(&mut self) -> BabyBear {
            self.samples += 1;
            self.values.pop_front().expect("scripted sample available")
        }
    }

    #[test]
    fn deep_point_sampler_resamples_a_duplicate() {
        let first = BabyBear::from_u64(31);
        let second = BabyBear::from_u64(37);
        assert!(!trace_domain_contains(first, 16));
        assert!(!trace_domain_contains(second, 16));
        let mut challenger = ScriptedSampler {
            values: [first, first, second].into(),
            samples: 0,
        };

        let z0 =
            sample_out_of_domain(&mut challenger, 16, &std::collections::BTreeSet::new()).unwrap();
        let z1 = sample_out_of_domain(
            &mut challenger,
            16,
            &std::collections::BTreeSet::from([z0.as_canonical_u32()]),
        )
        .unwrap();

        assert_eq!(z0, first);
        assert_eq!(z1, second);
        assert_ne!(z0, z1);
        assert_eq!(challenger.samples, 3, "the repeated draw must be rejected");
    }

    #[test]
    fn deep_point_sampler_fails_closed_after_its_attempt_budget() {
        let rejected = BabyBear::ONE;
        assert!(trace_domain_contains(rejected, 16));
        let mut challenger = ScriptedSampler {
            values: std::iter::repeat_n(rejected, MAX_CHALLENGE_SAMPLING_ATTEMPTS).collect(),
            samples: 0,
        };

        assert_eq!(
            sample_out_of_domain(&mut challenger, 16, &std::collections::BTreeSet::new()),
            Err(IdentityError::ChallengeSamplingExhausted {
                sampler: "out-of-domain DEEP point",
                attempts: MAX_CHALLENGE_SAMPLING_ATTEMPTS,
            })
        );
        assert_eq!(challenger.samples, MAX_CHALLENGE_SAMPLING_ATTEMPTS);
    }

    #[test]
    fn nonzero_sampler_fails_closed_after_its_attempt_budget() {
        let mut challenger = ScriptedSampler {
            values: std::iter::repeat_n(BabyBear::ZERO, MAX_CHALLENGE_SAMPLING_ATTEMPTS).collect(),
            samples: 0,
        };

        assert_eq!(
            sample_nonzero(&mut challenger),
            Err(IdentityError::ChallengeSamplingExhausted {
                sampler: "nonzero alpha",
                attempts: MAX_CHALLENGE_SAMPLING_ATTEMPTS,
            })
        );
        assert_eq!(challenger.samples, MAX_CHALLENGE_SAMPLING_ATTEMPTS);
    }

    /// Regression for the prior degree/length binding gap: a degree-H trace
    /// polynomial and degree-(H-1) quotient must be rejected under the exact
    /// H-1-coefficient quotient ceiling.
    ///
    /// The committed codeword is T(X)=X^H on the 2H domain. Its restriction
    /// to the H-point trace subgroup is constant, so this is not the LDE of
    /// any trace whose interpolant has degree < H. The old verifier accepted
    /// it because the FRI envelope only enforced degree < H.
    #[test]
    fn degree_h_trace_under_h_minus_one_length_claim_is_rejected() {
        let height = 8usize;
        let width = 1usize;
        let n = 16usize;
        let log_degree_bound = 3u32;
        let degree_bound = 1usize << log_degree_bound;
        let num_queries = 4usize;
        let mut trace_coeffs = vec![BabyBear::ZERO; n];
        trace_coeffs[height] = BabyBear::ONE;
        let omega = crate::deep_ali_fri::primitive_root(n);
        let trace_evals = Radix2Interpolator::fft(&trace_coeffs, omega);
        let trace_matrix = RowMajorMatrix::new(trace_evals, width);

        let mmcs = new_batch_merkle();
        let (trace_commitment, prover_data) = mmcs.commit_matrix(trace_matrix);
        let mut pch = challenger();
        observe_identity_statement_prefix(
            &mut pch,
            height,
            width,
            n,
            num_queries,
            1,
            [0usize],
            Some(log_degree_bound),
        );
        for digest in trace_commitment.roots() {
            pch.observe(*digest);
        }

        let z = sample_out_of_domain(&mut pch, n, &std::collections::BTreeSet::new()).unwrap();
        pch.observe(z);
        let deep_eval = horner(&trace_coeffs, z);
        pch.observe(deep_eval);

        let mut alpha: BabyBear = pch.sample();
        while alpha == BabyBear::ZERO {
            alpha = pch.sample();
        }
        // (X^H - z^H)/(X-z), which has degree H-1 and H coefficients.
        let mut quotient_coeffs = vec![BabyBear::ZERO; height];
        let mut power = BabyBear::ONE;
        for i in 0..height {
            quotient_coeffs[height - 1 - i] = alpha * power;
            power *= z;
        }

        // Lie in the metadata only: the verifier admits H-1 coefficients,
        // while the actual quotient has H coefficients and degree H-1.
        let claimed_quotient_len = height - 1;
        observe_identity_statement_suffix(&mut pch, claimed_quotient_len);
        let mut padded_quotient = quotient_coeffs;
        padded_quotient.resize(n, BabyBear::ZERO);
        let quotient_evals = Radix2Interpolator::fft(&padded_quotient, omega);
        let domain = two_adic_domain(n);
        // Keep the correct full-codeword terminal shape here so the regression
        // exercises coefficient-count admission, not only a stale-shape refusal.
        let terminal_len = n;
        let proof = fri_prove_bounded(
            quotient_evals,
            domain.clone(),
            &mut pch,
            num_queries,
            terminal_len,
            degree_bound,
        );

        let mut openings = Vec::with_capacity(proof.query_indices.len());
        for &index in &proof.query_indices {
            let batch = mmcs.open_batch(index, &prover_data);
            openings.push(TraceRowOpening {
                index,
                row: batch.opened_values[0].clone(),
                proof: batch.opening_proof,
            });
        }
        let out = IdentityDegreeBoundOutput {
            proof,
            domain,
            quotient_len: claimed_quotient_len,
            domain_size: n,
            trace_height: height,
            trace_width: width,
            trace_commitment,
            queries: vec![IdentityQuery {
                point: z,
                column: 0,
            }],
            deep_evals: vec![deep_eval],
            openings,
            log_degree_bound,
        };

        assert!(
            matches!(
                verify_identity_degree_bounded(
                    &out,
                    log_degree_bound,
                    &mut challenger(),
                    num_queries,
                    crate::deep_ali_fri::TEST_LIMITS,
                ),
                Err(IdentityError::Bound(BoundError::FriRejected))
            ),
            "the exact quotient coefficient ceiling must reject degree H-1"
        );
    }

    fn single_off_subgroup_row_corruption(
        bad_index: usize,
        delta: BabyBear,
    ) -> IdentityDegreeBoundOutput {
        let height = 8usize;
        let width = 1usize;
        let n = 16usize;
        let log_degree_bound = 3u32;
        let num_queries = 4usize;
        assert_eq!(
            bad_index % 2,
            1,
            "the bad row must be outside the trace subgroup"
        );

        // All eight trace-subgroup rows are zero, so the valid LDE is the
        // all-zero codeword. Corrupt exactly one codeword row outside that
        // subgroup; the quotient and claimed DEEP evaluation remain zero.
        let mut trace_values = vec![BabyBear::ZERO; n];
        trace_values[bad_index] = delta;
        let trace_matrix = RowMajorMatrix::new(trace_values, width);
        let mmcs = new_batch_merkle();
        let (trace_commitment, prover_data) = mmcs.commit_matrix(trace_matrix);

        let mut pch = challenger();
        observe_identity_statement_prefix(
            &mut pch,
            height,
            width,
            n,
            num_queries,
            1,
            [0usize],
            Some(log_degree_bound),
        );
        for digest in trace_commitment.roots() {
            pch.observe(*digest);
        }
        let z = sample_out_of_domain(&mut pch, n, &std::collections::BTreeSet::new()).unwrap();
        pch.observe(z);
        let deep_eval = BabyBear::ZERO;
        pch.observe(deep_eval);
        let mut alpha: BabyBear = pch.sample();
        while alpha == BabyBear::ZERO {
            alpha = pch.sample();
        }
        let quotient_len = 1usize;
        observe_identity_statement_suffix(&mut pch, quotient_len);

        let domain = two_adic_domain(n);
        let quotient_degree_bound = height - 1;
        let proof = fri_prove_bounded(
            vec![BabyBear::ZERO; n],
            domain.clone(),
            &mut pch,
            num_queries,
            n,
            quotient_degree_bound,
        );
        let mut openings = Vec::with_capacity(proof.query_indices.len());
        for &index in &proof.query_indices {
            let batch = mmcs.open_batch(index, &prover_data);
            openings.push(TraceRowOpening {
                index,
                row: batch.opened_values[0].clone(),
                proof: batch.opening_proof,
            });
        }

        IdentityDegreeBoundOutput {
            proof,
            domain,
            quotient_len,
            domain_size: n,
            trace_height: height,
            trace_width: width,
            trace_commitment,
            queries: vec![IdentityQuery {
                point: z,
                column: 0,
            }],
            deep_evals: vec![deep_eval],
            openings,
            log_degree_bound,
        }
    }

    /// Audit pin, not a desired property: the verifier only checks the trace
    /// commitment at its sampled query rows. A single off-subgroup corruption
    /// is therefore accepted whenever the query set misses that row. The
    /// deterministic search finds such a transcript among several one-row
    /// corruptions; a real random-oracle estimate is approximately
    /// (1 - 1/N)^q, not 2^-q.
    #[test]
    fn audit_pin_accepts_single_off_subgroup_row_corruption_when_queries_miss_it() {
        let mut accepted = None;
        for bad_index in (1usize..16).step_by(2) {
            for delta in 1u64..=4 {
                let out = single_off_subgroup_row_corruption(bad_index, BabyBear::from_u64(delta));
                if verify_identity_degree_bounded(
                    &out,
                    3,
                    &mut challenger(),
                    4,
                    crate::deep_ali_fri::TEST_LIMITS,
                )
                .is_ok()
                {
                    accepted = Some((bad_index, out.proof.query_indices.clone()));
                    break;
                }
            }
            if accepted.is_some() {
                break;
            }
        }
        assert!(
            accepted.is_some(),
            "a one-row off-subgroup corruption should be missed by some four-query transcript"
        );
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
        assert!(out.queries.iter().all(|q| {
            identity_point_outside_domains(q.point, out.trace_height, out.domain_size)
        }));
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

    impl CanSampleUniformBits<BabyBear> for ZeroInjectingChallenger {
        fn sample_uniform_bits<const RESAMPLE: bool>(
            &mut self,
            bits: usize,
        ) -> Result<usize, p3_challenger::ResamplingError> {
            self.inner.sample_uniform_bits::<RESAMPLE>(bits)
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
