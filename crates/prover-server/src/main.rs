pub mod deep_ali;
pub mod deep_ali_fri;
pub mod deep_ali_identity;
pub mod deep_ali_identity_wire;
pub mod deep_ali_trace;
pub mod deep_ali_wire;
pub mod edia;
pub mod owsl_bridge;
use axum::{
    extract::{Json, State},
    http::StatusCode,
    response::IntoResponse,
    routing::post,
    Router,
};
use owsl_bridge::owsl_permits_verification;
use p3_baby_bear::BabyBear;
use std::net::SocketAddr;
use std::num::NonZeroUsize;
use std::sync::Arc;
use tokio::sync::Semaphore;

use axum::extract::DefaultBodyLimit;
use deep_ali_wire::{VerifyVerdict, WireBoundedProof};
use oracle_layer::folded::FoldedOracleBuilder;
use oracle_layer::oracle::MleOracle;
use p3_baby_bear::Poseidon2BabyBear;
use p3_challenger::{CanObserve, CanSample, DuplexChallenger};
use p3_field::PrimeCharacteristicRing;
use p3_field::PrimeField64;
use serde::{Deserialize, Serialize};
use tscp_protocol::proof_envelope::ProofEnvelope;

type F = BabyBear;

type Perm = Poseidon2BabyBear<16>;
type Challenger = DuplexChallenger<F, Perm, 16, 8>;

/// Parse a required, strictly positive `usize` from a raw configuration string.
///
/// Split out from the environment read so the zero case is testable without
/// mutating process environment. `usize::from_str` accepts `0`, so a plain
/// `parse::<usize>()` would let a zero ceiling through while the error message
/// claimed otherwise: `max_request_bytes = 0` would disable the body guard
/// entirely, and a zero resource ceiling would reject every request.
fn parse_positive_usize(var: &str, raw: &str) -> Result<usize, String> {
    let parsed = raw
        .parse::<usize>()
        .map_err(|_| format!("{var} must be a positive usize, got {raw:?}"))?;
    NonZeroUsize::new(parsed)
        .map(NonZeroUsize::get)
        .ok_or_else(|| format!("{var} must be greater than zero"))
}

/// Read a required, strictly positive `usize` from the environment.
///
/// No implicit default: startup fails closed if the variable is absent.
fn required_positive_usize(var: &str) -> usize {
    let raw =
        std::env::var(var).unwrap_or_else(|_| panic!("{var} must be set by the verifier operator"));
    parse_positive_usize(var, &raw).unwrap_or_else(|e| panic!("{e}"))
}

/// Parse the operator-owned maximum FRI query count. The candidate transcript
/// profile encodes the count as one BabyBear element, so the ceiling must be
/// below the field order. This is a resource ceiling, not a distinct-query
/// requirement: query indices remain sampled independently with replacement.
fn parse_fri_query_limit(raw: &str) -> Result<NonZeroUsize, String> {
    let limit = parse_positive_usize("TSCP_MAX_FRI_QUERIES", raw)?;
    let encoded = u64::try_from(limit)
        .map_err(|_| "TSCP_MAX_FRI_QUERIES does not fit u64".to_string())?;
    if encoded >= BabyBear::ORDER_U64 {
        return Err(format!(
            "TSCP_MAX_FRI_QUERIES must be below the BabyBear field order ({})",
            BabyBear::ORDER_U64
        ));
    }
    Ok(NonZeroUsize::new(limit).expect("parse_positive_usize rejects zero"))
}

/// Parse the verifier-owned FRI query count against the operator's practical
/// resource ceiling and the transcript's field-encoding ceiling.
fn parse_fri_query_count(
    raw: &str,
    max_queries: NonZeroUsize,
) -> Result<NonZeroUsize, String> {
    let count = parse_positive_usize("TSCP_DEEP_ALI_FRI_QUERIES", raw)?;
    let encoded = u64::try_from(count)
        .map_err(|_| "TSCP_DEEP_ALI_FRI_QUERIES does not fit u64".to_string())?;
    if encoded >= BabyBear::ORDER_U64 {
        return Err(format!(
            "TSCP_DEEP_ALI_FRI_QUERIES must be below the BabyBear field order ({}) because the transcript profile encodes it as one field element; this is not a distinct-query requirement",
            BabyBear::ORDER_U64
        ));
    }
    if count > max_queries.get() {
        return Err(format!(
            "TSCP_DEEP_ALI_FRI_QUERIES ({count}) must not exceed TSCP_MAX_FRI_QUERIES ({})",
            max_queries.get()
        ));
    }
    Ok(NonZeroUsize::new(count).expect("parse_positive_usize rejects zero"))
}

/// Parse the verifier-owned identity column list. The order is protocol-significant
/// because columns are absorbed into the Fiat-Shamir transcript in that order.
fn parse_required_identity_columns(raw: &str, max_trace_width: usize) -> Result<Vec<u32>, String> {
    let mut columns = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (position, part) in raw.split(',').enumerate() {
        let token = part.trim();
        if token.is_empty() {
            return Err(format!(
                "TSCP_REQUIRED_IDENTITY_COLUMNS contains an empty entry at position {position}"
            ));
        }
        let column = token
            .parse::<u32>()
            .map_err(|_| format!("TSCP_REQUIRED_IDENTITY_COLUMNS entry {token:?} is not a u32"))?;
        let index = usize::try_from(column)
            .map_err(|_| format!("identity column {column} does not fit usize"))?;
        if index >= max_trace_width {
            return Err(format!(
                "identity column {column} is outside TSCP_MAX_TRACE_WIDTH={max_trace_width}"
            ));
        }
        if !seen.insert(column) {
            return Err(format!(
                "TSCP_REQUIRED_IDENTITY_COLUMNS contains duplicate column {column}"
            ));
        }
        columns.push(column);
    }
    if columns.is_empty() {
        return Err("TSCP_REQUIRED_IDENTITY_COLUMNS must not be empty".to_string());
    }
    Ok(columns)
}

/// Acquire verification capacity before the route's `Json` extractor runs.
///
/// The permit remains held while the request is deserialized and verified.
/// Keeping this at the route boundary prevents saturated services from
/// allocating parsed proof vectors before rejecting excess work.
async fn verification_admission(
    State(state): State<AppState>,
    request: axum::http::Request<axum::body::Body>,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let _verification_permit = match state.verification_permits.clone().try_acquire_owned() {
        Ok(permit) => permit,
        Err(_) => {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(VerifyVerdict::Wire {
                    error: "verification capacity is currently exhausted".to_string(),
                }),
            )
                .into_response();
        }
    };

    next.run(request).await
}

/// Build the HTTP surface.
///
/// `max_request_bytes` is a verifier-owned resource policy applied at the
/// router layer. It has to be here rather than inside `decode`: axum's `Json`
/// extractor deserializes the body before any handler runs, so by the time
/// `decode` is called the request vectors are already allocated. Decoder
/// ordering cannot protect an allocation that happened earlier.
fn build_router(state: AppState, max_request_bytes: usize) -> Router {
    Router::new()
        .route("/prove/sumcheck", post(prove_handler))
        .route(
            "/verify/deep-ali",
            post(verify_deep_ali_handler).route_layer(axum::middleware::from_fn_with_state(
                state.clone(),
                verification_admission,
            )),
        )
        .route(
            "/verify/deep-ali/full",
            post(verify_deep_ali_full_handler).route_layer(axum::middleware::from_fn_with_state(
                state.clone(),
                verification_admission,
            )),
        )
        .layer(DefaultBodyLimit::max(max_request_bytes))
        .with_state(state)
}

