//! Issue #34 / ARCHER Finding F25: connect the DEEP-ALI quotient to the
//! oracle-layer FRI prover.
//!
//! Interface grounding, recorded before implementation:
//!
//! DEEP-ALI side (`crate::deep_ali`):
//! - Producer: `DeepAliVerifier::compute_deep_quotient` on
//!   `BabyBearDeepAli<MMCS, P>`, a public trait method.
//! - Output shape: `Vec<BabyBear>` in coefficient form (monomial basis),
//!   per-query quotients combined with challenger-sampled weights,
//!   trailing zeros trimmed; degree bound `< max_degree` enforced
//!   producer-side.
//! - Field: BabyBear.
//! - Commitment: NONE existed. The quotient left the producer
//!   uncommitted and nothing in the workspace consumed it — that
//!   absence is exactly the #34 gap.
//!
//! FRI side (`oracle_layer::fri_query` / `fri_protocol`):
//! - `fri_prove` input: evaluation form over a power-of-two domain in
//!   natural two-adic order (for a primitive n-th root omega, element
//!   i+n/2 = -element i — the pairing `fri_fold_step` requires), plus a
//!   Fiat-Shamir `Challenger` (Poseidon2 width 16, rate 8) that derives
//!   the per-round betas and query indices, plus `num_queries`.
//! - Output: `FriProof` — one Merkle root per round, the final folded
//!   value, and per-query openings across every round.
//! - Verifier: `fri_verify` re-derives betas and indices from a fresh,
//!   identically-seeded challenger and checks every opening and fold.
//!
//! Mismatch class: form + missing call path. NOT a field mismatch
//! (BabyBear on both sides) and NOT a commitment-format conflict
//! (oracle-layer Merkle is the only commitment format in play; the
//! DEEP-ALI side simply had none yet, which is the gap itself). Per the
//! #34 guardrails this is recorded as wiring, not as a finding.
//!
//! Scope boundary — this is the legacy quotient-only DEEP-ALI → FRI pipeline.
//! It commits the quotient and verifies its FRI proof, but it does not bind that
//! quotient to authenticated trace openings. Its producer-side combination
//! weights and FRI challenges remain separate transcript streams.
//!
//! The full identity route is implemented in `deep_ali_identity.rs`; that path
//! derives DEEP points, combination weights, FRI betas, and query indices from
//! one oracle-layer challenger and checks the quotient/trace identity at the
//! verifier-derived query points. Do not conflate the legacy quotient-only path
//! with that full identity path.
//!
//! Issue #39 tracks SoundnessAccumulator transcript binding, not challenger
//! unification. The historical two-stream design described above is therefore
//! not attributed to Issue #39.

use oracle_layer::fft::Radix2Interpolator;
use oracle_layer::fri_protocol::Challenger;
use oracle_layer::fri_query::{fri_prove, fri_verify, FriProof};
use p3_baby_bear::BabyBear;
use p3_challenger::CanObserve;
use p3_field::{PrimeCharacteristicRing, PrimeField32};

/// Errors of the DEEP-ALI → FRI pipeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeepAliFriError {
    /// The pipeline was handed no quotient: the DEEP-ALI side produced
    /// an empty polynomial. Explicit rejection, never a silent accept
    /// — the wiring must not invent a proof from nothing.
    QuotientAbsent,
    /// FRI rejected the proof: tampered or forged committed
    /// evaluations, openings that do not match the claimed roots, or a
    /// transcript that does not re-derive the prover's challenges.
    FriRejected,
}

impl core::fmt::Display for DeepAliFriError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            DeepAliFriError::QuotientAbsent => {
                write!(
                    f,
                    "quotient absent: DEEP-ALI produced no polynomial to wire into FRI"
                )
            }
            DeepAliFriError::FriRejected => {
                write!(f, "FRI rejected the DEEP-ALI quotient proof")
            }
        }
    }
}

impl core::error::Error for DeepAliFriError {}

/// FRI output plus the wiring metadata a verifier needs.
pub struct DeepAliFriOutput {
    /// The FRI proof: commitment chain (one Merkle root per round,
    /// then the final folded value) plus per-query openings.
    pub proof: FriProof,
    /// The evaluation domain the quotient was committed over, in the
    /// same natural two-adic order the evaluations were produced in:
    /// element i + n/2 is the negation of element i.
    pub domain: Vec<BabyBear>,
    /// Quotient length BEFORE zero-padding (trimmed coefficient
    /// count, i.e. degree + 1).
    pub quotient_len: usize,
    /// Domain size: next power of two >= quotient_len, minimum 2.
    pub domain_size: usize,
}

/// A primitive n-th root of unity in BabyBear (n a power of two,
/// n <= 2^27), derived from the standard generator 31 — the same
/// convention as the oracle-layer FRI test fixtures.
pub(crate) fn primitive_root(n: usize) -> BabyBear {
    debug_assert!(n.is_power_of_two() && n >= 2);
    let g = BabyBear::from_u64(31);
    let exp = (u64::from(BabyBear::ORDER_U32) - 1) / n as u64;
    g.exp_u64(exp)
}

/// The FRI evaluation domain: omega^0 .. omega^(n-1) in natural order.
/// For a primitive n-th root, omega^(n/2) = -1, so element i + n/2 is
/// the negation of element i — exactly the (x, -x) pairing that
/// `fri_fold_step` and `verify_fri_query_round` require, and exactly
/// the order `Radix2Interpolator::fft` produces evaluations in.
pub(crate) fn two_adic_domain(n: usize) -> Vec<BabyBear> {
    let omega = primitive_root(n);
    (0..n as u64).map(|i| omega.exp_u64(i)).collect()
}

/// Wire a DEEP-ALI combined quotient (coefficient form) into the FRI
/// prover.
///
/// The quotient is zero-padded to the FRI domain size n (the next
/// power of two above its trimmed length, minimum 2), evaluated over
/// the two-adic domain via FFT, and committed through the real FRI
/// commit + query phases. Because the FFT of the padded coefficient
/// vector yields exactly the evaluations at omega^0..omega^(n-1), the
/// evaluations and the domain line up element-by-element: `evals[i]`
/// is the quotient evaluated at `domain[i]`.
///
/// The challenger is the FRI transcript only. Per the scope boundary
/// above, the DEEP-ALI combination weights are sampled from the
/// DEEP-ALI challenger during quotient computation, before this
/// function is called.
pub fn deep_ali_fri_prove(
    quotient_coeffs: &[BabyBear],
    fri_challenger: &mut Challenger,
    num_queries: usize,
) -> Result<DeepAliFriOutput, DeepAliFriError> {
    if quotient_coeffs.is_empty() {
        return Err(DeepAliFriError::QuotientAbsent);
    }

    let n = quotient_coeffs.len().next_power_of_two().max(2);
    let mut padded = quotient_coeffs.to_vec();
    padded.resize(n, BabyBear::ZERO);

    let omega = primitive_root(n);
    let evals = Radix2Interpolator::fft(&padded, omega);
    let domain = two_adic_domain(n);

    let proof = fri_prove(evals, domain.clone(), fri_challenger, num_queries);

    Ok(DeepAliFriOutput {
        proof,
        domain,
        quotient_len: quotient_coeffs.len(),
        domain_size: n,
    })
}

/// Verify a DEEP-ALI → FRI output against a fresh, identically-seeded
/// FRI challenger: re-derives the betas and query indices from the
/// transcript and checks every round of every query against the
/// claimed roots.
pub fn deep_ali_fri_verify(
    out: &DeepAliFriOutput,
    fri_challenger: &mut Challenger,
    num_queries: usize,
) -> Result<(), DeepAliFriError> {
    if fri_verify(&out.domain, &out.proof, fri_challenger, num_queries) {
        Ok(())
    } else {
        Err(DeepAliFriError::FriRejected)
    }
}

// Re-exported for downstream pipeline code: the wiring consumes the
// DEEP-ALI producer's query type, and callers need both challenger
// types in scope to run the two-transcript flow this module documents.
pub use crate::deep_ali::BabyBearDeepAli;

/// A degree-bounded DEEP-ALI to FRI output: the quotient commitment chain with
/// the fold depth fixed by a claimed degree bound, plus the point set and trace
/// height the proof was produced against.
pub struct DeepAliFriDegreeBoundOutput {
    pub proof: oracle_layer::fri_query::BoundedFriProof,
    pub domain: Vec<BabyBear>,
    pub quotient_len: usize,
    pub domain_size: usize,
    pub trace_height: usize,
    pub deep_points: Vec<BabyBear>,
    /// `k` in the claim "the quotient is close to a polynomial of degree < 2^k".
    pub log_degree_bound: u32,
}

impl core::fmt::Debug for DeepAliFriDegreeBoundOutput {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("DeepAliFriDegreeBoundOutput")
            .field("quotient_len", &self.quotient_len)
            .field("domain_size", &self.domain_size)
            .field("trace_height", &self.trace_height)
            .field("log_degree_bound", &self.log_degree_bound)
            .field("deep_points", &self.deep_points)
            .finish_non_exhaustive()
    }
}

/// Prove with an explicit, caller-stated degree bound.
///
/// `log_degree_bound` is the `k` in "degree < 2^k". The codeword domain is the
/// maximum of the next power of two above the trimmed quotient length and twice
/// the claimed degree bound. The terminal layer uses the maximum
/// exact fold schedule: `min(k, log2(domain_size) - 1)` folds, leaving at least
/// two terminal evaluations. The terminal polynomial coefficient bound is
/// derived separately from the original degree bound and fold count.
///
/// The bound is a claim about the quotient, not a check: nothing in FRI rejects
/// a higher-degree polynomial at a fixed seed, because fold consistency holds
/// for every genuine polynomial. What the parameter buys is that the claim is
/// explicit, verifier-owned and structurally enforced (the prover cannot fold
/// past it), so a soundness target can be stated as a function of the blowup
/// factor and the query count instead of being left implicit.
pub fn deep_ali_fri_prove_degree_bounded(
    quotient_coeffs: &[BabyBear],
    deep_points: &[BabyBear],
    trace_height: usize,
    log_degree_bound: u32,
    fri_challenger: &mut Challenger,
    num_queries: usize,
) -> Result<DeepAliFriDegreeBoundOutput, BoundError> {
    check_trace_height(trace_height)?;
    if quotient_coeffs.is_empty() {
        return Err(BoundError::QuotientAbsent);
    }
    if num_queries == 0 {
        return Err(BoundError::ZeroQueries);
    }
    if !(1..MAX_TWO_ADICITY).contains(&log_degree_bound) {
        return Err(BoundError::DegreeBound(log_degree_bound));
    }

    let degree_bound = 1usize << log_degree_bound;
    // Codeword domain, not the trace domain: it must exceed the degree bound or
    // the claim being checked cannot be refuted.
    let n = codeword_domain_for(quotient_coeffs.len(), log_degree_bound)
        .ok_or(BoundError::DegreeBound(log_degree_bound))?;
    check_points_outside_codeword_domain(deep_points, n)?;
    check_points_distinct(deep_points)?;
    observe_deep_ali_fri_profile(
        fri_challenger,
        DeepAliFriTranscriptProfile {
            bounded: true,
            trace_height,
            quotient_len: quotient_coeffs.len(),
            domain_size: n,
            log_degree_bound,
            num_queries,
            deep_point_count: deep_points.len(),
        },
    );

    for &z in deep_points {
        fri_challenger.observe(z);
    }
    // Use the maximum fold count that keeps the terminal coefficient bound
    // exact. The terminal evaluation length need only cover the folded
    // polynomial; it does not need to be as large as the original degree bound.
    let terminal_len = oracle_layer::fri_query::exact_terminal_len(n, degree_bound);
    if terminal_len > n {
        return Err(BoundError::DegreeBound(log_degree_bound));
    }

    let mut padded = quotient_coeffs.to_vec();
    padded.resize(n, BabyBear::ZERO);
    let omega = primitive_root(n);
    let evals = Radix2Interpolator::fft(&padded, omega);
    let domain = two_adic_domain(n);

    let proof = oracle_layer::fri_query::fri_prove_bounded(
        evals,
        domain.clone(),
        fri_challenger,
        num_queries,
        terminal_len,
        degree_bound,
    );

    Ok(DeepAliFriDegreeBoundOutput {
        proof,
        domain,
        quotient_len: quotient_coeffs.len(),
        domain_size: n,
        trace_height,
        deep_points: deep_points.to_vec(),
        log_degree_bound,
    })
}

