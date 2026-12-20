use oracle_layer::fri_protocol::Challenger;
use oracle_layer::fri_query::fri_prove;
use p3_baby_bear::{default_babybear_poseidon2_16, BabyBear};
use p3_field::{PrimeCharacteristicRing, PrimeField32};

type F = BabyBear;

#[test]
fn fri_prove_does_not_panic_and_returns_proof() {
    let n = 1024;
    let evals: Vec<F> = (1..=n).map(|i| F::new(i as u32)).collect();
    // FRI folding pairs x with -x, so use the canonical natural-order
    // two-adic subgroup required by the prover's transcript profile.
    let omega = F::from_u64(31).exp_u64((u64::from(F::ORDER_U32) - 1) / n as u64);
    let domain: Vec<F> = (0..n as u64).map(|i| omega.exp_u64(i)).collect();

    let perm = default_babybear_poseidon2_16();
    let mut challenger = Challenger::new(perm);

    let proof = fri_prove(evals, domain, &mut challenger, 20);

    // In 0.6.1 FriProof has no Debug, so just check it exists
    // If we got here without panic, the API works
    std::hint::black_box(proof);
}