#[derive(Clone)]
struct AppState {
    proving_permits: Arc<Semaphore>,
    /// Non-blocking admission ceiling for concurrent DEEP-ALI verification requests.
    verification_permits: Arc<Semaphore>,
    pub edia_agent: std::sync::Arc<tokio::sync::Mutex<edia::EdiaAgent>>,
    /// Issue #47 injection point: when Some, prove_handler gates OWSL on
    /// this status file instead of the process-global default path.
    /// Production wires None; tests own a unique file.
    owsl_status_path: Option<String>,
    /// Operator-owned FRI query count for both DEEP-ALI verification routes.
    deep_ali_fri_queries: NonZeroUsize,
    /// Operator-owned resource admission policy for both verification routes.
    /// No implicit default: startup fails closed if the values are absent.
    verifier_limits: deep_ali_fri::VerifierLimits,
    /// Verifier-owned protocol context. Proof-declared metadata is checked
    /// against this, never trusted as the source of truth.
    verification_context: deep_ali_fri::VerificationContext,
    /// Exact operator-owned identity columns, in transcript order.
    required_identity_columns: Vec<u32>,
    /// Operator-owned upper bound on the width of an admitted identity trace.
    max_trace_width: u64,
}

#[derive(Deserialize)]
struct ProofRequest {
    job_id: String,
    col0: Vec<u32>,
    col1: Vec<u32>,
    alpha: u32,
}

#[derive(Serialize, Deserialize, Clone)]
struct SumcheckProof {
    /// The prover's claim: the total sum of the folded oracle over the
    /// full Boolean hypercube. This is what sumcheck proves, round by
    /// round, without the verifier ever summing the oracle directly.
    claimed_sum: F,
    /// One (g(0), g(1)) pair per variable, in order.
    rounds: Vec<(F, F)>,
}

#[derive(Serialize)]
struct SealedProofResponse {
    job_id: String,
    envelope: ProofEnvelope,
    status: String,
}
#[tokio::main]
async fn main() {
    tracing_subscriber::fmt::init();
    let dft = p3_dft::Radix2DitParallel::<F>::default();
    let input_mmcs = batch_merkle::new_batch_merkle();
    let fri_mmcs = batch_merkle::new_batch_merkle();
    let fri_params = p3_fri::FriParameters {
        log_blowup: 1,
        log_final_poly_len: 0,
        max_log_arity: 1,
        num_queries: 32,
        commit_proof_of_work_bits: 0,
        query_proof_of_work_bits: 0,
        mmcs: fri_mmcs,
    };
    let pcs = commitment::new_tscp_pcs(
        dft,
        input_mmcs,
        batch_merkle::new_batch_merkle(),
        fri_params,
    );
    let _ = &pcs; // PCS constructed for future opening/commitment phase; not yet used by prove_handler.

    // No implicit or proof-selected query count or resource ceiling:
    // deployment supplies both values, and startup fails closed if the count
    // exceeds the operator-owned ceiling or the transcript encoding limit.
    let raw_max_fri_queries = std::env::var("TSCP_MAX_FRI_QUERIES")
        .expect("TSCP_MAX_FRI_QUERIES must be set by the verifier operator");
    let max_fri_queries =
        parse_fri_query_limit(&raw_max_fri_queries).unwrap_or_else(|e| panic!("{e}"));
    let raw_deep_ali_fri_queries = std::env::var("TSCP_DEEP_ALI_FRI_QUERIES")
        .expect("TSCP_DEEP_ALI_FRI_QUERIES must be set by the verifier operator");
    let deep_ali_fri_queries = parse_fri_query_count(&raw_deep_ali_fri_queries, max_fri_queries)
        .unwrap_or_else(|e| panic!("{e}"));

    // Resource admission policy. Same discipline as the query count: the
    // mechanism is implemented, the values are the operator's, and startup
    // fails closed rather than inventing a default. These gate allocation, so a
    // proof-declared domain size cannot request an arbitrary allocation.
    let max_domain_size = required_positive_usize("TSCP_MAX_DOMAIN_SIZE");
    let max_terminal_layer = required_positive_usize("TSCP_MAX_TERMINAL_LAYER");
    let verifier_limits = deep_ali_fri::VerifierLimits {
        max_domain_size,
        max_terminal_layer,
    };
    // A zero ceiling is rejected by the parser, and a terminal ceiling above the
    // domain ceiling is rejected here: it would be unreachable policy.
    verifier_limits
        .admit()
        .unwrap_or_else(|e| panic!("verifier resource policy is inadmissible: {e}"));
    // Trusted verification context. Like the FRI query count these are
    // verifier-owned protocol values: no implicit default, fail closed if
    // absent or inadmissible. The proof may declare the same quantities, but
    // they are claims checked against this context.
    let trace_height = std::env::var("TSCP_TRACE_HEIGHT")
        .expect("TSCP_TRACE_HEIGHT must be set by the verifier operator")
        .parse::<usize>()
        .expect("TSCP_TRACE_HEIGHT must be a positive usize");
    let quotient_len = std::env::var("TSCP_QUOTIENT_LEN")
        .expect("TSCP_QUOTIENT_LEN must be set by the verifier operator")
        .parse::<usize>()
        .expect("TSCP_QUOTIENT_LEN must be a positive usize");
    let log_degree_bound = std::env::var("TSCP_LOG_DEGREE_BOUND")
        .expect("TSCP_LOG_DEGREE_BOUND must be set by the verifier operator")
        .parse::<u32>()
        .expect("TSCP_LOG_DEGREE_BOUND must be a u32");
    let verification_context = deep_ali_fri::VerificationContext {
        trace_height,
        quotient_len,
        log_degree_bound,
    };
    verification_context.admit().expect(
        "TSCP_TRACE_HEIGHT / TSCP_QUOTIENT_LEN / TSCP_LOG_DEGREE_BOUND must admit an exact degree bound",
    );

    let max_trace_width = required_positive_usize("TSCP_MAX_TRACE_WIDTH");
    let required_columns_raw = std::env::var("TSCP_REQUIRED_IDENTITY_COLUMNS")
        .expect("TSCP_REQUIRED_IDENTITY_COLUMNS must be set by the verifier operator");
    let required_identity_columns =
        parse_required_identity_columns(&required_columns_raw, max_trace_width)
            .unwrap_or_else(|e| panic!("{e}"));
    let max_trace_width =
        u64::try_from(max_trace_width).expect("TSCP_MAX_TRACE_WIDTH must fit u64");
    let max_concurrent_verifications = required_positive_usize("TSCP_MAX_CONCURRENT_VERIFICATIONS");

    let state = AppState {
        proving_permits: Arc::new(Semaphore::new(4)), // max 4 concurrent proofs; tune as needed
        verification_permits: Arc::new(Semaphore::new(max_concurrent_verifications)),
        edia_agent: std::sync::Arc::new(tokio::sync::Mutex::new(edia::EdiaAgent::new(16))),
        owsl_status_path: None,
        deep_ali_fri_queries,
        verifier_limits,
        verification_context,
        required_identity_columns,
        max_trace_width,
    };
    let max_request_bytes = required_positive_usize("TSCP_MAX_REQUEST_BYTES");
    let app = build_router(state, max_request_bytes);
    let addr = SocketAddr::from(([127, 0, 0, 1], 3030));
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .expect("Failed to bind");
    println!("TSCP Prover Server listening on {}", addr);
    axum::serve(listener, app).await.expect("Server failed");
}