/// Verify a degree-bounded output. The degree bound is the verifier's, not the
/// proof's: a proof produced for a different `k` is refused on shape.
pub fn deep_ali_fri_verify_degree_bounded(
    out: &DeepAliFriDegreeBoundOutput,
    log_degree_bound: u32,
    fri_challenger: &mut Challenger,
    num_queries: usize,
    limits: VerifierLimits,
) -> Result<(), BoundError> {
    if num_queries == 0 {
        return Err(BoundError::ZeroQueries);
    }
    if out.proof.query_indices.len() != num_queries || out.proof.query_proofs.len() != num_queries {
        return Err(BoundError::QueryCountMismatch {
            required: num_queries,
            indices: out.proof.query_indices.len(),
            proofs: out.proof.query_proofs.len(),
        });
    }
    check_trace_height(out.trace_height)?;
    if !(1..MAX_TWO_ADICITY).contains(&log_degree_bound) {
        return Err(BoundError::DegreeBound(log_degree_bound));
    }
    if out.log_degree_bound != log_degree_bound {
        return Err(BoundError::DegreeBoundMismatch {
            claimed: out.log_degree_bound,
            required: log_degree_bound,
        });
    }

    // Field-shape admission before anything that allocates or depends on
    // `out.domain`. A degree bound at the field's maximum two-adicity needs a
    // codeword domain of 2^28, which this field cannot represent.
    if !domain_shape_ok(out.domain_size) {
        return Err(BoundError::DomainMismatch {
            claimed_size: out.domain_size,
            expected_size: 0,
            domain_len: out.domain.len(),
        });
    }
    // Resource admission before anything that allocates or depends on
    // `out.domain`. This runs before the quotient/domain consistency check so a
    // proof cannot make the verifier allocate a canonical domain vector (about
    // 512 MiB at 2^27) merely by declaring a large `domain_size`.
    if out.domain_size > limits.max_domain_size {
        return Err(BoundError::DomainExceedsLimit {
            declared: out.domain_size,
            max: limits.max_domain_size,
        });
    }

    // The declared domain is the codeword domain, not the trace domain. It must
    // exceed the degree bound, or the degree test cannot fail.
    let expected_size = codeword_domain_for(out.quotient_len, log_degree_bound).ok_or(
        BoundError::DomainMismatch {
            claimed_size: out.domain_size,
            expected_size: 0,
            domain_len: out.domain.len(),
        },
    )?;
    if out.domain_size != expected_size || out.domain.len() != out.domain_size {
        return Err(BoundError::DomainMismatch {
            claimed_size: out.domain_size,
            expected_size,
            domain_len: out.domain.len(),
        });
    }
    let canonical = two_adic_domain(out.domain_size);
    for (index, (claimed, expected)) in out.domain.iter().zip(canonical.iter()).enumerate() {
        if claimed != expected {
            return Err(BoundError::DomainNotCanonical { index });
        }
    }

    check_points_outside_codeword_domain(&out.deep_points, out.domain_size)?;
    check_points_distinct(&out.deep_points)?;
    observe_deep_ali_fri_profile(
        fri_challenger,
        DeepAliFriTranscriptProfile {
            bounded: true,
            trace_height: out.trace_height,
            quotient_len: out.quotient_len,
            domain_size: out.domain_size,
            log_degree_bound,
            num_queries,
            deep_point_count: out.deep_points.len(),
        },
    );
    for &z in &out.deep_points {
        fri_challenger.observe(z);
    }

    let degree_bound = 1usize << log_degree_bound;
    // Same derivation as the prover: a proof whose terminal layer was chosen for
    // a slack shape is refused on shape rather than accepted as a weaker claim.
    // The ceiling is applied to the derived layer before the terminal vector is
    // reconstructed or its Merkle tree is built.
    let terminal_len = oracle_layer::fri_query::exact_terminal_len(out.domain_size, degree_bound);
    if terminal_len > limits.max_terminal_layer {
        return Err(BoundError::TerminalLayerExceedsLimit {
            declared: terminal_len,
            max: limits.max_terminal_layer,
        });
    }
    if oracle_layer::fri_query::fri_verify_bounded(
        &out.domain,
        &out.proof,
        fri_challenger,
        num_queries,
        terminal_len,
        degree_bound,
    ) {
        Ok(())
    } else {
        Err(BoundError::FriRejected)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::deep_ali::{DeepAliChallenger, DeepAliVerifier, DeepQuery};
    use batch_merkle::BatchMerkle;
    use p3_baby_bear::{
        default_babybear_poseidon2_16, default_babybear_poseidon2_24, Poseidon2BabyBear,
    };
    use p3_challenger::DuplexChallenger;
    use p3_matrix::dense::RowMajorMatrix;
    use sha2::Digest;

    type DeepPermutation = Poseidon2BabyBear<24>;

    fn fresh_fri_challenger() -> Challenger {
        Challenger::new(default_babybear_poseidon2_16())
    }

    fn fresh_deep_challenger() -> DeepAliChallenger<DeepPermutation> {
        DuplexChallenger::new(default_babybear_poseidon2_24())
    }

    /// Deterministic pseudo-random trace (LCG fill), the same fill
    /// convention as the sumcheck verifier tests in this crate family.
    fn lcg_trace(rows: usize, cols: usize, seed: u32) -> RowMajorMatrix<BabyBear> {
        let mut x = seed;
        let values = (0..rows * cols)
            .map(|_| {
                x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                BabyBear::from_u32(x)
            })
            .collect();
        RowMajorMatrix::new(values, cols)
    }

    fn test_queries() -> Vec<DeepQuery<BabyBear>> {
        vec![
            DeepQuery {
                point: BabyBear::from_u32(101),
                trace_index: 0,
                column_index: 0,
            },
            DeepQuery {
                point: BabyBear::from_u32(202),
                trace_index: 1,
                column_index: 1,
            },
        ]
    }

    /// The OWSL bridge gates `compute_deep_quotient` behind a status
    /// file written by the Python OWSL daemon; a missing or stale file
    /// blocks verification by design. Tests therefore supply a
    /// genuine, fresh, correctly-hashed PROCEED status through the
    /// bridge's own reading path — the gate runs, it just reads a
    /// real status instead of an error.
    ///
    /// Issue #47 (resolved): the bridge now has an injection point —
    /// this suite passes its OWN status path (via
    /// BabyBearDeepAli::with_owsl_status_path), so no OWSL-dependent
    /// suite writes the process-global file and the shared-file race
    /// is structurally gone. Atomic publication lives in the bridge
    /// (publish_status_atomic), not re-derived here; the bounded
    /// retry loop the race forced is deleted — a gate block on an
    /// owned file is a genuine failure and fails the test loudly.
    fn write_owsl_proceed_status(path: &str) {
        // FINDING (recorded for the #34 PR body): serde_json's default
        // f64 parse is not correctly-rounded — the optional
        // `float_roundtrip` feature exists for exactly this — so a
        // fixture that embeds a fractional as_secs_f64() timestamp in
        // JSON and hashes over its Display digits breaks
        // value-dependently after the round-trip (measured: ~9% of a
        // dyadic-fraction sweep). The pre-existing OWSL fixtures in
        // owsl_bridge.rs and main.rs carry the same latent flake; the
        // workspace now enables float_roundtrip (separate commit). This
        // fixture additionally uses whole-second timestamps, which
        // parse exactly regardless: belt and suspenders.
        let timestamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock")
            .as_secs() as f64;
        // Hash input uses the same format!("{}", ..) strings the
        // reader recomputes after parsing. Round/bits/frame/window
        // values chosen so both sides agree exactly; anomalies empty.
        // NOTE: window values are hashed as Display renders the parsed
        // f64 ("0" and "1000"), not as source literals — the reader
        // recomputes format!("{}", 0.0) = "0", format!("{}", 1000.0) =
        // "100" + "0". The JSON below carries 0.0/1000.0 which parse
        // back to exactly those displays.
        let hash_input = format!("{}|PROCEED|CONTINUE|1|0|4096||1|0|1000", timestamp);
        let content_hash = format!("{:x}", sha2::Sha256::digest(hash_input.as_bytes()));
        let json = format!(
            r#"{{"timestamp": {},"status": "PROCEED","action": "CONTINUE","round": 1,"bits_consumed": 0,"bits_remaining": 4096,"anomalies": [],"frame_count": 1,"window_start": 0.0,"window_end": 1000.0,"checksum_valid": true,"content_hash": "{}"}}"#,
            timestamp, content_hash
        );
        crate::owsl_bridge::publish_status_atomic(path, &json)
            .expect("atomically publish OWSL status");
    }

    /// Issue #47: each honest_pipeline run owns its OWSL status file —
    /// a fresh unique path per call, published through the bridge's
    /// own atomic publication helper. No suite shares mutable state
    /// with any other; the shared-file race (and the retry loop it
    /// forced) is structurally gone.
    fn owned_owsl_status_path(tag: &str) -> String {
        static PATH_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = PATH_COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        format!(
            "{}/tscp_owsl_test_{}_{}_{}.json",
            std::env::temp_dir().display(),
            tag,
            std::process::id(),
            n
        )
    }

    /// Run the REAL DEEP-ALI producer over the trace (through the OWSL
    /// gate, through the combination-weight sampling), then wire its
    /// combined quotient into FRI. Returns the output.
    fn honest_pipeline(
        trace: &RowMajorMatrix<BabyBear>,
        queries: &[DeepQuery<BabyBear>],
        num_queries: usize,
        status_path: &str,
    ) -> DeepAliFriOutput {
        // Issue #47: this suite owns its status file (status_path is
        // unique per call), so there is no rival writer and no retry
        // policy — a gate block here is a genuine failure and fails
        // the test loudly on the first attempt.
        write_owsl_proceed_status(status_path);
        let prover: BabyBearDeepAli<BatchMerkle, DeepPermutation> =
            BabyBearDeepAli::new(64, 2).with_owsl_status_path(status_path);

        let mut deep_challenger = fresh_deep_challenger();
        let quotient = prover
            .compute_deep_quotient(trace, queries, &mut deep_challenger)
            .expect("honest DEEP-ALI quotient computation (OWSL gate passes on an owned file)");
        assert!(
            !quotient.is_empty(),
            "quotient from a real trace must have degree >= 0"
        );
        let mut prove_challenger = fresh_fri_challenger();
        deep_ali_fri_prove(&quotient, &mut prove_challenger, num_queries)
            .expect("wiring an honest quotient into FRI must succeed")
    }

    // ── Named test path 1: honest quotient → FRI accept ─────────────

    #[test]
    fn honest_quotient_fri_accept() {
        let trace = lcg_trace(8, 2, 0xBEEF);
        let out = honest_pipeline(
            &trace,
            &test_queries(),
            4,
            &owned_owsl_status_path("accept"),
        );
        let mut verify_challenger = fresh_fri_challenger();
        assert_eq!(
            deep_ali_fri_verify(&out, &mut verify_challenger, 4),
            Ok(()),
            "a DEEP-ALI quotient honestly wired into FRI must verify"
        );
    }

    // ── Named test path 2: tampered quotient → FRI reject ───────────

    #[test]
    fn tampered_quotient_fri_reject() {
        let trace = lcg_trace(8, 2, 0xBEEF);
        let mut out = honest_pipeline(
            &trace,
            &test_queries(),
            4,
            &owned_owsl_status_path("tamper"),
        );
        // Tamper a committed quotient evaluation: the initial round's
        // first opening at x. The opening no longer matches its Merkle
        // root and the fold arithmetic breaks with it. This is the
        // tamper FRI can and must catch — a lie in the committed
        // evaluations of the quotient.
        out.proof.query_proofs[0][0].opening_x.leaf_value += BabyBear::ONE;
        let mut verify_challenger = fresh_fri_challenger();
        assert_eq!(
            deep_ali_fri_verify(&out, &mut verify_challenger, 4),
            Err(DeepAliFriError::FriRejected),
            "a tampered committed quotient evaluation must be rejected"
        );
    }

    // ── Named test path 3: quotient absent → explicit error ────────

    #[test]
    fn missing_quotient_is_explicit_error() {
        let mut challenger = fresh_fri_challenger();
        let result = deep_ali_fri_prove(&[], &mut challenger, 4);
        assert!(
            matches!(result, Err(DeepAliFriError::QuotientAbsent)),
            "an absent quotient must produce the explicit QuotientAbsent error, \
             not a silent accept and not a panic"
        );
    }

    // ── Supplemental: transcript seed mismatch → reject ────────────

    #[test]
    fn transcript_seed_mismatch_rejects() {
        let trace = lcg_trace(8, 2, 0xBEEF);
        let out = honest_pipeline(&trace, &test_queries(), 4, &owned_owsl_status_path("seed"));
        // A verifier whose transcript diverges before the commit phase
        // re-derives different query indices than the prover's — the
        // proof cannot verify against it.
        let mut wrong_challenger = fresh_fri_challenger();
        use p3_challenger::CanObserve;
        wrong_challenger.observe(BabyBear::ONE);
        assert_eq!(
            deep_ali_fri_verify(&out, &mut wrong_challenger, 4),
            Err(DeepAliFriError::FriRejected),
            "a differently-seeded transcript must reject the proof"
        );
    }

    // ── Supplemental: wiring shape is honest ───────────────────────

    #[test]
    fn domain_shape_matches_padded_quotient() {
        let trace = lcg_trace(8, 2, 0xBEEF);
        let out = honest_pipeline(
            &trace,
            &test_queries(),
            4,
            &owned_owsl_status_path("domain"),
        );

        // Quotient of trimmed length 7 (8-row trace, degree 6) lands
        // on the next power-of-two domain, strictly larger than the
        // quotient.
        assert_eq!(out.quotient_len, 7);
        assert_eq!(out.domain_size, 8);
        assert_eq!(out.domain.len(), out.domain_size);
        assert!(out.quotient_len <= out.domain_size);

        // Negation-closed domain: element i + n/2 = -element i, the
        // pairing the FRI fold checks rely on.
        let half = out.domain_size / 2;
        let negation_closed =
            (0..half).all(|i| out.domain[i] + out.domain[i + half] == BabyBear::ZERO);
        assert!(
            negation_closed,
            "the FRI domain must be negation-closed (element i+n/2 = -element i)"
        );

        // One Merkle root per fold round plus the initial commitment.
        assert_eq!(
            out.proof.commitment.roots.len(),
            out.domain_size.trailing_zeros() as usize + 1
        );

        // And the shape checks are not vacuous: this output verifies.
        let mut verify_challenger = fresh_fri_challenger();
        assert_eq!(deep_ali_fri_verify(&out, &mut verify_challenger, 4), Ok(()));
    }

    // ── Supplemental: a second trace size exercises the padding ────

    #[test]
    fn honest_quotient_fri_accept_16_row_trace() {
        // A 16-row trace yields quotient length 15 → domain 16, one
        // more fold round than the 8-row case.
        let trace = lcg_trace(16, 2, 0x5EED);
        let queries = vec![
            DeepQuery {
                point: BabyBear::from_u32(77),
                trace_index: 2,
                column_index: 0,
            },
            DeepQuery {
                point: BabyBear::from_u32(154),
                trace_index: 5,
                column_index: 1,
            },
        ];
        let out = honest_pipeline(&trace, &queries, 6, &owned_owsl_status_path("padded"));
        assert_eq!(out.quotient_len, 15);
        assert_eq!(out.domain_size, 16);
        let mut verify_challenger = fresh_fri_challenger();
        assert_eq!(
            deep_ali_fri_verify(&out, &mut verify_challenger, 6),
            Ok(()),
            "a second trace size must also wire and verify"
        );
    }
}

// ---------------------------------------------------------------------------
// The bound entry (2026-12-17): the DEEP sampling obligation, enforced
//
// The unbound entry above commits the quotient and leaves the DEEP point
// entirely outside the transcript: `deep_ali_fri_prove` is handed a
// polynomial and never sees the point it was divided by. Two things follow,
// and both are defects of *absence* rather than of arithmetic:
//
//   1. Nothing checks that the DEEP point is outside the trace evaluation
//      domain. The only in-domain rejection in this crate lives in
//      `evaluate_air_constraint` -> `verify_deep_batch`, i.e. on the path
//      with no callers. On the live path `z` is caller-supplied
//      (`DeepQuery.point`) and unconstrained.
//   2. Nothing binds the point to the proof. A prover can quotient at one
//      point and present the result as a proof about another, because the
//      point never enters the Fiat-Shamir transcript.
//
// The bound entry closes both: the points are observed into the FRI
// transcript *before* the commitment is produced, and both the prover and
// the verifier independently enforce `z not in D_trace`. The verifier does
// not trust the prover's claim that the points were admissible; it rechecks.
//
// What this does NOT do: it does not bind the quotient to the *trace
// commitment* (the trace is not a commitment on this path at all), and it
// does not unify the DEEP-ALI and FRI transcripts (Issue #39). It is the
// membership-and-binding increment, not the end-to-end soundness claim.
// ---------------------------------------------------------------------------

/// Why the bound entry refused a call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoundError {
    /// The trace height was not a power of two in `2 ..= 2^27`, so the trace
    /// evaluation domain is not a two-adic subgroup this field contains.
    TraceHeight(usize),
    /// A DEEP point lies in the trace evaluation domain. The quotient at such
    /// a point divides by a vanishing difference and proves nothing.
    PointInTraceDomain { index: usize },
    /// A DEEP point lies inside the full FRI codeword subgroup.
    PointInCodewordDomain { index: usize },
    /// Two DEEP queries use the same point, collapsing the product denominator.
    DuplicateDeepPoint { first: usize, second: usize },
    /// The claimed domain size is not the next power of two above the claimed
    /// quotient length (minimum 2), or the domain vector length disagrees.
    DomainMismatch {
        claimed_size: usize,
        expected_size: usize,
        domain_len: usize,
    },
    /// The claimed domain is not the canonical two-adic domain of its own
    /// length, element by element.
    DomainNotCanonical { index: usize },
    /// The quotient was empty: nothing to commit.
    QuotientAbsent,
    /// The verifier-owned FRI query count is zero.
    ZeroQueries,
    /// The FRI query arrays do not both have the verifier-owned count.
    QueryCountMismatch {
        required: usize,
        indices: usize,
        proofs: usize,
    },
    /// FRI rejected the proof.
    FriRejected,
    /// The degree-bound exponent is outside the supported blowup-2 profile, or
    /// the implied terminal layer is larger than the domain.
    DegreeBound(u32),
    /// The proof was produced for a different degree bound than the verifier
    /// requires. The bound belongs to the verifier; a proof cannot raise it.
    DegreeBoundMismatch { claimed: u32, required: u32 },
    /// The proof's domain exceeds the verifier's configured ceiling.
    DomainExceedsLimit { declared: usize, max: usize },
    /// The derived terminal layer exceeds the verifier's configured ceiling.
    /// Checked before the terminal vector is reconstructed or any Merkle tree
    /// is built over it.
    TerminalLayerExceedsLimit { declared: usize, max: usize },
}

