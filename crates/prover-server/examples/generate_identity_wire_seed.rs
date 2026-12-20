use oracle_layer::fri_protocol::Challenger;
use p3_baby_bear::{default_babybear_poseidon2_16, BabyBear};
use p3_field::PrimeField64;
use p3_matrix::dense::RowMajorMatrix;
use prover_server::deep_ali_identity::prove_identity_degree_bounded;
use prover_server::deep_ali_identity_wire::WireIdentityDegreeBound;

fn main() {
    let trace = RowMajorMatrix::new((1u64..=16).map(BabyBear::from_u64).collect(), 2);
    let columns = [0usize, 1];
    let mut challenger = Challenger::new(default_babybear_poseidon2_16());
    let output = prove_identity_degree_bounded(
        &trace,
        &columns,
        &mut challenger,
        4,
        3,
    )
    .expect("construct honest bounded identity seed");
    let wire = WireIdentityDegreeBound::encode(&output).expect("encode bounded identity seed");
    println!(
        "{}",
        serde_json::to_string(&wire).expect("serialize bounded identity seed")
    );
}