/// `POST /verify/deep-ali` — verify a bound DEEP-ALI to FRI proof.
///
/// The route exists because the DEEP point membership obligation and the
/// transcript binding are only meaningful if a *verifier* can be reached that
/// enforces them; before this route the only verifier in the binary was the
/// self-check inside `prove_handler`.
///
/// Status codes separate two different facts: `400` means the payload was
/// malformed and nothing was verified, `422` means it was well formed and the
/// proof was rejected. A caller must not conflate them, and neither does this
/// handler.
///
/// Not gated on OWSL: that gate exists to stop the prover producing proofs
/// over corrupted telemetry. Verification consumes no telemetry and must
/// remain available precisely when the prover is halted, otherwise a halt
/// would also blind the check on work already produced.
async fn verify_deep_ali_handler(
    State(state): State<AppState>,
    Json(req): Json<WireBoundedProof>,
) -> impl IntoResponse {
    // The degree bound is read from verifier-owned context, never from the
    // request. `decode_bounded` uses it to derive the terminal shape the proof
    // must match, and the verifier uses it again to judge the degree claim, so a
    // proof cannot select, raise or negotiate the bound it is held to.
    let log_degree_bound = state.verification_context.log_degree_bound;
    let (out, num_queries) = match req.decode_bounded(
        state.deep_ali_fri_queries,
        state.verifier_limits,
        log_degree_bound,
    ) {
        Ok(v) => v,
        Err(e) => {
            return (StatusCode::BAD_REQUEST, Json(VerifyVerdict::from_wire(e))).into_response();
        }
    };
    if let Err(e) = state.verification_context.bind_codeword(
        out.trace_height,
        out.quotient_len,
        out.domain_size,
    ) {
        return (
            StatusCode::BAD_REQUEST,
            Json(VerifyVerdict::Wire {
                error: e.to_string(),
            }),
        )
            .into_response();
    }
    let mut challenger =
        oracle_layer::fri_protocol::Challenger::new(p3_baby_bear::default_babybear_poseidon2_16());
    match deep_ali_fri::deep_ali_fri_verify_degree_bounded(
        &out,
        log_degree_bound,
        &mut challenger,
        num_queries,
        state.verifier_limits,
    ) {
        Ok(()) => (StatusCode::OK, Json(VerifyVerdict::Ok { num_queries })).into_response(),
        Err(e) => (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(VerifyVerdict::from_bound(e)),
        )
            .into_response(),
    }
}

/// `POST /verify/deep-ali/full` — the fully bound path: DEEP membership, the
/// trace commitment, authenticated trace openings, and the DEEP-ALI identity,
/// all under one Fiat-Shamir stream.
///
/// The status-code contract is the same as the bound route and for the same
/// reason: `400` is a malformed payload (nothing verified), `422` is a
/// well-formed payload whose proof was rejected.
async fn verify_deep_ali_full_handler(
    State(state): State<AppState>,
    Json(req): Json<deep_ali_identity_wire::WireIdentityDegreeBound>,
) -> impl IntoResponse {
    // The route-level verification_admission middleware owns the permit
    // across JSON extraction and this handler. Do not acquire a second permit
    // here: that would halve effective capacity and reject all work at capacity 1.
    // These are protocol policy, not prover-selected metadata. Check them before
    // the decoder allocates trace rows or accepts a prover-selected column set.
    if req.trace_width == 0 || req.trace_width > state.max_trace_width {
        return (
            StatusCode::BAD_REQUEST,
            Json(VerifyVerdict::Wire {
                error: format!(
                    "trace width {} is outside verifier policy 1..={}",
                    req.trace_width, state.max_trace_width
                ),
            }),
        )
            .into_response();
    }
    if req.columns != state.required_identity_columns {
        return (
            StatusCode::BAD_REQUEST,
            Json(VerifyVerdict::Wire {
                error: "identity columns differ from verifier-required ordered column set"
                    .to_string(),
            }),
        )
            .into_response();
    }
    if state
        .required_identity_columns
        .iter()
        .any(|column| u64::from(*column) >= req.trace_width)
    {
        return (
            StatusCode::BAD_REQUEST,
            Json(VerifyVerdict::Wire {
                error: "a verifier-required identity column is outside the proof trace width"
                    .to_string(),
            }),
        )
            .into_response();
    }
    let required_deep_queries = state.required_identity_columns.len();
    if req.base.deep_points.len() != required_deep_queries
        || req.deep_evals.len() != required_deep_queries
    {
        return (
            StatusCode::BAD_REQUEST,
            Json(VerifyVerdict::Wire {
                error: format!(
                    "identity query arrays must each contain {required_deep_queries} entries"
                ),
            }),
        )
            .into_response();
    }
    let log_degree_bound = state.verification_context.log_degree_bound;
    // Wire dimensions are u64; convert with checks before the decoder can
    // materialise a domain or proof-side evaluation vectors.
    let (trace_height, quotient_len, domain_size) = match (
        usize::try_from(req.base.trace_height),
        usize::try_from(req.base.quotient_len),
        usize::try_from(req.base.domain_size),
    ) {
        (Ok(height), Ok(quotient), Ok(domain)) => (height, quotient, domain),
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                Json(VerifyVerdict::Wire {
                    error: "identity shape dimensions exceed platform usize".to_owned(),
                }),
            )
                .into_response()
        }
    };
    // Admit the trusted identity shape before the decoder allocates its
    // canonical codeword domain or proof-side evaluation vectors.
    if let Err(e) =
        state
            .verification_context
            .bind_identity_codeword(trace_height, quotient_len, domain_size)
    {
        return (
            StatusCode::BAD_REQUEST,
            Json(VerifyVerdict::Wire {
                error: e.to_string(),
            }),
        )
            .into_response();
    }
    let (out, num_queries) = match req.decode(
        state.deep_ali_fri_queries,
        log_degree_bound,
        state.verifier_limits,
    ) {
        Ok(v) => v,
        Err(e) => {
            return (StatusCode::BAD_REQUEST, Json(VerifyVerdict::from_wire(e))).into_response()
        }
    };
    let mut challenger =
        oracle_layer::fri_protocol::Challenger::new(p3_baby_bear::default_babybear_poseidon2_16());
    match deep_ali_identity::verify_identity_degree_bounded(
        &out,
        log_degree_bound,
        &mut challenger,
        num_queries,
        state.verifier_limits,
    ) {
        Ok(()) => (StatusCode::OK, Json(VerifyVerdict::Ok { num_queries })).into_response(),
        Err(e) => (
            StatusCode::UNPROCESSABLE_ENTITY,
            Json(VerifyVerdict::from_identity(e)),
        )
            .into_response(),
    }
}

fn prover_round(oracle: &impl MleOracle<F>, prefix: &[F]) -> [F; 2] {
    let n_vars = oracle.n_vars();
    let remaining = n_vars - prefix.len() - 1;
    let half = 1usize << remaining;

    let sum_bit = |bit: F| -> F {
        (0..half)
            .map(|i| {
                let mut pt = prefix.to_vec();
                pt.push(bit);
                for b in 0..remaining {
                    pt.push(if (i >> b) & 1 == 1 { F::ONE } else { F::ZERO });
                }
                oracle.eval(&pt)
            })
            .fold(F::ZERO, |a, b| a + b)
    };
    [sum_bit(F::ZERO), sum_bit(F::ONE)]
}

/// Verifies a sumcheck proof's round-to-round consistency: that each
/// round's g(0) + g(1) equals the running claim from the previous
/// round (or the prover's initial claimed_sum, for round 0), and that
/// the challenge in each round is re-derived from a transcript seeded
/// identically to the prover's.
///
/// Full soundness: verifies round-to-round consistency AND checks the
/// final running claim against the actual MLE oracle eval at the full
/// challenge vector. Closed in commit 6212db90 -- a malicious prover
/// cannot lie on the last round.
fn sumcheck_verify(
    proof: &SumcheckProof,
    challenger: &mut Challenger,
    oracle: &impl oracle_layer::oracle::MleOracle<F>,
) -> bool {
    let mut running_claim = proof.claimed_sum;
    let mut challenges: Vec<F> = Vec::with_capacity(proof.rounds.len());

    for &(g0, g1) in &proof.rounds {
        if g0 + g1 != running_claim {
            return false;
        }

        challenger.observe(g0);
        challenger.observe(g1);
        let r: F = challenger.sample();

        running_claim = g0 + r * (g1 - g0);
        challenges.push(r);
    }

    // Final binding check: the last running claim must equal the oracle
    // evaluated at the full challenge vector. This closes the soundness
    // gap — a malicious prover can no longer lie on the last round.
    let oracle_eval = oracle.eval(&challenges);
    running_claim == oracle_eval
}