impl core::fmt::Display for BoundError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            BoundError::TraceHeight(h) => {
                write!(f, "trace height {h} is not a power of two in 2..=2^27")
            }
            BoundError::PointInTraceDomain { index } => {
                write!(f, "DEEP point {index} lies in the trace evaluation domain")
            }
            BoundError::PointInCodewordDomain { index } => {
                write!(f, "DEEP point {index} lies in the FRI codeword domain")
            }
            BoundError::DuplicateDeepPoint { first, second } => {
                write!(f, "DEEP points {first} and {second} are duplicates")
            }
            BoundError::DomainMismatch { claimed_size, expected_size, domain_len } => write!(
                f,
                "domain size {claimed_size} (vector length {domain_len}) is not the next power of two above the quotient length ({expected_size})"
            ),
            BoundError::DomainNotCanonical { index } => {
                write!(f, "domain element {index} is not the canonical two-adic value")
            }
            BoundError::QuotientAbsent => write!(f, "quotient absent: nothing to commit"),
            BoundError::ZeroQueries => write!(f, "verifier FRI query count must be positive"),
            BoundError::QueryCountMismatch { required, indices, proofs } => write!(
                f,
                "verifier requires {required} FRI queries, proof carries {indices} indices and {proofs} query proofs"
            ),
            BoundError::FriRejected => write!(f, "FRI rejected the bound DEEP-ALI quotient proof"),
            BoundError::DegreeBound(k) => write!(
                f,
                "degree bound 2^{k} is outside the supported blowup-2 range 1..=2^26 or exceeds the evaluation domain"
            ),
            BoundError::DegreeBoundMismatch { claimed, required } => write!(
                f,
                "proof claims degree bound 2^{claimed}, verifier requires 2^{required}"
            ),
            BoundError::DomainExceedsLimit { declared, max } => write!(
                f,
                "proof domain size {declared} exceeds the verifier ceiling of {max}"
            ),
            BoundError::TerminalLayerExceedsLimit { declared, max } => write!(
                f,
                "derived terminal layer {declared} exceeds the verifier ceiling of {max}"
            ),
        }
    }
}

impl core::error::Error for BoundError {}

/// The canonical two-adic domain of size `n`, or `None` if `n` is not a
/// power of two in `2 ..= 2^27`.
///
/// Exposed so a wire decoder can *derive* the domain rather than accept a
/// claimed one: a proof arriving over the network carries its domain size,
/// not its domain.
/// A verifier-owned resource admission policy.
///
/// The **mechanism** is implemented here; the **values** are deployment
/// decisions and are deliberately not frozen in source. This follows the
/// `TSCP_DEEP_ALI_FRI_QUERIES` precedent: there is no implicit default, the
/// operator supplies both limits, and startup fails closed if either is absent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VerifierLimits {
    /// Largest accepted domain size, in field elements.
    pub max_domain_size: usize,
    /// Largest accepted terminal layer, in field elements.
    pub max_terminal_layer: usize,
}

impl VerifierLimits {
    /// Admit the policy itself.
    ///
    /// Both ceilings must be positive, and the terminal ceiling may not exceed
    /// the domain ceiling: the terminal layer is a subdomain of the evaluation
    /// domain, so a larger ceiling is unreachable and means the policy is
    /// misconfigured rather than merely generous.
    pub fn admit(&self) -> Result<(), &'static str> {
        if self.max_domain_size == 0 {
            return Err("max_domain_size must be greater than zero");
        }
        if self.max_terminal_layer == 0 {
            return Err("max_terminal_layer must be greater than zero");
        }
        if self.max_terminal_layer > self.max_domain_size {
            return Err("max_terminal_layer may not exceed max_domain_size");
        }
        let max_field_domain = 1usize << MAX_TWO_ADICITY;
        if self.max_domain_size > max_field_domain {
            return Err("max_domain_size exceeds the field's largest two-adic subgroup");
        }
        Ok(())
    }
}

/// Cheap, allocation-free shape predicate for a proof-declared domain size.
///
/// This is the arithmetic limit only. It says nothing about whether the size is
/// affordable, which is [`VerifierLimits`]'s job.
pub fn domain_shape_ok(n: usize) -> bool {
    n >= 2 && n.is_power_of_two() && n.trailing_zeros() <= MAX_TWO_ADICITY
}

/// Admit a proof-declared domain size against the verifier's resource policy
/// **without allocating**.
///
/// This gate must run before [`two_adic_domain`], which materialises the whole
/// evaluation vector. At `MAX_TWO_ADICITY` a single integer in a payload can ask
/// for `2^27` elements, roughly 512 MiB of `BabyBear`, so the size is admitted
/// here and the vector is built only after every cheap check has passed.
pub fn admit_domain_size(n: usize, limits: VerifierLimits) -> Option<usize> {
    if !domain_shape_ok(n) {
        return None;
    }
    if n > limits.max_domain_size {
        return None;
    }
    Some(n)
}

pub fn canonical_two_adic_domain(n: usize) -> Option<Vec<BabyBear>> {
    if !domain_shape_ok(n) {
        return None;
    }
    Some(two_adic_domain(n))
}

/// Explicit limits for unit tests. Never used by the server: `main` requires
/// operator-supplied values and has no default.
/// Test-only trusted context matching the small fixtures used across the
/// prover-server tests: a quotient of four coefficients and a trace height
/// of eight, under a degree bound of 2^2.
#[cfg(test)]
pub fn test_context() -> VerificationContext {
    VerificationContext {
        trace_height: 8,
        quotient_len: 4,
        log_degree_bound: 2,
    }
}

#[cfg(test)]
pub(crate) const TEST_LIMITS: VerifierLimits = VerifierLimits {
    max_domain_size: 1 << 20,
    max_terminal_layer: 1 << 20,
};

/// The largest two-adic subgroup order this field admits: `p - 1 = 2^27 * 15`.
pub const MAX_TWO_ADICITY: u32 = 27;

/// Why a verification request was refused against the trusted context.
///
/// Nothing was verified when this is returned.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ContextError {
    /// The verifier's own profile cannot express an exact degree bound, so
    /// accepting it would enforce a weaker bound than it states.
    ProfileInadmissible {
        log_degree_bound: u32,
        quotient_len: usize,
        domain_size: usize,
        reason: &'static str,
    },
    /// Proof-declared metadata disagrees with the trusted context.
    Mismatch {
        field: &'static str,
        expected: u64,
        declared: u64,
    },
}

impl core::fmt::Display for ContextError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            ContextError::ProfileInadmissible {
                log_degree_bound,
                quotient_len,
                domain_size,
                reason,
            } => write!(
                f,
                "verifier profile is inadmissible ({reason}): log_degree_bound={log_degree_bound} quotient_len={quotient_len} domain_size={domain_size}"
            ),
            ContextError::Mismatch {
                field,
                expected,
                declared,
            } => write!(
                f,
                "proof declares {field}={declared}; trusted context requires exactly {expected}"
            ),
        }
    }
}

