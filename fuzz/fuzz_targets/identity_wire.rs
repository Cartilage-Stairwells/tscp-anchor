#![no_main]

use libfuzzer_sys::fuzz_target;
use oracle_layer::fri_protocol::Challenger;
use p3_baby_bear::default_babybear_poseidon2_16;
use prover_server::deep_ali_fri::VerifierLimits;
use prover_server::deep_ali_identity::verify_identity_degree_bounded;
use prover_server::deep_ali_identity_wire::WireIdentityDegreeBound;
use std::num::NonZeroUsize;

const REQUIRED_QUERIES: NonZeroUsize = NonZeroUsize::new(4).unwrap();
const REQUIRED_LOG_DEGREE_BOUND: u32 = 3;
const LIMITS: VerifierLimits = VerifierLimits {
    max_domain_size: 1 << 12,
    max_terminal_layer: 1 << 10,
};

fuzz_target!(|data: &[u8]| {
    let Ok(wire) = serde_json::from_slice::<WireIdentityDegreeBound>(data) else {
        return;
    };

    let Ok((proof, num_queries)) =
        wire.decode(REQUIRED_QUERIES, REQUIRED_LOG_DEGREE_BOUND, LIMITS)
    else {
        return;
    };

    let mut challenger = Challenger::new(default_babybear_poseidon2_16());
    let _ = verify_identity_degree_bounded(
        &proof,
        REQUIRED_LOG_DEGREE_BOUND,
        &mut challenger,
        num_queries,
        LIMITS,
    );
});