async fn prove_handler(
    State(state): State<AppState>,
    Json(req): Json<ProofRequest>,
) -> impl IntoResponse {
    let _permit = match state.proving_permits.try_acquire() {
        Ok(p) => p,
        Err(_) => {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(serde_json::json!({ "error": "prover at capacity, retry later" })),
            )
                .into_response();
        }
    };

    // Phase 1 admission accounting: semaphore is the authority.
    let _edia_guard = edia::EdiaGuard::acquire(&state.edia_agent).await;
    let pending = state
        .edia_agent
        .lock()
        .await
        .pending_requests
        .load(std::sync::atomic::Ordering::Acquire);
    tracing::debug!(pending, "admission inflight");

    // Issue #47: gate on the injected status path when the app state
    // carries one; the process-global default applies otherwise.
    let owsl_permits = match &state.owsl_status_path {
        Some(p) => owsl_bridge::owsl_permits_verification_at_path(p),
        None => owsl_permits_verification(),
    };
    if !owsl_permits {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({ "error": "OWSL entropy gate denied verification" })),
        )
            .into_response();
    }

    // ARCHER Finding 7 & 8: Input validation — reject non-power-of-2 lengths
    // and mismatched column sizes before any processing.
    // Without this, ilog2 silently truncates non-power-of-2 inputs and
    // mismatched lengths cause an index-out-of-bounds panic in
    // FoldedOracleBuilder::build().
    if req.col0.is_empty() || req.col1.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "columns must not be empty" })),
        )
            .into_response();
    }
    if req.col0.len() != req.col1.len() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "error": format!(
                    "column length mismatch: col0 has {} elements, col1 has {}",
                    req.col0.len(), req.col1.len()
                )
            })),
        )
            .into_response();
    }
    if !req.col0.len().is_power_of_two() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "error": format!(
                    "column length must be a power of 2, got {}",
                    req.col0.len()
                )
            })),
        )
            .into_response();
    }

    let n_vars = req.col0.len().ilog2() as usize;
    let col0: Vec<F> = req.col0.iter().map(|&v| F::from_u32(v)).collect();
    let col1: Vec<F> = req.col1.iter().map(|&v| F::from_u32(v)).collect();
    let alpha = F::from_u32(req.alpha);

    let mut challenger = {
        use p3_baby_bear::default_babybear_poseidon2_16;
        Challenger::new(default_babybear_poseidon2_16())
    };
    // Independent transcript, seeded identically, used to self-check the
    // proof this handler is about to build before it ever leaves the server.
    let mut verifier_challenger = {
        use p3_baby_bear::default_babybear_poseidon2_16;
        Challenger::new(default_babybear_poseidon2_16())
    };
    for &v in &col0 {
        challenger.observe(v);
        verifier_challenger.observe(v);
    }
    for &v in &col1 {
        challenger.observe(v);
        verifier_challenger.observe(v);
    }

    let folded = FoldedOracleBuilder::new(vec![col0, col1], n_vars)
        .absorb_challenge(alpha)
        .build();

    let claimed_sum: F = (0..(1usize << n_vars))
        .map(|idx| {
            let point: Vec<F> = (0..n_vars)
                .map(|b| if (idx >> b) & 1 == 1 { F::ONE } else { F::ZERO })
                .collect();
            folded.eval(&point)
        })
        .fold(F::ZERO, |a, b| a + b);

    let mut prefix: Vec<F> = Vec::new();
    let mut rounds = Vec::with_capacity(n_vars);

    for _ in 0..n_vars {
        let [g0, g1] = prover_round(&folded, &prefix);

        challenger.observe(g0);
        challenger.observe(g1);
        let r: F = challenger.sample();

        rounds.push((g0, g1));
        prefix.push(r);
    }

    let proof = SumcheckProof {
        claimed_sum,
        rounds,
    };

    // Soundness self-check: verify the proof we just built before shipping
    // it. Catches prover-side bugs (bad oracle folding, transcript
    // mismatches, etc.) before a client ever sees a broken proof.
    if !sumcheck_verify(&proof, &mut verifier_challenger, &folded) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({
                "error": "prover self-check failed: generated proof did not verify"
            })),
        )
            .into_response();
    }

    let payload = match serde_json::to_vec(&proof) {
        Ok(bytes) => bytes,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response();
        }
    };

    let claim_u64: u64 = claimed_sum.as_canonical_u64();
    let envelope = ProofEnvelope::seal_061(claim_u64, payload);

    (
        StatusCode::OK,
        Json(SealedProofResponse {
            job_id: req.job_id,
            envelope,
            status: "success".to_string(),
        }),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use p3_baby_bear::default_babybear_poseidon2_16;
    use sha2::Digest;

    fn fresh_challenger() -> Challenger {
        Challenger::new(default_babybear_poseidon2_16())
    }

    /// Runs the real prover logic in-process (without going through
    /// axum/HTTP) over the given columns, returning the SumcheckProof.
    fn run_prover(col0: Vec<u32>, col1: Vec<u32>, alpha: u32) -> SumcheckProof {
        let n_vars = col0.len().ilog2() as usize;
        let col0: Vec<F> = col0.iter().map(|&v| F::from_u32(v)).collect();
        let col1: Vec<F> = col1.iter().map(|&v| F::from_u32(v)).collect();
        let alpha = F::from_u32(alpha);

        let mut challenger = fresh_challenger();
        for &v in &col0 {
            challenger.observe(v);
        }
        for &v in &col1 {
            challenger.observe(v);
        }

        let folded = FoldedOracleBuilder::new(vec![col0, col1], n_vars)
            .absorb_challenge(alpha)
            .build();

        let claimed_sum: F = (0..(1usize << n_vars))
            .map(|idx| {
                let point: Vec<F> = (0..n_vars)
                    .map(|b| if (idx >> b) & 1 == 1 { F::ONE } else { F::ZERO })
                    .collect();
                folded.eval(&point)
            })
            .fold(F::ZERO, |a, b| a + b);

        let mut prefix: Vec<F> = Vec::new();
        let mut rounds = Vec::with_capacity(n_vars);
        for _ in 0..n_vars {
            let [g0, g1] = prover_round(&folded, &prefix);
            challenger.observe(g0);
            challenger.observe(g1);
            let r: F = challenger.sample();
            rounds.push((g0, g1));
            prefix.push(r);
        }

        SumcheckProof {
            claimed_sum,
            rounds,
        }
    }

    fn make_oracle(
        col0: Vec<u32>,
        col1: Vec<u32>,
        alpha: u32,
    ) -> oracle_layer::folded::FoldedOracle<F> {
        let n_vars = col0.len().ilog2() as usize;
        let col0: Vec<F> = col0.iter().map(|&v| F::from_u32(v)).collect();
        let col1: Vec<F> = col1.iter().map(|&v| F::from_u32(v)).collect();
        oracle_layer::folded::FoldedOracleBuilder::new(vec![col0, col1], n_vars)
            .absorb_challenge(F::from_u32(alpha))
            .build()
    }

    #[tokio::test]
    async fn prove_handler_self_check_passes_on_honest_input() {
        // Exercises the full handler, including the sumcheck_verify
        // self-check wired in before the response is built. A healthy
        // prover must produce a proof that passes its own self-check.
        //
        // Issue #47 injection point: the handler gates on the
        // AppState's owsl_status_path when one is set, so this suite
        // owns a unique temp status file instead of writing (and
        // restoring/removing) the process-global default path.
        let owsl_path = format!(
            "{}/tscp_owsl_selfcheck_{}.json",
            std::env::temp_dir().display(),
            std::process::id()
        );
        // Compute content_hash matching OWSLStatus::verify_content_hash()
        // (ARCHER Finding 6: the bridge now verifies the recomputed hash, so
        // the fixture must carry a valid one, like create_test_status_json).
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs_f64();
        let hash_input = format!("{}|SAFE|COMMIT|0|0|128||0|0|0", ts);
        let content_hash = format!("{:x}", sha2::Sha256::digest(hash_input.as_bytes()));
        let safe_json = format!(
            r#"{{"timestamp": {},"status": "SAFE","action": "COMMIT","round": 0,"bits_consumed": 0,"bits_remaining": 128,"anomalies": [],"frame_count": 0,"window_start": 0.0,"window_end": 0.0,"checksum_valid": true,"content_hash": "{}"}}"#,
            ts, content_hash
        );
        owsl_bridge::publish_status_atomic(&owsl_path, &safe_json)
            .expect("publish OWSL SAFE status");

        let state = AppState {
            proving_permits: Arc::new(Semaphore::new(4)),
            verification_permits: Arc::new(Semaphore::new(4)),
            edia_agent: std::sync::Arc::new(tokio::sync::Mutex::new(edia::EdiaAgent::new(16))),
            owsl_status_path: Some(owsl_path),
            deep_ali_fri_queries: NonZeroUsize::new(4).unwrap(),
            verifier_limits: deep_ali_fri::TEST_LIMITS,
            verification_context: deep_ali_fri::test_context(),
            required_identity_columns: vec![0, 1],
            max_trace_width: 16,
        };

        let req = ProofRequest {
            job_id: "test-job-1".to_string(),
            col0: vec![1, 2, 3, 4],
            col1: vec![5, 6, 7, 8],
            alpha: 3,
        };

        let response = prove_handler(State(state), Json(req)).await.into_response();

        let status = response.status();

        assert_eq!(
            status,
            StatusCode::OK,
            "a healthy prover's proof must pass its own self-check and return 200"
        );
    }

    #[test]
    fn honest_proof_verifies() {
        let proof = run_prover(vec![1, 2, 3, 4], vec![5, 6, 7, 8], 3);
        let oracle = make_oracle(vec![1, 2, 3, 4], vec![5, 6, 7, 8], 3);
        let mut verifier_challenger = fresh_challenger();
        for &v in &[
            F::from_u32(1),
            F::from_u32(2),
            F::from_u32(3),
            F::from_u32(4),
        ] {
            verifier_challenger.observe(v);
        }
        for &v in &[
            F::from_u32(5),
            F::from_u32(6),
            F::from_u32(7),
            F::from_u32(8),
        ] {
            verifier_challenger.observe(v);
        }
        assert!(
            sumcheck_verify(&proof, &mut verifier_challenger, &oracle),
            "an honestly generated sumcheck proof must verify against a freshly-seeded transcript"
        );
    }

    #[test]
    fn tampered_round_message_fails_verification() {
        let mut proof = run_prover(vec![1, 2, 3, 4], vec![5, 6, 7, 8], 3);
        proof.rounds[0].0 += F::ONE;

        let mut verifier_challenger = fresh_challenger();
        for &v in &[
            F::from_u32(1),
            F::from_u32(2),
            F::from_u32(3),
            F::from_u32(4),
        ] {
            verifier_challenger.observe(v);
        }
        for &v in &[
            F::from_u32(5),
            F::from_u32(6),
            F::from_u32(7),
            F::from_u32(8),
        ] {
            verifier_challenger.observe(v);
        }
        let oracle = make_oracle(vec![1, 2, 3, 4], vec![5, 6, 7, 8], 3);
        assert!(
            !sumcheck_verify(&proof, &mut verifier_challenger, &oracle),
            "a tampered round message must break the g(0)+g(1) == running_claim invariant and fail"
        );
    }

    #[test]
    fn wrong_claimed_sum_fails_verification() {
        let mut proof = run_prover(vec![1, 2, 3, 4], vec![5, 6, 7, 8], 3);
        proof.claimed_sum += F::ONE;

        let mut verifier_challenger = fresh_challenger();
        for &v in &[
            F::from_u32(1),
            F::from_u32(2),
            F::from_u32(3),
            F::from_u32(4),
        ] {
            verifier_challenger.observe(v);
        }
        for &v in &[
            F::from_u32(5),
            F::from_u32(6),
            F::from_u32(7),
            F::from_u32(8),
        ] {
            verifier_challenger.observe(v);
        }
        let oracle = make_oracle(vec![1, 2, 3, 4], vec![5, 6, 7, 8], 3);
        assert!(
            !sumcheck_verify(&proof, &mut verifier_challenger, &oracle),
            "a claimed_sum that doesn't match round 0's g(0)+g(1) must fail immediately"
        );
    }

    #[test]
    fn verifier_with_wrong_transcript_seed_fails() {
        // If the verifier doesn't observe the same public inputs the
        // prover did, it will derive different challenges and the
        // proof will (almost certainly) fail to verify, since g(r) for
        // the wrong r generally won't match the next round's claim.
        let proof = run_prover(vec![1, 2, 3, 4], vec![5, 6, 7, 8], 3);

        let mut wrong_challenger = fresh_challenger();
        for &v in &[
            F::from_u32(99),
            F::from_u32(98),
            F::from_u32(97),
            F::from_u32(96),
        ] {
            wrong_challenger.observe(v);
        }
        for &v in &[
            F::from_u32(5),
            F::from_u32(6),
            F::from_u32(7),
            F::from_u32(8),
        ] {
            wrong_challenger.observe(v);
        }
        let oracle = make_oracle(vec![1, 2, 3, 4], vec![5, 6, 7, 8], 3);
        assert!(
            !sumcheck_verify(&proof, &mut wrong_challenger, &oracle),
            "verifying with a transcript seeded from different public inputs must fail"
        );
    }
    #[tokio::test]
    async fn deep_ali_http_route_rejects_zero_and_reduced_query_counts() {
        use crate::deep_ali_wire::WireBoundedProof;
        use p3_baby_bear::default_babybear_poseidon2_16;

        // The route now takes the degree-bounded representation, so this fixture
        // is produced by the bounded prover under the same bound the test
        // context carries (2^2). The quotient (1,2,3,4) has degree 3, so the
        // `degree < 4` claim is honest.
        let quotient: Vec<BabyBear> = (1u64..=4).map(BabyBear::from_u64).collect();
        let mut prover_challenger =
            oracle_layer::fri_protocol::Challenger::new(default_babybear_poseidon2_16());
        let out = deep_ali_fri::deep_ali_fri_prove_degree_bounded(
            &quotient,
            &[BabyBear::from_u64(31)],
            8,
            2,
            &mut prover_challenger,
            4,
        )
        .expect("honest bounded proof");
        let valid_wire = WireBoundedProof::encode_bounded(&out).expect("encode");

        let state = AppState {
            proving_permits: Arc::new(Semaphore::new(1)),
            verification_permits: Arc::new(Semaphore::new(4)),
            edia_agent: std::sync::Arc::new(tokio::sync::Mutex::new(edia::EdiaAgent::new(4))),
            owsl_status_path: None,
            deep_ali_fri_queries: NonZeroUsize::new(4).unwrap(),
            verifier_limits: deep_ali_fri::TEST_LIMITS,
            verification_context: deep_ali_fri::test_context(),
            required_identity_columns: vec![0, 1],
            max_trace_width: 16,
        };

        let mut saturated = state.clone();
        saturated.verification_permits = Arc::new(Semaphore::new(0));
        let overloaded = crate::golden_check::post_raw_with_state(
            saturated,
            "/verify/deep-ali",
            &serde_json::to_string(&valid_wire).expect("serialise"),
        )
        .await;
        assert_eq!(overloaded, StatusCode::SERVICE_UNAVAILABLE);

        let mut zero = valid_wire.clone();
        zero.num_queries = 0;
        zero.proof.query_proofs.clear();
        zero.proof.query_indices.clear();
        let zero_response = verify_deep_ali_handler(State(state.clone()), Json(zero))
            .await
            .into_response();
        assert_eq!(zero_response.status(), StatusCode::BAD_REQUEST);

        let mut reduced = valid_wire.clone();
        reduced.num_queries = 3;
        let reduced_response = verify_deep_ali_handler(State(state.clone()), Json(reduced))
            .await
            .into_response();
        assert_eq!(reduced_response.status(), StatusCode::BAD_REQUEST);

        let exact_response = verify_deep_ali_handler(State(state), Json(valid_wire))
            .await
            .into_response();
        assert_eq!(exact_response.status(), StatusCode::OK);
    }

    async fn post_full_identity(
        state: AppState,
        wire: &crate::deep_ali_identity_wire::WireIdentityDegreeBound,
    ) -> StatusCode {
        use axum::body::Body;
        use tower::ServiceExt;

        let body = serde_json::to_vec(wire).expect("serialise bounded identity payload");
        let request = axum::http::Request::builder()
            .method("POST")
            .uri("/verify/deep-ali/full")
            .header("content-type", "application/json")
            .body(Body::from(body))
            .expect("request");
        build_router(state, 1 << 20)
            .oneshot(request)
            .await
            .expect("HTTP response")
            .status()
    }

    #[tokio::test]
    async fn full_identity_http_route_uses_verifier_bounded_identity_path() {
        use crate::deep_ali_identity::prove_identity_degree_bounded;
        use crate::deep_ali_identity_wire::WireIdentityDegreeBound;
        use p3_baby_bear::default_babybear_poseidon2_16;
        use p3_matrix::dense::RowMajorMatrix;

        let trace = RowMajorMatrix::new((1u64..=16).map(BabyBear::from_u64).collect(), 2);
        let columns = vec![0usize, 1];
        let mut prover_challenger =
            oracle_layer::fri_protocol::Challenger::new(default_babybear_poseidon2_16());
        let out = prove_identity_degree_bounded(&trace, &columns, &mut prover_challenger, 4, 3)
            .expect("honest bounded identity proof");
        let valid_wire = WireIdentityDegreeBound::encode(&out).expect("encode");

        let state = AppState {
            proving_permits: Arc::new(Semaphore::new(1)),
            verification_permits: Arc::new(Semaphore::new(1)),
            edia_agent: std::sync::Arc::new(tokio::sync::Mutex::new(edia::EdiaAgent::new(4))),
            owsl_status_path: None,
            deep_ali_fri_queries: NonZeroUsize::new(4).unwrap(),
            verifier_limits: deep_ali_fri::TEST_LIMITS,
            verification_context: deep_ali_fri::VerificationContext {
                trace_height: 8,
                quotient_len: 7,
                log_degree_bound: 3,
            },
            required_identity_columns: vec![0, 1],
            max_trace_width: 16,
        };
        state
            .verification_context
            .admit()
            .expect("trusted profile is admissible");

        let mut saturated = state.clone();
        saturated.verification_permits = Arc::new(Semaphore::new(0));
        assert_eq!(
            post_full_identity(saturated, &valid_wire).await,
            StatusCode::SERVICE_UNAVAILABLE
        );

        let mut zero = valid_wire.clone();
        zero.base.num_queries = 0;
        zero.base.proof.query_proofs.clear();
        zero.base.proof.query_indices.clear();
        zero.openings.clear();
        assert_eq!(
            post_full_identity(state.clone(), &zero).await,
            StatusCode::BAD_REQUEST
        );

        let mut reduced = valid_wire.clone();
        reduced.base.num_queries = 3;
        assert_eq!(
            post_full_identity(state.clone(), &reduced).await,
            StatusCode::BAD_REQUEST
        );

        let mut wrong_columns = valid_wire.clone();
        wrong_columns.columns.pop();
        assert_eq!(
            post_full_identity(state.clone(), &wrong_columns).await,
            StatusCode::BAD_REQUEST
        );

        let mut excessive_width = valid_wire.clone();
        excessive_width.trace_width = 17;
        assert_eq!(
            post_full_identity(state.clone(), &excessive_width).await,
            StatusCode::BAD_REQUEST
        );

        let mut too_narrow_width = valid_wire.clone();
        too_narrow_width.trace_width = 1;
        assert_eq!(
            post_full_identity(state.clone(), &too_narrow_width).await,
            StatusCode::BAD_REQUEST
        );

        let mut too_many_deep_points = valid_wire.clone();
        too_many_deep_points.base.deep_points.push(0);
        assert_eq!(
            post_full_identity(state.clone(), &too_many_deep_points).await,
            StatusCode::BAD_REQUEST
        );

        let mut too_many_deep_evals = valid_wire.clone();
        too_many_deep_evals.deep_evals.push(0);
        assert_eq!(
            post_full_identity(state.clone(), &too_many_deep_evals).await,
            StatusCode::BAD_REQUEST
        );

        let mut wrong_bound = valid_wire.clone();
        wrong_bound.log_degree_bound = 2;
        assert_eq!(
            post_full_identity(state.clone(), &wrong_bound).await,
            StatusCode::BAD_REQUEST
        );

        let mut wrong_terminal_shape = valid_wire.clone();
        wrong_terminal_shape.base.terminal_len *= 2;
        assert_eq!(
            post_full_identity(state.clone(), &wrong_terminal_shape).await,
            StatusCode::BAD_REQUEST
        );

        let mut excess_terminal = valid_wire.clone();
        excess_terminal.base.terminal_coeffs = vec![0; 64];
        assert_eq!(
            post_full_identity(state.clone(), &excess_terminal).await,
            StatusCode::BAD_REQUEST
        );

        let mut wrong_context = state.clone();
        wrong_context.verification_context.quotient_len = 6;
        wrong_context
            .verification_context
            .admit()
            .expect("foreign profile is admissible");
        assert_eq!(
            post_full_identity(wrong_context, &valid_wire).await,
            StatusCode::BAD_REQUEST
        );

        // Same power-of-two bucket is not enough: the verifier context binds
        // the exact quotient length, not only the derived codeword domain.
        let mut wrong_quotient_len = valid_wire.clone();
        wrong_quotient_len.base.quotient_len = 6;
        assert_eq!(
            post_full_identity(state.clone(), &wrong_quotient_len).await,
            StatusCode::BAD_REQUEST
        );

        let mut wrong_trace_height = valid_wire.clone();
        wrong_trace_height.base.trace_height = 16;
        assert_eq!(
            post_full_identity(state.clone(), &wrong_trace_height).await,
            StatusCode::BAD_REQUEST
        );

        let mut wrong_domain_size = valid_wire.clone();
        wrong_domain_size.base.domain_size = 32;
        assert_eq!(
            post_full_identity(state.clone(), &wrong_domain_size).await,
            StatusCode::BAD_REQUEST
        );

        // The statement width is transcript-bound. Even though the widened
        // shape remains under the configured maximum, the old DEEP points no
        // longer replay under the altered statement and must be refused.
        let mut wrong_trace_width = valid_wire.clone();
        wrong_trace_width.trace_width += 1;
        for opening in &mut wrong_trace_width.openings {
            opening.row.push(0);
        }
        assert_eq!(
            post_full_identity(state.clone(), &wrong_trace_width).await,
            StatusCode::UNPROCESSABLE_ENTITY
        );

        let mut bad_root = valid_wire.clone();
        bad_root.base.proof.roots[0][0][0] ^= 1;
        assert_eq!(
            post_full_identity(state.clone(), &bad_root).await,
            StatusCode::UNPROCESSABLE_ENTITY
        );

        let mut bad_index = valid_wire.clone();
        let original = bad_index.base.proof.query_indices[0];
        bad_index.base.proof.query_indices[0] = (original + 1) % bad_index.base.domain_size;
        assert_eq!(
            post_full_identity(state.clone(), &bad_index).await,
            StatusCode::UNPROCESSABLE_ENTITY
        );

        let mut bad_deep_point = valid_wire.clone();
        bad_deep_point.base.deep_points[0] = (bad_deep_point.base.deep_points[0] + 1) % 2013265921;
        assert_eq!(
            post_full_identity(state.clone(), &bad_deep_point).await,
            StatusCode::UNPROCESSABLE_ENTITY
        );

        let mut bad_deep_eval = valid_wire.clone();
        bad_deep_eval.deep_evals[0] = (bad_deep_eval.deep_evals[0] + 1) % 2013265921;
        assert_eq!(
            post_full_identity(state.clone(), &bad_deep_eval).await,
            StatusCode::UNPROCESSABLE_ENTITY
        );

        let mut bad_opening = valid_wire.clone();
        bad_opening.openings[0].row[0] = (bad_opening.openings[0].row[0] + 1) % 2013265921;
        assert_eq!(
            post_full_identity(state.clone(), &bad_opening).await,
            StatusCode::UNPROCESSABLE_ENTITY
        );

        assert_eq!(post_full_identity(state, &valid_wire).await, StatusCode::OK);
    }

    #[tokio::test]
    async fn full_identity_http_route_enforces_request_body_limit() {
        use axum::body::Body;
        use tower::ServiceExt;

        let state = AppState {
            proving_permits: Arc::new(Semaphore::new(1)),
            verification_permits: Arc::new(Semaphore::new(4)),
            edia_agent: std::sync::Arc::new(tokio::sync::Mutex::new(edia::EdiaAgent::new(4))),
            owsl_status_path: None,
            deep_ali_fri_queries: NonZeroUsize::new(4).unwrap(),
            verifier_limits: deep_ali_fri::TEST_LIMITS,
            verification_context: deep_ali_fri::test_context(),
            required_identity_columns: vec![0, 1],
            max_trace_width: 16,
        };
        let app = build_router(state, 1024);
        let body = format!("{{\"filler\":\"{}\"}}", "x".repeat(8192));
        let request = axum::http::Request::builder()
            .method("POST")
            .uri("/verify/deep-ali/full")
            .header("content-type", "application/json")
            .body(Body::from(body))
            .expect("request");
        let response = app.oneshot(request).await.expect("response");
        assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    }
}