/// Verifier-owned protocol context for DEEP-ALI verification.
///
/// Every field here is a verifier decision. A proof may declare the same
/// quantities, but they are treated as claims to be checked against this
/// context, never as the source of truth. Following the
/// `TSCP_DEEP_ALI_FRI_QUERIES` precedent there is no implicit default: the
/// operator supplies all three and startup fails closed if any is absent.
///
/// The mechanism is implemented; the values are unfrozen deployment decisions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VerificationContext {
    /// Expected trace height for the job being verified.
    pub trace_height: usize,
    /// Expected quotient length for the job being verified.
    pub quotient_len: usize,
    /// Verifier-owned degree bound, the `k` in "degree < 2^k".
    pub log_degree_bound: u32,
}

/// The codeword domain for a DEEP-ALI claim: the least power of two that both
/// holds the quotient and exceeds the degree bound.
///
/// It must exceed `2^k`, otherwise the degree test cannot fail and the claim is
/// vacuous. Taking the least such value gives blowup 2. This is deliberately not
/// [`VerificationContext::expected_domain_size`], which is the trace evaluation
/// domain the identity check needs; the two are different sizes on a real profile.
pub fn codeword_domain_for(quotient_len: usize, log_degree_bound: u32) -> Option<usize> {
    let quotient_domain = quotient_len.checked_next_power_of_two()?.max(2);
    let degree_bound = 1usize.checked_shl(log_degree_bound)?;
    let codeword_domain = quotient_domain.max(degree_bound.checked_mul(2)?);
    // The quotient codeword needs one more two-adic bit than the degree bound
    // because the minimum blowup is 2. A bound at the field's maximum
    // two-adicity therefore cannot be represented as a valid codeword domain.
    domain_shape_ok(codeword_domain).then_some(codeword_domain)
}

impl VerificationContext {
    /// The domain size implied by the trusted quotient length.
    ///
    /// The domain is the next power of two above the quotient length, which is
    /// what fixes the blowup factor `domain_size / 2^k`.
    pub fn expected_domain_size(&self) -> Option<usize> {
        if self.quotient_len == 0 {
            return None;
        }
        self.quotient_len
            .checked_next_power_of_two()
            .map(|n| n.max(2))
    }

    /// The FRI codeword domain: the point set the quotient is evaluated over and
    /// the set the FRI fold starts from.
    ///
    /// This is deliberately not [`Self::expected_domain_size`]. That returns the
    /// trace evaluation domain, which the identity check needs to equal
    /// `trace_height` so trace rows and `q(x)` share a point set. FRI needs a
    /// domain larger than the degree bound, or the degree test cannot fail. One
    /// value cannot be both, so they are named separately.
    ///
    /// The codeword domain is `2 * 2^k`: the smallest power of two that gives
    /// blowup 2, i.e. the least redundancy that makes `deg < 2^k` refutable.
    pub fn codeword_domain_size(&self) -> Option<usize> {
        codeword_domain_for(self.quotient_len, self.log_degree_bound)
    }

    /// `codeword_domain_size() / 2^k`, the FRI blowup.
    pub fn codeword_blowup(&self) -> Option<usize> {
        let degree_bound = 1usize.checked_shl(self.log_degree_bound)?;
        if degree_bound == 0 {
            return None;
        }
        self.codeword_domain_size().map(|n| n / degree_bound)
    }

    /// Admit the verifier's own profile, returning the implied domain size.
    ///
    /// Three conditions, all arithmetic:
    ///
    /// 1. `1 <= k < MAX_TWO_ADICITY`: the degree bound needs one additional
    ///    two-adic bit for the minimum blowup-2 codeword domain.
    /// 2. `quotient_len <= 2^k`, so the bound actually covers the quotient.
    /// 3. `domain_size <= 2^(2k)`, so the natural terminal layer admits an
    ///    *exact* bound. This is the condition `terminal_bound_is_exact`
    ///    establishes; a profile failing it would enforce a weaker bound than
    ///    it states, which is precisely the defect the bounded route repaired.
    /// 4. The derived codeword domain must itself be a supported two-adic subgroup.
    pub fn admit(&self) -> Result<usize, ContextError> {
        let k = self.log_degree_bound;
        let domain_size = self
            .expected_domain_size()
            .ok_or(ContextError::ProfileInadmissible {
                log_degree_bound: k,
                quotient_len: self.quotient_len,
                domain_size: 0,
                reason: "quotient_len is zero or its next power of two overflows usize",
            })?;
        if k == 0 || k >= MAX_TWO_ADICITY {
            return Err(ContextError::ProfileInadmissible {
                log_degree_bound: k,
                quotient_len: self.quotient_len,
                domain_size,
                reason:
                    "log_degree_bound must leave one two-adic bit for the blowup-2 codeword domain",
            });
        }
        let bound = 1usize << k;
        if self.quotient_len > bound {
            return Err(ContextError::ProfileInadmissible {
                log_degree_bound: k,
                quotient_len: self.quotient_len,
                domain_size,
                reason: "degree bound is tighter than the quotient length",
            });
        }
        // Exactness: domain_size <= 2^(2k). Computed in u128 so no profile
        // value can overflow the comparison.
        let bound_sq = (bound as u128) * (bound as u128);
        if domain_size as u128 > bound_sq {
            return Err(ContextError::ProfileInadmissible {
                log_degree_bound: k,
                quotient_len: self.quotient_len,
                domain_size,
                reason: "blowup exceeds the bound, so no exact terminal bound exists at this shape",
            });
        }
        // The trace evaluation domain must remain a subgroup of the codeword
        // domain, so the identity check can read `q(x)` at trace points from the
        // codeword evaluations rather than needing a second commitment. Both are
        // powers of two, so divisibility is the whole requirement.
        let Some(codeword) = self.codeword_domain_size() else {
            return Err(ContextError::ProfileInadmissible {
                log_degree_bound: k,
                quotient_len: self.quotient_len,
                domain_size,
                reason: "codeword domain is not a supported two-adic subgroup",
            });
        };
        if codeword % domain_size != 0 {
            return Err(ContextError::ProfileInadmissible {
                log_degree_bound: k,
                quotient_len: self.quotient_len,
                domain_size,
                reason: "trace domain does not divide the codeword domain",
            });
        }
        Ok(domain_size)
    }

    /// Bind proof-declared metadata to this trusted context.
    ///
    /// This stops a proof from selecting its own *shape* parameters. Agreement
    /// among the proof's own fields is not binding; agreement with an
    /// independently supplied context is.
    ///
    /// Scope limit, stated plainly: this is **metadata/profile binding, not
    /// unique job binding.** The wire carries no job identifier, and the
    /// context is one process-wide configuration. Two distinct jobs that share
    /// a trace height, quotient length and domain size are not distinguished
    /// here. Calling this "job binding" would overstate it until an
    /// independently trusted job identity, or an equivalent binding, exists.
    pub fn bind(
        &self,
        trace_height: usize,
        quotient_len: usize,
        domain_size: usize,
    ) -> Result<(), ContextError> {
        let expected_domain =
            self.expected_domain_size()
                .ok_or(ContextError::ProfileInadmissible {
                    log_degree_bound: self.log_degree_bound,
                    quotient_len: self.quotient_len,
                    domain_size: 0,
                    reason: "quotient_len is zero or its next power of two overflows usize",
                })?;
        if trace_height != self.trace_height {
            return Err(ContextError::Mismatch {
                field: "trace_height",
                expected: self.trace_height as u64,
                declared: trace_height as u64,
            });
        }
        if quotient_len != self.quotient_len {
            return Err(ContextError::Mismatch {
                field: "quotient_len",
                expected: self.quotient_len as u64,
                declared: quotient_len as u64,
            });
        }
        if domain_size != expected_domain {
            return Err(ContextError::Mismatch {
                field: "domain_size",
                expected: expected_domain as u64,
                declared: domain_size as u64,
            });
        }
        Ok(())
    }

    /// Binding for the plain DEEP-ALI route, whose declared domain is the
    /// codeword domain rather than the trace domain.
    ///
    /// The identity route keeps [`Self::bind`], because its declared domain is
    /// the trace evaluation domain. Keeping them separate is the point: one
    /// value cannot serve both.
    pub fn bind_codeword(
        &self,
        trace_height: usize,
        quotient_len: usize,
        domain_size: usize,
    ) -> Result<(), ContextError> {
        let expected_domain =
            self.codeword_domain_size()
                .ok_or(ContextError::ProfileInadmissible {
                    log_degree_bound: self.log_degree_bound,
                    quotient_len: self.quotient_len,
                    domain_size: 0,
                    reason: "quotient_len or log_degree_bound does not yield a codeword domain",
                })?;
        if trace_height != self.trace_height {
            return Err(ContextError::Mismatch {
                field: "trace_height",
                expected: self.trace_height as u64,
                declared: trace_height as u64,
            });
        }
        if quotient_len != self.quotient_len {
            return Err(ContextError::Mismatch {
                field: "quotient_len",
                expected: self.quotient_len as u64,
                declared: quotient_len as u64,
            });
        }
        if domain_size != expected_domain {
            return Err(ContextError::Mismatch {
                field: "domain_size",
                expected: expected_domain as u64,
                declared: domain_size as u64,
            });
        }
        Ok(())
    }

    /// Enforce the joint degree/root-bound profile used by the full DEEP-ALI
    /// identity check. For m distinct DEEP points, the false-identity
    /// polynomial has degree at most max(D - 1 + m, H + m - 2), where
    /// D = 2^k and H is the trace height. The codeword domain N must be
    /// strictly larger for a nontrivial root bound.
    pub fn admit_identity_degree_bound(&self, deep_point_count: usize) -> Result<(), ContextError> {
        self.admit()?;
        let k = self.log_degree_bound;
        let codeword = self
            .codeword_domain_size()
            .ok_or(ContextError::ProfileInadmissible {
                log_degree_bound: k,
                quotient_len: self.quotient_len,
                domain_size: 0,
                reason: "identity codeword domain is not a supported two-adic subgroup",
            })?;
        if deep_point_count == 0 || self.trace_height < 2 {
            return Err(ContextError::ProfileInadmissible {
                log_degree_bound: k,
                quotient_len: self.quotient_len,
                domain_size: codeword,
                reason:
                    "full identity profile requires positive DEEP point count and trace height >= 2",
            });
        }
        let m = deep_point_count as u128;
        let degree_bound = 1u128 << k;
        if degree_bound != self.trace_height as u128 {
            return Err(ContextError::ProfileInadmissible {
                log_degree_bound: k,
                quotient_len: self.quotient_len,
                domain_size: codeword,
                reason: "full identity profile requires D = H so quotient and trace proximity use the same rate-1/2 codeword domain",
            });
        }
        if self.quotient_len > self.trace_height - 1 {
            return Err(ContextError::ProfileInadmissible {
                log_degree_bound: k,
                quotient_len: self.quotient_len,
                domain_size: codeword,
                reason: "combined DEEP quotient length must be at most H - 1",
            });
        }
        let quotient_identity_degree = degree_bound - 1 + m;
        let trace_identity_degree = self.trace_height as u128 + m - 2;
        let required = quotient_identity_degree.max(trace_identity_degree);
        if (codeword as u128) <= required {
            return Err(ContextError::ProfileInadmissible {
                log_degree_bound: k,
                quotient_len: self.quotient_len,
                domain_size: codeword,
                reason: "codeword domain must exceed max(D - 1 + m, H + m - 2) for the identity root bound",
            });
        }
        Ok(())
    }
}

/// Exact membership test for the trace evaluation domain.
///
/// The trace domain on this path is the two-adic subgroup of order
/// `height`, because `interpolate_subgroup` interpolates the column over
/// exactly that subgroup. Membership is therefore `z^height == 1`:
///
/// - `F_p^*` is cyclic of order `p - 1 = 2^27 * 15`, so the solutions of
///   `z^h = 1` for `h = 2^k`, `k <= 27`, form the unique subgroup of order
///   `h` — the same set `two_adic_domain(h)` enumerates.
/// - `z = 0` is excluded by the test itself (`0^h = 0 != 1`), which is
///   correct: zero is not a root of unity.
///
/// Cost is `log2(height)` field multiplications, so the check is affordable
/// on every call and does not need a table.
pub fn trace_domain_contains(z: BabyBear, height: usize) -> bool {
    debug_assert!(height >= 2 && height.is_power_of_two());
    z.exp_u64(height as u64) == BabyBear::ONE
}

/// Membership in the complete canonical two-adic FRI evaluation subgroup.
pub(crate) fn codeword_domain_contains(z: BabyBear, domain_size: usize) -> bool {
    debug_assert!(domain_size >= 2 && domain_size.is_power_of_two());
    z.exp_u64(domain_size as u64) == BabyBear::ONE
}