#[cfg(test)]
mod golden_check {
    use super::*;

    #[test]
    fn fri_query_count_enforces_operator_and_profile_ceilings() {
        let field_order = usize::try_from(BabyBear::ORDER_U64).expect("field order fits usize");
        let practical_limit = NonZeroUsize::new(32).unwrap();
        assert_eq!(
            parse_fri_query_count("1", practical_limit),
            Ok(NonZeroUsize::new(1).unwrap())
        );
        assert_eq!(
            parse_fri_query_count("32", practical_limit),
            Ok(practical_limit)
        );
        assert!(parse_fri_query_count("33", practical_limit)
            .unwrap_err()
            .contains("TSCP_MAX_FRI_QUERIES"));
        assert_eq!(
            parse_fri_query_count(
                &(field_order - 1).to_string(),
                NonZeroUsize::new(field_order - 1).unwrap()
            ),
            Ok(NonZeroUsize::new(field_order - 1).unwrap())
        );
        assert!(parse_fri_query_count(
            &field_order.to_string(),
            NonZeroUsize::new(field_order - 1).unwrap()
        )
        .unwrap_err()
        .contains("not a distinct-query requirement"));
        assert!(parse_fri_query_count("0", practical_limit).is_err());
        assert!(parse_fri_query_count("not-a-number", practical_limit).is_err());
        assert!(parse_fri_query_limit("0").is_err());
        assert!(parse_fri_query_limit("not-a-number").is_err());
        assert!(parse_fri_query_limit(&field_order.to_string()).is_err());
    }