/// A bound DEEP-ALI to FRI output: the FRI proof plus the point set that was
/// observed into its transcript and the trace domain it was checked against.
pub struct DeepAliFriBoundOutput {
    /// The FRI proof over the quotient.
    pub proof: FriProof,
    /// The evaluation domain the quotient was committed over.
    pub domain: Vec<BabyBear>,
    /// Quotient length before zero-padding.
    pub quotient_len: usize,
    /// Domain size actually used.
    pub domain_size: usize,
    /// Height of the trace the quotient was built from. Defines `D_trace`.
    pub trace_height: usize,
    /// The DEEP points, in the order they were observed into the transcript.
    pub deep_points: Vec<BabyBear>,
}

impl core::fmt::Debug for DeepAliFriBoundOutput {
    /// `FriProof` carries no `Debug` in `oracle-layer`, so the bound output
    /// reports its scalar shape and withholds the proof body rather than
    /// forcing a derive on a shared crate for a test convenience.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("DeepAliFriBoundOutput")
            .field("quotient_len", &self.quotient_len)
            .field("domain_size", &self.domain_size)
            .field("trace_height", &self.trace_height)
            .field("deep_points", &self.deep_points)
            .field("query_proofs", &self.proof.query_proofs.len())
            .finish_non_exhaustive()
    }
}

pub(crate) fn check_trace_height(height: usize) -> Result<(), BoundError> {
    if height < 2 || !height.is_power_of_two() || height.trailing_zeros() > MAX_TWO_ADICITY {
        return Err(BoundError::TraceHeight(height));
    }
    Ok(())
}

pub(crate) fn check_points_out_of_domain(
    points: &[BabyBear],
    trace_height: usize,
) -> Result<(), BoundError> {
    for (index, &z) in points.iter().enumerate() {
        if trace_domain_contains(z, trace_height) {
            return Err(BoundError::PointInTraceDomain { index });
        }
    }
    Ok(())
}

/// Reject DEEP points in the full FRI evaluation domain, not merely in the
/// smaller trace subgroup. The identity denominator is evaluated at FRI query
/// points, so every point in the codeword subgroup must be excluded.
pub(crate) fn check_points_distinct(points: &[BabyBear]) -> Result<(), BoundError> {
    for (i, first) in points.iter().enumerate() {
        for (j, second) in points.iter().enumerate().skip(i + 1) {
            if first == second {
                return Err(BoundError::DuplicateDeepPoint {
                    first: i,
                    second: j,
                });
            }
        }
    }
    Ok(())
}

/// Bind the statement inputs for the quotient-only DEEP-ALI route before
/// observing its externally supplied DEEP points. Numeric IDs are draft
/// protocol identifiers, not a frozen production profile.
#[derive(Clone, Copy)]
struct DeepAliFriTranscriptProfile {
    bounded: bool,
    trace_height: usize,
    quotient_len: usize,
    domain_size: usize,
    log_degree_bound: u32,
    num_queries: usize,
    deep_point_count: usize,
}

/// Bind the statement inputs for the quotient-only DEEP-ALI route before
/// observing its externally supplied DEEP points. Numeric IDs are draft
/// protocol identifiers, not a frozen production profile.
fn observe_deep_ali_fri_profile<C: CanObserve<BabyBear>>(
    challenger: &mut C,
    profile: DeepAliFriTranscriptProfile,
) {
    let values = [
        0x54534350u64, // TSCP
        0x4445414c,    // DEEP
        0x46524931,    // FRI1
        0x52415731,    // RAW1: caller-supplied DEEP statement points
        1,             // transcript profile version
        if profile.bounded { 2 } else { 1 },
        1, // BabyBear field identifier
        1, // DuplexChallenger<BabyBear, Poseidon2BabyBear<16>, 16, 8>
        1, // Merkle commitment identifier
        0, // unshifted two-adic subgroup/coset identifier
        1, // caller-supplied point statement encoding
        1, // rejection-sampled FRI query indices
        1, // FRI queries with replacement
        u64::try_from(profile.trace_height).expect("trace height fits u64"),
        u64::try_from(profile.quotient_len).expect("quotient length fits u64"),
        u64::try_from(profile.domain_size).expect("domain size fits u64"),
        u64::from(profile.log_degree_bound),
        u64::try_from(profile.num_queries).expect("query count fits u64"),
        u64::try_from(profile.deep_point_count).expect("DEEP point count fits u64"),
        0, // no grinding is applied in this profile
    ];
    for value in values {
        assert!(
            value < u64::from(BabyBear::ORDER_U32),
            "DEEP-ALI transcript profile values must be canonical BabyBear elements"
        );
        challenger.observe(BabyBear::from_u64(value));
    }
    challenger.observe(primitive_root(profile.trace_height));
    challenger.observe(primitive_root(profile.domain_size));
}

pub(crate) fn check_points_outside_codeword_domain(
    points: &[BabyBear],
    codeword_domain_size: usize,
) -> Result<(), BoundError> {
    if codeword_domain_size < 2
        || !codeword_domain_size.is_power_of_two()
        || codeword_domain_size.trailing_zeros() > MAX_TWO_ADICITY
    {
        return Err(BoundError::DomainMismatch {
            claimed_size: codeword_domain_size,
            expected_size: 0,
            domain_len: 0,
        });
    }
    for (index, &z) in points.iter().enumerate() {
        if codeword_domain_contains(z, codeword_domain_size) {
            return Err(BoundError::PointInCodewordDomain { index });
        }
    }
    Ok(())
}

/// Prove, with the DEEP sampling obligation enforced and the points bound
/// into the transcript.
///
/// Refuses before doing any work if a point is in the trace domain, observes
/// every point into `fri_challenger` in order, and only then commits the
/// quotient. The observation order is the contract the verifier relies on.
pub fn deep_ali_fri_prove_bound(
    quotient_coeffs: &[BabyBear],
    deep_points: &[BabyBear],
    trace_height: usize,
    fri_challenger: &mut Challenger,
    num_queries: usize,
) -> Result<DeepAliFriBoundOutput, BoundError> {
    check_trace_height(trace_height)?;
    if quotient_coeffs.is_empty() {
        return Err(BoundError::QuotientAbsent);
    }
    if num_queries == 0 {
        return Err(BoundError::ZeroQueries);
    }
    check_points_out_of_domain(deep_points, trace_height)?;
    check_points_distinct(deep_points)?;

    let n = quotient_coeffs.len().next_power_of_two().max(2);
    observe_deep_ali_fri_profile(
        fri_challenger,
        DeepAliFriTranscriptProfile {
            bounded: false,
            trace_height,
            quotient_len: quotient_coeffs.len(),
            domain_size: n,
            log_degree_bound: 0,
            num_queries,
            deep_point_count: deep_points.len(),
        },
    );

    // Binding step: the points enter the transcript BEFORE the commitment, so
    // the betas and query indices depend on them and a substituted point set
    // cannot verify against a proof produced for another set.
    for &z in deep_points {
        fri_challenger.observe(z);
    }

    let mut padded = quotient_coeffs.to_vec();
    padded.resize(n, BabyBear::ZERO);

    let omega = primitive_root(n);
    let evals = Radix2Interpolator::fft(&padded, omega);
    let domain = two_adic_domain(n);

    let proof = fri_prove(evals, domain.clone(), fri_challenger, num_queries);

    Ok(DeepAliFriBoundOutput {
        proof,
        domain,
        quotient_len: quotient_coeffs.len(),
        domain_size: n,
        trace_height,
        deep_points: deep_points.to_vec(),
    })
}

/// Verify a bound output. Enforces, in this order: the trace height is a
/// two-adic height; the claimed domain is exactly the canonical two-adic
/// domain of the size implied by the claimed quotient length; every DEEP
/// point is outside the trace domain; and only then the FRI proof, against a
/// transcript that has been given the same points in the same order.
///
/// The point check is not a formality about the prover's honesty: it is the
/// verifier's own obligation, and it runs before FRI so that an inadmissible
/// point is reported as such rather than masked as a proof failure.
pub fn deep_ali_fri_verify_bound(
    out: &DeepAliFriBoundOutput,
    fri_challenger: &mut Challenger,
    num_queries: usize,
) -> Result<(), BoundError> {
    if num_queries == 0 {
        return Err(BoundError::ZeroQueries);
    }
    if out.proof.query_indices.len() != num_queries || out.proof.query_proofs.len() != num_queries {
        return Err(BoundError::QueryCountMismatch {
            required: num_queries,
            indices: out.proof.query_indices.len(),
            proofs: out.proof.query_proofs.len(),
        });
    }
    check_trace_height(out.trace_height)?;

    let expected_size = out.quotient_len.next_power_of_two().max(2);
    if !domain_shape_ok(out.domain_size) {
        return Err(BoundError::DomainMismatch {
            claimed_size: out.domain_size,
            expected_size,
            domain_len: out.domain.len(),
        });
    }
    if out.domain_size != expected_size || out.domain.len() != out.domain_size {
        return Err(BoundError::DomainMismatch {
            claimed_size: out.domain_size,
            expected_size,
            domain_len: out.domain.len(),
        });
    }

    let canonical = two_adic_domain(out.domain_size);
    for (index, (claimed, expected)) in out.domain.iter().zip(canonical.iter()).enumerate() {
        if claimed != expected {
            return Err(BoundError::DomainNotCanonical { index });
        }
    }

    check_points_out_of_domain(&out.deep_points, out.trace_height)?;
    check_points_distinct(&out.deep_points)?;
    observe_deep_ali_fri_profile(
        fri_challenger,
        DeepAliFriTranscriptProfile {
            bounded: false,
            trace_height: out.trace_height,
            quotient_len: out.quotient_len,
            domain_size: out.domain_size,
            log_degree_bound: 0,
            num_queries,
            deep_point_count: out.deep_points.len(),
        },
    );

    for &z in &out.deep_points {
        fri_challenger.observe(z);
    }

    if fri_verify(&out.domain, &out.proof, fri_challenger, num_queries) {
        Ok(())
    } else {
        Err(BoundError::FriRejected)
    }
}

#[cfg(test)]
mod bound_tests {
    use super::*;
    use p3_baby_bear::default_babybear_poseidon2_16;
    use p3_challenger::CanSample;

    /// Out-of-domain witness: 31 generates `F_p^*` (order `p - 1 = 2^27 * 15`),
    /// so it lies in no proper two-adic subgroup of this field. Using it keeps
    /// the "out of domain" side of these tests independent of the code under
    /// test.
    const OUT_OF_DOMAIN: u64 = 31;

    fn challenger() -> Challenger {
        Challenger::new(default_babybear_poseidon2_16())
    }

    fn quotient() -> Vec<BabyBear> {
        (1u64..=4).map(BabyBear::from_u64).collect()
    }

    fn point(v: u64) -> BabyBear {
        BabyBear::from_u64(v)
    }

    // ── The predicate itself ────────────────────────────────────────────

    #[test]
    fn membership_test_accepts_exactly_the_subgroup() {
        for log_h in 1u32..=8 {
            let h = 1usize << log_h;
            let omega = primitive_root(h);
            for i in 0..h {
                let z = omega.exp_u64(i as u64);
                assert!(
                    trace_domain_contains(z, h),
                    "h={h}: subgroup element {i} must be in the domain"
                );
            }
            // 31 is not in any proper two-adic subgroup: order(31) = p - 1.
            assert!(
                !trace_domain_contains(point(OUT_OF_DOMAIN), h),
                "h={h}: 31 must be outside the domain"
            );
            assert!(
                !trace_domain_contains(BabyBear::ZERO, h),
                "h={h}: zero is not a root of unity"
            );
        }
    }

    #[test]
    fn membership_test_separates_adjacent_heights() {
        // A 2h-th root that is not an h-th root must be outside the h-domain:
        // this is what makes the test sensitive to the height actually used,
        // rather than to "some power of two".
        let h = 8usize;
        let omega_2h = primitive_root(2 * h);
        let z = omega_2h.exp_u64(1);
        assert!(
            trace_domain_contains(z, 2 * h),
            "the element is in the 2h-domain"
        );
        assert!(!trace_domain_contains(z, h), "and outside the h-domain");
        assert!(
            codeword_domain_contains(z, 2 * h),
            "the same point is inside the expanded FRI codeword domain"
        );
        assert_eq!(
            check_points_outside_codeword_domain(&[z], 2 * h),
            Err(BoundError::PointInCodewordDomain { index: 0 }),
            "a point outside the trace subgroup but inside the codeword subgroup must be rejected"
        );
        assert!(
            check_points_outside_codeword_domain(&[point(OUT_OF_DOMAIN)], 2 * h).is_ok(),
            "a point outside the complete codeword subgroup remains admissible"
        );
    }

    // ── Prover-side refusal ─────────────────────────────────────────────

    #[test]
    fn prover_refuses_an_in_domain_point() {
        let mut ch = challenger();
        let err = deep_ali_fri_prove_bound(&quotient(), &[BabyBear::ONE], 8, &mut ch, 4)
            .expect_err("an in-domain DEEP point must be refused");
        assert_eq!(err, BoundError::PointInTraceDomain { index: 0 });
    }

    #[test]
    fn prover_refuses_an_impossible_trace_height() {
        let mut ch = challenger();
        assert_eq!(
            deep_ali_fri_prove_bound(&quotient(), &[point(OUT_OF_DOMAIN)], 6, &mut ch, 4)
                .expect_err("6 is not a power of two"),
            BoundError::TraceHeight(6)
        );
        let mut ch = challenger();
        assert_eq!(
            deep_ali_fri_prove_bound(
                &quotient(),
                &[point(OUT_OF_DOMAIN)],
                1usize << 28,
                &mut ch,
                4
            )
            .expect_err("2^28 exceeds the field's two-adicity"),
            BoundError::TraceHeight(1usize << 28)
        );
    }

    // ── Round trip ──────────────────────────────────────────────────────

    #[test]
    fn raw_deep_ali_transcript_binds_statement_profile() {
        let mut k3 = challenger();
        observe_deep_ali_fri_profile(
            &mut k3,
            DeepAliFriTranscriptProfile {
                bounded: true,
                trace_height: 8,
                quotient_len: 4,
                domain_size: 16,
                log_degree_bound: 3,
                num_queries: 4,
                deep_point_count: 1,
            },
        );
        let k3_challenge: BabyBear = k3.sample();

        let mut k4 = challenger();
        observe_deep_ali_fri_profile(
            &mut k4,
            DeepAliFriTranscriptProfile {
                bounded: true,
                trace_height: 8,
                quotient_len: 4,
                domain_size: 16,
                log_degree_bound: 4,
                num_queries: 4,
                deep_point_count: 1,
            },
        );
        let k4_challenge: BabyBear = k4.sample();

        assert_ne!(
            k3_challenge, k4_challenge,
            "different degree-bound profiles must not share the same transcript prefix"
        );
    }

    #[test]
    fn duplicate_deep_points_are_rejected() {
        assert_eq!(
            check_points_distinct(&[point(31), point(31)]),
            Err(BoundError::DuplicateDeepPoint {
                first: 0,
                second: 1
            })
        );
        assert_eq!(check_points_distinct(&[point(31), point(37)]), Ok(()));
    }

    #[test]
    fn bounded_prover_rejects_duplicate_deep_points() {
        let points = [point(31), point(31)];
        let mut ch = challenger();
        assert_eq!(
            deep_ali_fri_prove_degree_bounded(&quotient(), &points, 8, 3, &mut ch, 4).err(),
            Some(BoundError::DuplicateDeepPoint {
                first: 0,
                second: 1
            })
        );
    }

    #[test]
    fn bounded_prover_rejects_a_point_in_codeword_domain_but_outside_trace_domain() {
        let h = 8usize;
        let n = 16usize;
        let z = primitive_root(n);
        assert!(!trace_domain_contains(z, h));
        assert!(codeword_domain_contains(z, n));
        let mut ch = challenger();
        assert_eq!(
            deep_ali_fri_prove_degree_bounded(&quotient(), &[z], h, 3, &mut ch, 4).err(),
            Some(BoundError::PointInCodewordDomain { index: 0 })
        );
    }

    #[test]
    fn bound_round_trip_accepts_an_out_of_domain_point() {
        let mut prover_ch = challenger();
        let out = deep_ali_fri_prove_bound(
            &quotient(),
            &[point(OUT_OF_DOMAIN), point(OUT_OF_DOMAIN + 1)],
            8,
            &mut prover_ch,
            4,
        )
        .expect("an out-of-domain point must be accepted");
        let mut verifier_ch = challenger();
        assert_eq!(deep_ali_fri_verify_bound(&out, &mut verifier_ch, 4), Ok(()));
    }

    // ── Verifier-side obligations, each failing for its own reason ───────

    #[test]
    fn verifier_rejects_zero_queries_before_transcript_work() {
        let mut prover_ch = challenger();
        let out =
            deep_ali_fri_prove_bound(&quotient(), &[point(OUT_OF_DOMAIN)], 8, &mut prover_ch, 4)
                .expect("valid proof");
        assert_eq!(
            deep_ali_fri_verify_bound(&out, &mut challenger(), 0),
            Err(BoundError::ZeroQueries)
        );
    }

    #[test]
    fn verifier_requires_exact_query_index_and_proof_cardinality() {
        let mut prover_ch = challenger();
        let mut out =
            deep_ali_fri_prove_bound(&quotient(), &[point(OUT_OF_DOMAIN)], 8, &mut prover_ch, 4)
                .expect("valid proof");

        assert!(matches!(
            deep_ali_fri_verify_bound(&out, &mut challenger(), 3),
            Err(BoundError::QueryCountMismatch { required: 3, .. })
        ));
        assert!(matches!(
            deep_ali_fri_verify_bound(&out, &mut challenger(), 5),
            Err(BoundError::QueryCountMismatch { required: 5, .. })
        ));
        assert_eq!(
            deep_ali_fri_verify_bound(&out, &mut challenger(), 4),
            Ok(())
        );

        out.proof.query_indices.pop();
        assert!(matches!(
            deep_ali_fri_verify_bound(&out, &mut challenger(), 4),
            Err(BoundError::QueryCountMismatch { indices: 3, .. })
        ));
    }

    #[test]
    fn verifier_enforces_the_membership_obligation_itself() {
        let mut prover_ch = challenger();
        let mut out =
            deep_ali_fri_prove_bound(&quotient(), &[point(OUT_OF_DOMAIN)], 8, &mut prover_ch, 4)
                .expect("valid proof");
        // Swap the point for an in-domain one. The prover never produced a
        // proof for this point set, but the obligation must fire first and on
        // its own grounds: the verifier does not take the prover's word.
        out.deep_points[0] = BabyBear::ONE;
        let mut verifier_ch = challenger();
        assert_eq!(
            deep_ali_fri_verify_bound(&out, &mut verifier_ch, 4),
            Err(BoundError::PointInTraceDomain { index: 0 })
        );
    }

    #[test]
    fn verifier_rejects_a_non_canonical_domain() {
        let mut prover_ch = challenger();
        let mut out =
            deep_ali_fri_prove_bound(&quotient(), &[point(OUT_OF_DOMAIN)], 8, &mut prover_ch, 4)
                .expect("valid proof");
        out.domain[1] += BabyBear::ONE;
        let mut verifier_ch = challenger();
        assert_eq!(
            deep_ali_fri_verify_bound(&out, &mut verifier_ch, 4),
            Err(BoundError::DomainNotCanonical { index: 1 })
        );
    }

    #[test]
    fn verifier_rejects_a_domain_size_that_disagrees_with_the_quotient_length() {
        let mut prover_ch = challenger();
        let mut out =
            deep_ali_fri_prove_bound(&quotient(), &[point(OUT_OF_DOMAIN)], 8, &mut prover_ch, 4)
                .expect("valid proof");
        out.domain_size *= 2;
        let mut verifier_ch = challenger();
        assert!(matches!(
            deep_ali_fri_verify_bound(&out, &mut verifier_ch, 4),
            Err(BoundError::DomainMismatch { .. })
        ));
    }

    #[test]
    fn verifier_rejects_a_tampered_proof() {
        let mut prover_ch = challenger();
        let mut out =
            deep_ali_fri_prove_bound(&quotient(), &[point(OUT_OF_DOMAIN)], 8, &mut prover_ch, 4)
                .expect("valid proof");
        out.proof.query_proofs[0][0].opening_x.leaf_value += BabyBear::ONE;
        let mut verifier_ch = challenger();
        assert_eq!(
            deep_ali_fri_verify_bound(&out, &mut verifier_ch, 4),
            Err(BoundError::FriRejected)
        );
    }

    // ── The point of the whole exercise: binding, not merely checking ────

    #[test]
    fn substituting_another_admissible_point_breaks_verification() {
        let mut prover_ch = challenger();
        let mut out =
            deep_ali_fri_prove_bound(&quotient(), &[point(OUT_OF_DOMAIN)], 8, &mut prover_ch, 4)
                .expect("valid proof");
        // A different point, also legitimately outside the trace domain. If the
        // points were only *checked* and not *bound*, this would still verify.
        out.deep_points[0] = point(OUT_OF_DOMAIN + 7);
        let mut verifier_ch = challenger();
        assert_eq!(
            deep_ali_fri_verify_bound(&out, &mut verifier_ch, 4),
            Err(BoundError::FriRejected),
            "an admissible but substituted DEEP point must break the transcript"
        );
    }

    #[test]
    fn the_same_points_verify_against_a_fresh_challenger_only() {
        let mut prover_ch = challenger();
        let out =
            deep_ali_fri_prove_bound(&quotient(), &[point(OUT_OF_DOMAIN)], 8, &mut prover_ch, 4)
                .expect("valid proof");
        // Same challenger type, same seed, same points, same order: accepts.
        assert_eq!(
            deep_ali_fri_verify_bound(&out, &mut challenger(), 4),
            Ok(())
        );
        // A different query budget is a different protocol run: rejects.
        assert!(matches!(
            deep_ali_fri_verify_bound(&out, &mut challenger(), 5),
            Err(BoundError::QueryCountMismatch {
                required: 5,
                indices: 4,
                proofs: 4
            })
        ));
    }
}

/// Condition D audit probes. These are deliberately adversarial: they exist to
/// demonstrate what the current verifier does NOT test, so the degree-bound gap
/// is recorded as measured behaviour rather than as an assertion about the code.
#[cfg(test)]
mod degree_bound_audit {
    use super::*;
    use p3_baby_bear::{default_babybear_poseidon2_16, BabyBear};
    use p3_field::PrimeCharacteristicRing;

    fn challenger() -> Challenger {
        Challenger::new(default_babybear_poseidon2_16())
    }

    /// A quotient-shaped coefficient vector whose degree is `degree`, i.e. far
    /// above any plausible `max_degree` for the trace heights in play.
    fn high_degree_poly(degree: usize) -> Vec<BabyBear> {
        (0..=degree)
            .map(|i| BabyBear::from_u64((i as u64 % 7) + 1))
            .collect()
    }

    /// REPAIR (2026-12-19): this test used to be named
    /// `bounded_verifier_accepts_degree_100_under_a_degree_16_claim` and
    /// pinned the defect: a degree-100 quotient folds to about degree 12 and
    /// fitted inside 16 terminal leaves under a claim of "degree < 16",
    /// because nothing authenticated or degree-checked the terminal layer.
    ///
    /// The terminal layer is now recomputed by the verifier from the supplied
    /// terminal polynomial, whose coefficient count is bounded by
    /// `floor((2^k - 1) / 2^rounds) + 1`. A degree-100 quotient cannot
    /// reproduce the committed terminal root at that length, so it is refused.
    #[test]
    fn bounded_verifier_rejects_a_point_in_codeword_domain_but_outside_trace_domain() {
        let quotient = high_degree_poly(9);
        let mut pch = challenger();
        let mut out = deep_ali_fri_prove_degree_bounded(
            &quotient,
            &[BabyBear::from_u64(31)],
            8,
            3,
            &mut pch,
            4,
        )
        .expect("produce an honest bounded proof");
        let z = primitive_root(out.domain_size);
        assert!(!trace_domain_contains(z, out.trace_height));
        assert!(codeword_domain_contains(z, out.domain_size));
        out.deep_points[0] = z;

        let mut vch = challenger();
        assert_eq!(
            deep_ali_fri_verify_degree_bounded(&out, 3, &mut vch, 4, TEST_LIMITS),
            Err(BoundError::PointInCodewordDomain { index: 0 })
        );
    }

    #[test]
    fn bounded_verifier_rejects_duplicate_deep_points() {
        let first = BabyBear::from_u64(31);
        let second = (32u64..)
            .map(BabyBear::from_u64)
            .find(|z| *z != first && !codeword_domain_contains(*z, 16))
            .expect("find a second point outside the codeword subgroup");
        let points = [first, second];
        let quotient = vec![
            BabyBear::ONE,
            BabyBear::from_u64(2),
            BabyBear::from_u64(3),
            BabyBear::from_u64(4),
        ];
        let mut pch = challenger();
        let mut out = deep_ali_fri_prove_degree_bounded(&quotient, &points, 8, 3, &mut pch, 4)
            .expect("produce an honest bounded proof");
        out.deep_points[1] = out.deep_points[0];
        let mut vch = challenger();
        assert_eq!(
            deep_ali_fri_verify_degree_bounded(&out, 3, &mut vch, 4, TEST_LIMITS),
            Err(BoundError::DuplicateDeepPoint {
                first: 0,
                second: 1
            })
        );
    }

    #[test]
    fn bounded_verifier_rejects_degree_100_under_a_degree_16_claim() {
        let quotient = high_degree_poly(100);
        let points = vec![BabyBear::from_u64(31)];
        let k = 4u32; // the claim: degree < 2^4 = 16
        let mut pch = challenger();
        let out = deep_ali_fri_prove_degree_bounded(&quotient, &points, 16, k, &mut pch, 8)
            .expect("produce under k = 4");
        assert_eq!(
            out.proof.terminal_len, 8,
            "four exact folds leave eight evaluations"
        );

        let mut vch = challenger();
        assert_eq!(
            deep_ali_fri_verify_degree_bounded(&out, k, &mut vch, 8, TEST_LIMITS),
            Err(BoundError::FriRejected),
            "degree 100 must be refused under a degree < 16 claim"
        );
    }