    #[test]
    fn smoke_test_input_claim_is_88() {
        let col0: Vec<F> = [1, 2, 3, 4].iter().map(|&v| F::from_u32(v)).collect();
        let col1: Vec<F> = [5, 6, 7, 8].iter().map(|&v| F::from_u32(v)).collect();
        let alpha = F::from_u32(3);
        let n_vars = 2;

        let folded = FoldedOracleBuilder::new(vec![col0, col1], n_vars)
            .absorb_challenge(alpha)
            .build();

        let claimed_sum: F = (0..(1usize << n_vars))
            .map(|idx| {
                let point: Vec<F> = (0..n_vars)
                    .map(|b| if (idx >> b) & 1 == 1 { F::ONE } else { F::ZERO })
                    .collect();
                folded.eval(&point)
            })
            .fold(F::ZERO, |a, b| a + b);

        assert_eq!(
            claimed_sum.as_canonical_u64(),
            88,
            "smoke test golden claim changed -- update run_smoke_test.sh if this is intentional"
        );
    }

    #[tokio::test]
    async fn verify_route_rejects_a_proof_from_a_different_context() {
        use crate::deep_ali_wire::WireBoundedProof;
        use p3_baby_bear::default_babybear_poseidon2_16;

        let quotient: Vec<BabyBear> = (1u64..=4).map(BabyBear::from_u64).collect();
        let mut prover_challenger =
            oracle_layer::fri_protocol::Challenger::new(default_babybear_poseidon2_16());
        let out = deep_ali_fri::deep_ali_fri_prove_degree_bounded(
            &quotient,
            &[BabyBear::from_u64(31)],
            8,
            2,
            &mut prover_challenger,
            4,
        )
        .expect("honest bounded proof");
        let valid_wire = WireBoundedProof::encode_bounded(&out).expect("encode");

        // The payload is well formed and self-consistent, and it survives the
        // decoder under this context's degree bound, so the terminal shape the
        // verifier derives still matches. It is refused only by the profile
        // binding: the trusted context expects a quotient length of 2, the proof
        // declares 4. The foreign profile must itself be admissible under the
        // same bound, which is why quotient_len is 2 rather than something above
        // `2^2`.
        let foreign = deep_ali_fri::VerificationContext {
            trace_height: 8,
            quotient_len: 2,
            log_degree_bound: 2,
        };
        foreign
            .admit()
            .expect("foreign profile is itself admissible");

        let state = AppState {
            proving_permits: Arc::new(Semaphore::new(1)),
            verification_permits: Arc::new(Semaphore::new(4)),
            edia_agent: std::sync::Arc::new(tokio::sync::Mutex::new(edia::EdiaAgent::new(4))),
            owsl_status_path: None,
            deep_ali_fri_queries: NonZeroUsize::new(4).unwrap(),
            verifier_limits: deep_ali_fri::TEST_LIMITS,
            verification_context: foreign,
            required_identity_columns: vec![0, 1],
            max_trace_width: 16,
        };

        let response = verify_deep_ali_handler(State(state), Json(valid_wire))
            .await
            .into_response();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn request_body_limit_is_enforced_before_deserialization() {
        use axum::body::Body;
        use tower::ServiceExt;

        let state = AppState {
            proving_permits: Arc::new(Semaphore::new(1)),
            verification_permits: Arc::new(Semaphore::new(4)),
            edia_agent: std::sync::Arc::new(tokio::sync::Mutex::new(edia::EdiaAgent::new(4))),
            owsl_status_path: None,
            deep_ali_fri_queries: NonZeroUsize::new(4).unwrap(),
            verifier_limits: deep_ali_fri::TEST_LIMITS,
            verification_context: deep_ali_fri::test_context(),
            required_identity_columns: vec![0, 1],
            max_trace_width: 16,
        };
        let app = build_router(state, 1024);
        // Deliberately larger than the configured limit. The content is
        // irrelevant: the point is that the limit applies at the router layer,
        // before the `Json` extractor allocates the request vectors.
        let body = format!("{{\"filler\":\"{}\"}}", "x".repeat(8192));
        let request = axum::http::Request::builder()
            .method("POST")
            .uri("/verify/deep-ali")
            .header("content-type", "application/json")
            .body(Body::from(body))
            .expect("request");
        let response = app.oneshot(request).await.expect("response");
        assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    }

    // --- bounded route: adversarial HTTP surface --------------------------

    /// An honest degree-bounded proof matching `deep_ali_fri::test_context()`
    /// (trace height 8, quotient length 4, bound 2^2, domain 4). The quotient
    /// has degree 1, so the `degree < 4` claim is true.
    fn honest_bounded_wire() -> crate::deep_ali_wire::WireBoundedProof {
        use p3_baby_bear::BabyBear;
        let mut quotient = vec![BabyBear::ZERO; 4];
        quotient[0] = BabyBear::ONE;
        quotient[1] = BabyBear::from_u64(3);
        let points = vec![BabyBear::from_u64(31)];
        let mut pch = oracle_layer::fri_protocol::Challenger::new(
            p3_baby_bear::default_babybear_poseidon2_16(),
        );
        let out =
            deep_ali_fri::deep_ali_fri_prove_degree_bounded(&quotient, &points, 8, 2, &mut pch, 4)
                .expect("honest bounded proof");
        crate::deep_ali_wire::WireBoundedProof::encode_bounded(&out).expect("encode")
    }

    fn bounded_app() -> Router {
        let state = AppState {
            proving_permits: Arc::new(Semaphore::new(1)),
            verification_permits: Arc::new(Semaphore::new(4)),
            edia_agent: std::sync::Arc::new(tokio::sync::Mutex::new(edia::EdiaAgent::new(4))),
            owsl_status_path: None,
            deep_ali_fri_queries: NonZeroUsize::new(4).unwrap(),
            verifier_limits: deep_ali_fri::TEST_LIMITS,
            verification_context: deep_ali_fri::test_context(),
            required_identity_columns: vec![0, 1],
            max_trace_width: 16,
        };
        build_router(state, 1 << 20)
    }

    pub(super) async fn post_raw_with_state(state: AppState, uri: &str, body: &str) -> StatusCode {
        use axum::body::Body;
        use tower::ServiceExt;

        let request = axum::http::Request::builder()
            .method("POST")
            .uri(uri)
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .expect("request");
        build_router(state, 1 << 20)
            .oneshot(request)
            .await
            .expect("response")
            .status()
    }

    fn admission_test_state(verification_permits: usize) -> AppState {
        AppState {
            proving_permits: Arc::new(Semaphore::new(1)),
            verification_permits: Arc::new(Semaphore::new(verification_permits)),
            edia_agent: std::sync::Arc::new(tokio::sync::Mutex::new(edia::EdiaAgent::new(4))),
            owsl_status_path: None,
            deep_ali_fri_queries: NonZeroUsize::new(4).unwrap(),
            verifier_limits: deep_ali_fri::TEST_LIMITS,
            verification_context: deep_ali_fri::test_context(),
            required_identity_columns: vec![0, 1],
            max_trace_width: 16,
        }
    }

    #[tokio::test]
    async fn verification_admission_precedes_json_extraction_on_both_routes() {
        let state = admission_test_state(0);
        for uri in ["/verify/deep-ali", "/verify/deep-ali/full"] {
            // Even malformed JSON is rejected as overload before the Json
            // extractor can parse it.
            assert_eq!(
                post_raw_with_state(state.clone(), uri, "not-json").await,
                StatusCode::SERVICE_UNAVAILABLE,
                "{uri} must admit before JSON extraction"
            );
        }

        let available = admission_test_state(1);
        for uri in ["/verify/deep-ali", "/verify/deep-ali/full"] {
            assert_eq!(
                post_raw_with_state(available.clone(), uri, "not-json").await,
                StatusCode::BAD_REQUEST,
                "{uri} must reach JSON extraction when admitted"
            );
        }

        // Verification admission is route-scoped; it must not gate the prover.
        assert_eq!(
            post_raw_with_state(state, "/prove/sumcheck", "not-json").await,
            StatusCode::BAD_REQUEST
        );
    }

    async fn post_deep_ali(wire: &crate::deep_ali_wire::WireBoundedProof) -> StatusCode {
        use axum::body::Body;
        use tower::ServiceExt;
        let body = serde_json::to_vec(wire).expect("serialise");
        let request = axum::http::Request::builder()
            .method("POST")
            .uri("/verify/deep-ali")
            .header("content-type", "application/json")
            .body(Body::from(body))
            .expect("request");
        bounded_app()
            .oneshot(request)
            .await
            .expect("response")
            .status()
    }

    #[tokio::test]
    async fn the_bounded_route_accepts_an_honest_proof_over_http() {
        // Control for the three refusals below: without this, a route that
        // refused everything would look like a passing adversarial suite.
        let wire = honest_bounded_wire();
        assert_eq!(post_deep_ali(&wire).await, StatusCode::OK);
    }

    #[tokio::test]
    async fn the_bounded_route_refuses_over_bound_terminal_data_over_http() {
        let mut wire = honest_bounded_wire();
        wire.terminal_coeffs = vec![0u32; 64];
        assert_eq!(post_deep_ali(&wire).await, StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn the_bounded_route_refuses_a_terminal_shape_substitution_over_http() {
        let mut wire = honest_bounded_wire();
        wire.terminal_len *= 2;
        assert_eq!(post_deep_ali(&wire).await, StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn the_bounded_route_refuses_a_context_substitution_over_http() {
        // `trace_height` is not cross-checked inside the decoder, so this value
        // reaches `VerificationContext::bind`. A proof built for one job must not
        // verify under another job's profile.
        let mut wire = honest_bounded_wire();
        wire.trace_height = 16;
        assert_eq!(post_deep_ali(&wire).await, StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn the_bounded_route_refuses_a_root_substitution_over_http() {
        // `roots[0]` is the commitment the DEEP-ALI claim is judged against.
        // Substituting it must be refused rather than shifting the commitment the
        // proof is checked against. The domain split moved this fixture off rounds
        // 0, so the proof now carries more than one root and the assertion is on
        // the initial root rather than on the root count.
        let mut wire = honest_bounded_wire();
        assert!(
            !wire.proof.roots.is_empty() && !wire.proof.roots[0].is_empty(),
            "the fixture carries an initial root"
        );
        wire.proof.roots[0][0][0] ^= 1;
        // The substitution still decodes, so this is a verifier-level refusal
        // (422), not a decoder-level one (400).
        assert_eq!(post_deep_ali(&wire).await, StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[tokio::test]
    async fn the_bounded_route_refuses_a_query_index_substitution_over_http() {
        // Query indices are transcript-derived. A proof that chooses its own
        // sampled positions must not be accepted.
        let mut wire = honest_bounded_wire();
        let original = wire.proof.query_indices[0];
        wire.proof.query_indices[0] = (original + 1) % wire.domain_size;
        assert_ne!(
            wire.proof.query_indices[0], original,
            "the substitution must actually change the index"
        );
        // Still a well-formed index, so the decoder admits it and the transcript
        // replay is what refuses it.
        assert_eq!(post_deep_ali(&wire).await, StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[tokio::test]
    async fn the_bounded_route_refuses_a_transported_deep_point_over_http() {
        // DEEP points are derived from the transcript, not chosen by the caller,
        // so a transported point must be refused rather than widening the
        // identity check to a point the prover picked.
        let mut wire = honest_bounded_wire();
        assert!(
            !wire.deep_points.is_empty(),
            "the fixture carries a DEEP point"
        );
        wire.deep_points[0] ^= 1;
        assert_eq!(post_deep_ali(&wire).await, StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[test]
    fn required_identity_columns_are_ordered_unique_and_bounded() {
        assert_eq!(parse_required_identity_columns("0, 1", 2), Ok(vec![0, 1]));
        assert_eq!(
            parse_required_identity_columns("1,0", 2),
            Ok(vec![1, 0]),
            "column order is preserved"
        );
        assert!(parse_required_identity_columns("", 2).is_err());
        assert!(parse_required_identity_columns("0,,1", 2).is_err());
        assert!(parse_required_identity_columns("0,0", 2).is_err());
        assert!(parse_required_identity_columns("2", 2).is_err());
        assert!(parse_required_identity_columns("not-a-column", 2).is_err());
    }

    #[test]
    fn resource_limits_reject_zero_and_malformed_values() {
        for var in [
            "TSCP_MAX_REQUEST_BYTES",
            "TSCP_MAX_FRI_QUERIES",
            "TSCP_MAX_DOMAIN_SIZE",
            "TSCP_MAX_TERMINAL_LAYER",
            "TSCP_MAX_CONCURRENT_VERIFICATIONS",
        ] {
            assert!(
                parse_positive_usize(var, "0").is_err(),
                "{var} must reject zero"
            );
            assert!(
                parse_positive_usize(var, "").is_err(),
                "{var} must reject an empty value"
            );
            assert!(
                parse_positive_usize(var, "not-a-number").is_err(),
                "{var} must reject non-numeric input"
            );
            assert_eq!(parse_positive_usize(var, "1"), Ok(1));
            assert_eq!(parse_positive_usize(var, "4096"), Ok(4096));
        }
    }
}