    /// DEMONSTRATION, not a passing property: a polynomial of degree 100 is
    /// accepted by the bound verifier at a 16-row trace. The verifier has no
    /// degree parameter, and the fold-consistency checks it performs are
    /// satisfied by every genuine polynomial, so nothing in the protocol
    /// contradicts the producer's degree claim. Recorded so the gap is a
    /// measurement, not an opinion.
    #[test]
    fn current_verifier_accepts_a_polynomial_far_above_any_max_degree() {
        let quotient = high_degree_poly(100);
        let points = vec![BabyBear::from_u64(31)];
        let mut pch = challenger();
        let out = deep_ali_fri_prove_bound(&quotient, &points, 16, &mut pch, 8).expect("produce");
        let mut vch = challenger();
        let verdict = deep_ali_fri_verify_bound(&out, &mut vch, 8);
        println!(
            "AUDIT degree=100 quotient_len={} domain_size={} rounds={} verdict={:?}",
            out.quotient_len,
            out.domain_size,
            out.domain_size.trailing_zeros(),
            verdict
        );
        assert!(
            verdict.is_ok(),
            "if this now fails, a degree bound has been introduced; update the condition D record"
        );
    }

    #[test]
    fn verification_context_refuses_an_inadmissible_profile() {
        // Bound tighter than the quotient: 7 coefficients cannot be covered
        // by "degree < 2^2".
        let tight = VerificationContext {
            trace_height: 8,
            quotient_len: 7,
            log_degree_bound: 2,
        };
        assert!(matches!(
            tight.admit(),
            Err(ContextError::ProfileInadmissible { .. })
        ));

        // The quotient length exceeds the verifier's degree bound, so this
        // profile is inadmissible before a codeword domain is constructed.
        let slack = VerificationContext {
            trace_height: 8,
            quotient_len: 64,
            log_degree_bound: 2,
        };
        assert!(matches!(
            slack.admit(),
            Err(ContextError::ProfileInadmissible { .. })
        ));

        // Out-of-range bound.
        let zero = VerificationContext {
            trace_height: 8,
            quotient_len: 4,
            log_degree_bound: 0,
        };
        assert!(matches!(
            zero.admit(),
            Err(ContextError::ProfileInadmissible { .. })
        ));

        // The field admits trace subgroups through 2^27, but a degree bound
        // of 2^27 would require a 2^28 codeword domain (minimum blowup 2).
        // Reject this at profile admission rather than starting an unusable
        // verifier or attempting to construct a nonexistent subgroup.
        let unsupported_codeword = VerificationContext {
            trace_height: 1usize << 27,
            quotient_len: 1,
            log_degree_bound: 27,
        };
        assert!(matches!(
            unsupported_codeword.admit(),
            Err(ContextError::ProfileInadmissible { .. })
        ));
        assert_eq!(codeword_domain_for(1, 27), None);

        // A profile that satisfies all three conditions is admitted and
        // reports the domain implied by the trusted quotient length.
        let ok = VerificationContext {
            trace_height: 8,
            quotient_len: 7,
            log_degree_bound: 3,
        };
        assert_eq!(ok.admit(), Ok(8));
    }

    #[test]
    fn verification_context_requires_a_nontrivial_identity_root_bound() {
        // H=8, D=8, N=16. For m=8, max(D-1+m, H+m-2)=15,
        // so the root bound is nontrivial. At m=9 the bound reaches N
        // and must be rejected; m=0 is not a full identity statement.
        let ctx = VerificationContext {
            trace_height: 8,
            quotient_len: 7,
            log_degree_bound: 3,
        };
        assert!(ctx.admit_identity_degree_bound(8).is_ok());
        assert!(ctx.admit_identity_degree_bound(9).is_err());
        assert!(ctx.admit_identity_degree_bound(0).is_err());

        // A profile with D < H may satisfy the algebraic root bound but
        // would leave no blowup for a trace-column proximity proof.
        let underbounded_trace = VerificationContext {
            trace_height: 16,
            quotient_len: 7,
            log_degree_bound: 3,
        };
        assert!(underbounded_trace.admit_identity_degree_bound(1).is_err());

        let oversized_bound = VerificationContext {
            trace_height: 8,
            quotient_len: 7,
            log_degree_bound: 4,
        };
        assert!(oversized_bound.admit_identity_degree_bound(1).is_err());

        let oversized_quotient = VerificationContext {
            trace_height: 8,
            quotient_len: 8,
            log_degree_bound: 3,
        };
        assert!(oversized_quotient.admit_identity_degree_bound(1).is_err());
    }

    #[test]
    fn verification_context_binds_declared_metadata_to_the_trusted_source() {
        let ctx = VerificationContext {
            trace_height: 8,
            quotient_len: 4,
            log_degree_bound: 2,
        };
        assert_eq!(ctx.bind(8, 4, 4), Ok(()));

        // A proof that agrees with itself but not with the context is refused.
        assert_eq!(
            ctx.bind(16, 4, 4),
            Err(ContextError::Mismatch {
                field: "trace_height",
                expected: 8,
                declared: 16,
            })
        );
        assert_eq!(
            ctx.bind(8, 8, 8),
            Err(ContextError::Mismatch {
                field: "quotient_len",
                expected: 4,
                declared: 8,
            })
        );
        // domain_size must equal the value implied by the trusted quotient
        // length, not merely be internally plausible.
        assert_eq!(
            ctx.bind(8, 4, 8),
            Err(ContextError::Mismatch {
                field: "domain_size",
                expected: 4,
                declared: 8,
            })
        );
    }

    #[test]
    fn verify_admits_the_domain_before_allocating_it() {
        // An honest proof at a small shape, then a declared domain far above the
        // ceiling. `out.domain` is deliberately left small, so the
        // quotient/domain consistency check would fire `DomainMismatch` if
        // admission ran after it. Observing `DomainExceedsLimit` shows admission
        // ran first, which is what keeps the canonical-domain allocation (about
        // 512 MiB at 2^27) unreachable from a declared size alone.
        let quotient = high_degree_poly(9);
        let points = vec![BabyBear::from_u64(31)];
        let mut pch = challenger();
        let mut out = deep_ali_fri_prove_degree_bounded(&quotient, &points, 16, 4, &mut pch, 8)
            .expect("produce");
        out.domain_size = 1usize << 27;
        let tight = VerifierLimits {
            max_domain_size: 1024,
            max_terminal_layer: 1024,
        };
        let mut vch = challenger();
        assert_eq!(
            deep_ali_fri_verify_degree_bounded(&out, 4, &mut vch, 8, tight),
            Err(BoundError::DomainExceedsLimit {
                declared: 1usize << 27,
                max: 1024,
            })
        );

        // Control. With a ceiling that admits the declared size, the same proof
        // reaches the consistency check and is refused there instead. Without
        // this, the assertion above could be explained by the value rather than
        // by the ordering.
        let roomy = VerifierLimits {
            max_domain_size: 1usize << 27,
            max_terminal_layer: 1usize << 27,
        };
        let mut control_ch = challenger();
        assert!(matches!(
            deep_ali_fri_verify_degree_bounded(&out, 4, &mut control_ch, 8, roomy),
            Err(BoundError::DomainMismatch { .. })
        ));
    }

    #[test]
    fn verify_refuses_a_terminal_layer_above_the_configured_ceiling() {
        let quotient = high_degree_poly(9);
        let points = vec![BabyBear::from_u64(31)];
        let mut pch = challenger();
        let out = deep_ali_fri_prove_degree_bounded(&quotient, &points, 16, 4, &mut pch, 8)
            .expect("produce");
        // This shape derives a two-leaf terminal layer after four exact folds.
        let tight = VerifierLimits {
            max_domain_size: 1 << 20,
            max_terminal_layer: 1,
        };
        tight
            .admit()
            .expect("a tight ceiling is still a coherent policy");
        let mut vch = challenger();
        assert_eq!(
            deep_ali_fri_verify_degree_bounded(&out, 4, &mut vch, 8, tight),
            Err(BoundError::TerminalLayerExceedsLimit {
                declared: 2,
                max: 1
            })
        );
        // The same proof passes once the ceiling admits its derived layer.
        let mut vch2 = challenger();
        assert_eq!(
            deep_ali_fri_verify_degree_bounded(&out, 4, &mut vch2, 8, TEST_LIMITS),
            Ok(())
        );
    }

    #[test]
    fn verifier_limits_must_be_a_coherent_policy() {
        let zero_domain = VerifierLimits {
            max_domain_size: 0,
            max_terminal_layer: 0,
        };
        assert!(zero_domain.admit().is_err());
        let zero_terminal = VerifierLimits {
            max_domain_size: 1024,
            max_terminal_layer: 0,
        };
        assert!(zero_terminal.admit().is_err());
        // A terminal ceiling above the domain ceiling is unreachable policy.
        let inverted = VerifierLimits {
            max_domain_size: 1024,
            max_terminal_layer: 2048,
        };
        assert!(inverted.admit().is_err());
        let ok = VerifierLimits {
            max_domain_size: 1024,
            max_terminal_layer: 1024,
        };
        assert!(ok.admit().is_ok());

        let above_field_capacity = VerifierLimits {
            max_domain_size: 1usize << 28,
            max_terminal_layer: 1usize << 27,
        };
        assert!(above_field_capacity.admit().is_err());
    }

    #[test]
    fn degree_bounded_round_trip_accepts_at_the_stated_bound() {
        let quotient = high_degree_poly(9);
        let points = vec![BabyBear::from_u64(31)];
        let mut pch = challenger();
        let out = deep_ali_fri_prove_degree_bounded(&quotient, &points, 16, 4, &mut pch, 8)
            .expect("produce");
        assert_eq!(out.proof.terminal_len, 2);
        assert_eq!(
            out.proof.roots.len(),
            out.domain_size.trailing_zeros() as usize
                - out.proof.terminal_len.trailing_zeros() as usize
                + 1
        );
        let mut vch = challenger();
        assert_eq!(
            deep_ali_fri_verify_degree_bounded(&out, 4, &mut vch, 8, TEST_LIMITS),
            Ok(())
        );
    }

    #[test]
    fn degree_bounded_verifier_refuses_a_proof_produced_for_another_bound() {
        let quotient = high_degree_poly(9);
        let points = vec![BabyBear::from_u64(31)];
        let mut pch = challenger();
        let out = deep_ali_fri_prove_degree_bounded(&quotient, &points, 16, 4, &mut pch, 8)
            .expect("produce");
        let mut vch = challenger();
        assert_eq!(
            deep_ali_fri_verify_degree_bounded(&out, 5, &mut vch, 8, TEST_LIMITS),
            Err(BoundError::DegreeBoundMismatch {
                claimed: 4,
                required: 5
            })
        );
    }

    #[test]
    fn degree_bounded_verifier_refuses_an_impossible_bound() {
        let quotient = high_degree_poly(9);
        let points = vec![BabyBear::from_u64(31)];
        for k in [0u32, 28] {
            let mut pch = challenger();
            assert_eq!(
                deep_ali_fri_prove_degree_bounded(&quotient, &points, 16, k, &mut pch, 8).err(),
                Some(BoundError::DegreeBound(k))
            );
        }
    }

    /// VACUOUS CLAIM, not a residual defect. A degree-100 quotient is accepted
    /// when the verifier's bound is 2^7 = 128 on a 128-point domain, because a
    /// claim of "degree < 128" over 128 points is true of every vector: there
    /// is nothing to enforce and the terminal layer is the whole domain
    /// (rounds = 0, terminal polynomial length = 128). The repair does not and
    /// should not reject this. What it does reject is a claim the committed
    /// data actually contradicts.
    /// RECORDED OBSERVATION (2026-12-19). Not a defect being repaired here, and
    /// not a proposed change.
    ///
    /// `VerificationContext::admit` requires `quotient_len <= 2^k`. A quotient
    /// vector of length `q` has degree at most `q - 1`, and the domain is its
    /// next power of two, so zero-padding adds no degree. Therefore every context
    /// that passes `admit` already implies `degree < 2^k` for any quotient it
    /// admits, and the terminal degree bound cannot bite on that path.
    ///
    /// The only non-vacuous case is `quotient_len > 2^k`, which admission refuses
    /// before the verifier is reached. So connecting the production route to the
    /// bounded verifier does not by itself make the degree claim meaningful; the
    /// admission rule is what determines whether it can be exercised at all.
    ///
    /// Consequence for condition D: still open. Closing it turns on the admission
    /// policy, which is owner-reserved.
    #[test]
    fn an_admitted_context_makes_the_degree_claim_vacuous() {
        // Non-vacuous shape is refused at admission, so it never reaches the
        // verifier: quotient_len 128 exceeds 2^4.
        let refused = VerificationContext {
            trace_height: 16,
            quotient_len: 128,
            log_degree_bound: 4,
        };
        assert!(
            refused.admit().is_err(),
            "quotient_len 128 > 2^4 must be refused at admission"
        );

        // An admitted shape always has quotient_len <= 2^k, hence degree < 2^k
        // for free: quotient_len 16 <= 2^4.
        let admitted = VerificationContext {
            trace_height: 16,
            quotient_len: 16,
            log_degree_bound: 4,
        };
        let domain = admitted
            .admit()
            .expect("quotient_len 16 <= 2^4 is admissible");
        assert_eq!(domain, 16);
        assert!(
            admitted.quotient_len - 1 < (1usize << admitted.log_degree_bound),
            "max possible quotient degree must already be below the bound"
        );
    }

    /// RECORDED OBSERVATION (2026-12-19), refining the vacuity note below.
    ///
    /// FRI's low-degree test needs redundancy: the evaluation domain must be
    /// larger than the degree bound, `blowup = domain_size / 2^k > 1`. With
    /// `blowup <= 1`, any codeword of length `domain_size` is already a polynomial
    /// of degree below `domain_size <= 2^k`, so the claim cannot be false and
    /// there is nothing to test.
    ///
    /// `VerificationContext::admit` requires `quotient_len <= 2^k`, and
    /// `domain_size == next_pow2(quotient_len)`, hence `domain_size <= 2^k` and
    /// `blowup <= 1` for every admitted context. The admission rule therefore
    /// pins exactly the regime in which the degree test is vacuous.
    ///
    /// The verifier is not at fault. Judged directly, it refuses degree 100 under
    /// a `degree < 16` claim, which is the blowup-8 case in
    /// `audit_bounded_degree_claim_is_enforced_across_degrees`. What removes the
    /// test's redundancy is the relationship among `quotient_len`, `domain_size`
    /// and the bound, not the verifier.
    ///
    /// Consequence for condition D: still open, and owner-reserved. No change is
    /// proposed here.
    #[test]
    fn an_admitted_context_forces_blowup_at_most_one() {
        for (quotient_len, k) in [(2usize, 1u32), (4, 2), (7, 3), (16, 4), (100, 7)] {
            let ctx = VerificationContext {
                trace_height: 128,
                quotient_len,
                log_degree_bound: k,
            };
            let domain = ctx.admit().expect("profile is admissible");
            let degree_bound = 1usize << k;
            assert!(
                domain <= degree_bound,
                "admit must imply domain_size <= 2^k for q={quotient_len} k={k}"
            );
            let blowup = domain / degree_bound;
            assert!(
                blowup <= 1,
                "an admitted context must not exceed blowup 1 (q={quotient_len} k={k} blowup={blowup})"
            );
        }

        // The non-vacuous contrast: blowup 8 needs `quotient_len > 2^k`, and
        // admission refuses that shape, so it never reaches the verifier.
        let non_vacuous = VerificationContext {
            trace_height: 128,
            quotient_len: 101,
            log_degree_bound: 4,
        };
        assert!(
            non_vacuous.admit().is_err(),
            "a blowup-8 profile is inadmissible under the current rule"
        );
    }

    /// The identity path cannot reach a non-vacuous blowup by choosing a profile.
    ///
    /// `verify_identity_bound` requires `domain_size == trace_height`, and the
    /// generic column leaves `quotient_len == trace_height - 1`, so
    /// `expected_domain_size()` returns `trace_height`. Admission then requires
    /// `quotient_len <= 2^k`, whose smallest solution for a power-of-two trace
    /// height is `2^k == trace_height`, giving blowup 1. Every larger k gives a
    /// smaller blowup, so no admissible profile on this path reaches blowup 2.
    ///
    /// This forecloses "just pick a smaller k" as a fix. A non-vacuous degree
    /// claim on the identity path needs the FRI codeword domain separated from
    /// the trace evaluation domain, because the two are currently one value and
    /// are being asked to be two different sizes.
    #[test]
    fn no_admissible_identity_profile_reaches_blowup_two() {
        for trace_height in [8usize, 16, 32, 64] {
            let quotient_len = trace_height - 1;
            let base_k = usize::BITS - quotient_len.leading_zeros();
            for k in base_k..=base_k + 3 {
                let ctx = VerificationContext {
                    trace_height,
                    quotient_len,
                    log_degree_bound: k,
                };
                let Ok(domain) = ctx.admit() else { continue };
                assert_eq!(
                    domain, trace_height,
                    "the identity path pins domain_size to trace_height"
                );
                let degree_bound = 1usize << k;
                let blowup = domain / degree_bound;
                assert!(
                    blowup <= 1,
                    "no admissible identity profile may reach blowup 2 \
                     (h={trace_height} k={k} blowup={blowup})"
                );
            }
        }
    }

    /// The codeword domain is the one that makes the degree claim refutable.
    ///
    /// For every profile admission accepts, the codeword domain must exceed the
    /// degree bound and do so by exactly the minimum factor. If this ever returns
    /// blowup 1 again, the DEEP-ALI degree test has silently gone back to being
    /// unable to fail, which is the defect this split exists to remove.
    #[test]
    fn the_codeword_domain_gives_blowup_two_for_every_admissible_profile() {
        for (quotient_len, k) in [(2usize, 1u32), (4, 2), (7, 3), (16, 4), (100, 7)] {
            let ctx = VerificationContext {
                trace_height: 128,
                quotient_len,
                log_degree_bound: k,
            };
            let trace_domain = ctx.admit().expect("profile is admissible");
            let degree_bound = 1usize << k;
            let codeword = ctx.codeword_domain_size().expect("codeword domain");
            let blowup = ctx.codeword_blowup().expect("blowup");

            assert_eq!(
                codeword,
                2 * degree_bound,
                "the codeword domain must be 2 * 2^k (q={quotient_len} k={k})"
            );
            assert!(
                codeword > degree_bound,
                "the codeword domain must exceed the degree bound or the test cannot fail \
                 (q={quotient_len} k={k})"
            );
            assert_eq!(
                blowup, 2,
                "codeword blowup must be 2 (q={quotient_len} k={k})"
            );
            assert_eq!(
                codeword % trace_domain,
                0,
                "the trace domain must divide the codeword domain (q={quotient_len} k={k})"
            );
        }
    }

    /// The two domains are named separately because, on a real profile, they
    /// differ. This is the split stated as an assertion rather than as prose.
    #[test]
    fn the_two_domains_are_named_separately_because_they_differ() {
        let ctx = VerificationContext {
            trace_height: 8,
            quotient_len: 7,
            log_degree_bound: 3,
        };
        assert_eq!(
            ctx.admit().expect("admissible"),
            8,
            "the trace domain stays at trace_height, which the identity check needs"
        );
        assert_eq!(
            ctx.codeword_domain_size().expect("codeword domain"),
            16,
            "the codeword domain is 2 * 2^k, which FRI needs"
        );
        assert_ne!(
            ctx.admit().expect("admissible"),
            ctx.codeword_domain_size().expect("codeword domain"),
            "if these are ever equal again, one value is doing two jobs"
        );
    }

    #[test]
    fn degree_bounded_route_still_accepts_a_quotient_above_the_stated_bound() {
        let quotient = high_degree_poly(100);
        let points = vec![BabyBear::from_u64(31)];
        let mut pch = challenger();
        let out = deep_ali_fri_prove_degree_bounded(&quotient, &points, 16, 7, &mut pch, 8)
            .expect("produce");
        let mut vch = challenger();
        let verdict = deep_ali_fri_verify_degree_bounded(&out, 7, &mut vch, 8, TEST_LIMITS);
        println!(
            "AUDIT bounded degree=100 bound=2^7 domain={} rounds={} verdict={:?}",
            out.domain_size,
            out.proof.roots.len() - 1,
            verdict
        );
        assert_eq!(
            verdict,
            Ok(()),
            "recorded limitation changed; update condition D"
        );
    }

    /// AUDIT (2026-12-18, solene), flipped 2026-12-19: quotients of degree
    /// 100, 300 and 1000 were all accepted under a claim of "degree < 16"
    /// (k = 4) because fold consistency holds for every genuine polynomial and
    /// the terminal layer was never degree-checked.
    ///
    /// With terminal degree binding in place, all three are refused. The
    /// degree-100 / k = 7 case that used to sit in this sweep is not a defect:
    /// at n = 128 a claim of "degree < 128" is vacuous, and it is recorded
    /// separately below.
    #[test]
    fn audit_bounded_degree_claim_is_enforced_across_degrees() {
        for deg in [100usize, 300, 1000] {
            let quotient = high_degree_poly(deg);
            let points = vec![BabyBear::from_u64(31)];
            let k = 4u32; // claim: degree < 16
            let mut pch = challenger();
            let out = deep_ali_fri_prove_degree_bounded(&quotient, &points, 16, k, &mut pch, 8)
                .unwrap_or_else(|e| panic!("prove deg={deg} k={k}: {e:?}"));
            let mut vch = challenger();
            assert_eq!(
                deep_ali_fri_verify_degree_bounded(&out, k, &mut vch, 8, TEST_LIMITS),
                Err(BoundError::FriRejected),
                "degree {deg} must be refused under a claim of degree < {}",
                1usize << k
            );
        }
    }

    /// Acceptance tests for C-DEG terminal-degree enforcement. These are
    /// active regression tests in the ordinary test suite: above-bound
    /// polynomials must reject, while the in-bound positive control must verify.
    #[test]
    fn c_deg_repair_rejects_above_bound_degrees() {
        for deg in [100usize, 300, 1000] {
            let quotient = high_degree_poly(deg);
            let points = vec![BabyBear::from_u64(31)];
            let k = 4u32; // claim: degree < 16
            let mut pch = challenger();
            let out = deep_ali_fri_prove_degree_bounded(&quotient, &points, 16, k, &mut pch, 8)
                .expect("produce");
            let mut vch = challenger();
            assert!(
                deep_ali_fri_verify_degree_bounded(&out, k, &mut vch, 8, TEST_LIMITS).is_err(),
                "C-DEG: degree {deg} must be refused under a claim of degree < {}",
                1u32 << k
            );
        }
    }

    /// Positive control for the C-DEG repair: an honest in-bound quotient must
    /// keep verifying, so a repair cannot pass by rejecting everything.
    #[test]
    fn c_deg_repair_keeps_the_in_bound_control() {
        let quotient = high_degree_poly(9); // degree 9 < 16
        let points = vec![BabyBear::from_u64(31)];
        let k = 4u32;
        let mut pch = challenger();
        let out = deep_ali_fri_prove_degree_bounded(&quotient, &points, 16, k, &mut pch, 8)
            .expect("produce");
        let mut vch = challenger();
        assert_eq!(
            deep_ali_fri_verify_degree_bounded(&out, k, &mut vch, 8, TEST_LIMITS),
            Ok(()),
            "positive control: an in-bound quotient must still verify"
        );
    }

    /// The plain route's degree claim is no longer vacuous.
    ///
    /// Before the domain split the codeword domain was `next_pow2(quotient_len)`,
    /// which admission keeps at or below `2^k`, so the FRI degree test could not
    /// fail and the claim was decorative. After the split the codeword domain
    /// exceeds the degree bound by the minimum factor, so the test has redundancy
    /// to work with and can actually reject.
    ///
    /// This asserts the deployed geometry, not a hypothetical one: it runs the
    /// same context and the same shape the `/verify/deep-ali` route uses.
    #[test]
    fn the_plain_route_codeword_domain_exceeds_its_degree_bound() {
        let ctx = test_context();
        let quotient = high_degree_poly(3); // degree 3 < 4 == 2^2
        let points = vec![BabyBear::from_u64(31)];
        let mut pch = challenger();
        let out = deep_ali_fri_prove_degree_bounded(
            &quotient,
            &points,
            ctx.trace_height,
            ctx.log_degree_bound,
            &mut pch,
            4,
        )
        .expect("produce");

        let degree_bound = 1usize << ctx.log_degree_bound;
        assert!(
            out.domain_size > degree_bound,
            "codeword domain {} must exceed the degree bound {} or the claim is vacuous",
            out.domain_size,
            degree_bound
        );
        assert_eq!(
            out.domain_size / degree_bound,
            2,
            "the codeword domain must give blowup 2"
        );

        // Positive control: the honest proof in this geometry still verifies, so
        // the extra domain is not being bought by rejecting everything.
        let mut vch = challenger();
        assert_eq!(
            deep_ali_fri_verify_degree_bounded(
                &out,
                ctx.log_degree_bound,
                &mut vch,
                4,
                TEST_LIMITS
            ),
            Ok(()),
            "the honest proof must still verify in the split geometry"
        );
    }
}
