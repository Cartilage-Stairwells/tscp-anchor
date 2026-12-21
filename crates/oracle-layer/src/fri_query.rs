use crate::fft::Radix2Interpolator;
use crate::fri::{fold_domain, fri_fold_step};
use crate::fri_protocol::{Challenger, FriCommitment};
use crate::merkle::{verify_opening, Commitment, MerkleOpening, MerkleTree};
use p3_baby_bear::BabyBear;
use p3_challenger::{CanObserve, CanSample, CanSampleUniformBits, FieldChallenger};
#[allow(unused_imports)]
use p3_field::{Field, PrimeCharacteristicRing, PrimeField32, PrimeField64};

/// Canonical natural-order, unshifted two-adic subgroup check used by the
/// profile-bound v2 FRI entry points.
fn is_canonical_domain(domain: &[BabyBear]) -> bool {
    let n = domain.len();
    if n < 2 || !n.is_power_of_two() || domain[0] != BabyBear::ONE {
        return false;
    }
    let omega = domain[1];
    if omega.exp_u64(n as u64) != BabyBear::ONE || omega.exp_u64((n / 2) as u64) != -BabyBear::ONE {
        return false;
    }
    let mut expected = BabyBear::ONE;
    for &actual in domain {
        if actual != expected {
            return false;
        }
        expected *= omega;
    }
    true
}

/// Bind the FRI statement/profile before its first commitment root.
/// Sampler id 2 denotes p3_challenger 0.6.1 CanSampleUniformBits::<true>.
/// Query indices are independent and sampled with replacement.
fn observe_fri_profile<C: CanObserve<BabyBear>>(
    challenger: &mut C,
    bounded: bool,
    domain: &[BabyBear],
    terminal_len: usize,
    degree_bound: usize,
    num_queries: usize,
) {
    assert!(domain.len() >= 2 && domain.len().is_power_of_two());
    let values = [
        0x5453_4350u64, // TSCP
        0x4652_4931,    // FRI1
        1,              // candidate profile version
        if bounded { 1 } else { 0 },
        1, // BabyBear field identifier
        1, // DuplexChallenger<BabyBear, Poseidon2BabyBear<16>, 16, 8>
        1, // Merkle commitment identifier
        0, // unshifted two-adic subgroup/coset identifier
        1, // maximum-exact-fold terminal schedule
        2, // CanSampleUniformBits::<true> query-index sampler
        1, // independent queries, with replacement
        u64::try_from(domain.len()).expect("domain length fits u64"),
        u64::try_from(terminal_len).expect("terminal length fits u64"),
        u64::try_from(degree_bound).expect("degree bound fits u64"),
        u64::try_from(num_queries).expect("query count fits u64"),
        0, // no grinding is applied in this candidate profile
    ];
    for value in values {
        assert!(
            value < u64::from(BabyBear::ORDER_U32),
            "FRI transcript profile values must be canonical BabyBear elements"
        );
        challenger.observe(BabyBear::from_u64(value));
    }
    challenger.observe(domain[0]);
    challenger.observe(domain[1]);
}

fn sample_uniform_query_index<C: CanSampleUniformBits<BabyBear>>(
    challenger: &mut C,
    domain_size: usize,
) -> usize {
    let bits = domain_size.trailing_zeros() as usize;
    challenger
        .sample_uniform_bits::<true>(bits)
        .expect("uniform bit sampling with resampling must succeed")
}

fn sample_legacy_query_index<C: FieldChallenger<BabyBear>>(
    challenger: &mut C,
    domain_size: usize,
) -> usize {
    let raw: BabyBear = challenger.sample();
    (raw.as_canonical_u32() as usize) % domain_size
}

/// Everything needed to check one round's fold consistency at a single
/// query index, without the verifier ever seeing the full evaluation
/// vectors: the two openings from round i (at idx and idx+half) and
/// the one opening from round i+1 (at idx mod half).
#[derive(Clone)]
pub struct FriQueryRound {
    pub opening_x: MerkleOpening,
    pub opening_neg_x: MerkleOpening,
    pub opening_folded: MerkleOpening,
}

/// Generates the query openings for a single round, given that round's
/// tree, the next round's tree, and a query index into the current
/// (pre-fold) evaluation vector.
pub fn fri_query_round(
    current_tree: &MerkleTree,
    next_tree: &MerkleTree,
    query_index: usize,
) -> FriQueryRound {
    let half = current_tree.leaves.len() / 2;
    let idx = query_index % half;
    FriQueryRound {
        opening_x: current_tree.open(idx),
        opening_neg_x: current_tree.open(idx + half),
        opening_folded: next_tree.open(idx),
    }
}

/// Verifies one round's fold consistency: that the folded value really
/// is p_even(x^2) + beta * p_odd(x^2), computed from the two openings
/// at x and -x, AND that all three openings are valid against their
/// respective claimed roots.
/// Verifier-owned context for one FRI fold-round opening check.
#[derive(Clone, Copy)]
pub struct FriQueryRoundContext<'a> {
    pub roots: (&'a Commitment, &'a Commitment),
    pub leaf_counts: (usize, usize),
    /// Expected leaf positions for x, -x, and the folded value, in that order.
    pub expected_indices: [usize; 3],
    pub x: BabyBear,
    pub beta: BabyBear,
}

/// Verifies one round's fold consistency and binds all authenticated leaves
/// to the positions selected by the verifier's transcript.
pub fn verify_fri_query_round(context: &FriQueryRoundContext<'_>, query: &FriQueryRound) -> bool {
    let (root_current, root_next) = context.roots;
    let (current_leaf_count, next_leaf_count) = context.leaf_counts;
    let [expected_x_index, expected_neg_x_index, expected_folded_index] = context.expected_indices;

    // Merkle authentication alone proves that an opening belongs to a
    // committed leaf; it does not prove that the leaf is the transcript-
    // selected x, -x, or folded position. Bind all three positions first.
    if query.opening_x.leaf_index != expected_x_index
        || query.opening_neg_x.leaf_index != expected_neg_x_index
        || query.opening_folded.leaf_index != expected_folded_index
    {
        return false;
    }

    if !verify_opening(root_current, current_leaf_count, &query.opening_x) {
        return false;
    }
    if !verify_opening(root_current, current_leaf_count, &query.opening_neg_x) {
        return false;
    }
    if !verify_opening(root_next, next_leaf_count, &query.opening_folded) {
        return false;
    }

    let two_inv = BabyBear::from_u64(2).inverse();
    let p_x = query.opening_x.leaf_value;
    let p_neg_x = query.opening_neg_x.leaf_value;

    let even_part = (p_x + p_neg_x) * two_inv;
    let odd_part = (p_x - p_neg_x) * two_inv * context.x.inverse();
    let expected_folded = even_part + context.beta * odd_part;

    query.opening_folded.leaf_value == expected_folded
}

/// A complete FRI proof: the commit-phase data (roots + final value)
/// plus, for each sampled query index, one `FriQueryRound` per fold
/// round showing that round's consistency at that index.
pub struct FriProof {
    pub commitment: FriCommitment,
    /// query_proofs[q] = the per-round openings for query index q.
    /// query_proofs[q][r] corresponds to fold round r.
    pub query_proofs: Vec<Vec<FriQueryRound>>,
    pub query_indices: Vec<usize>,
}

/// Runs the full FRI prover: commits round-by-round (deriving betas
/// from the transcript, same as `fri_commit_transcript`), then -- after
/// the full commitment is in the transcript -- samples `num_queries`
/// indices from the transcript and produces opening proofs for each
/// one across every round.
///
/// Querying only after the full commit phase is essential: it ensures
/// the prover committed to evaluations before learning which indices
/// would be checked, so it can't selectively cheat at unchecked points.
pub fn fri_prove(
    evals: Vec<BabyBear>,
    domain: Vec<BabyBear>,
    challenger: &mut Challenger,
    num_queries: usize,
) -> FriProof {
    fri_prove_inner(evals, domain, challenger, num_queries, true, true)
}

/// Compatibility-only reproduction of the pre-profile v1 transcript.
/// Retains arbitrary historical domains and one field challenge per query.
pub fn fri_prove_legacy_v1_unchecked_domain(
    evals: Vec<BabyBear>,
    domain: Vec<BabyBear>,
    challenger: &mut Challenger,
    num_queries: usize,
) -> FriProof {
    fri_prove_inner(evals, domain, challenger, num_queries, false, false)
}

fn fri_prove_inner(
    evals: Vec<BabyBear>,
    domain: Vec<BabyBear>,
    challenger: &mut Challenger,
    num_queries: usize,
    bind_profile: bool,
    require_canonical_domain: bool,
) -> FriProof {
    assert!(num_queries > 0, "FRI requires at least one query");
    let n = evals.len();
    assert!(
        n >= 2 && n.is_power_of_two(),
        "initial evaluation count must be a power of two of size at least two"
    );
    assert_eq!(domain.len(), n, "domain length must equal evaluation count");
    if require_canonical_domain {
        assert!(
            is_canonical_domain(&domain),
            "profile-bound FRI requires the canonical natural-order two-adic domain"
        );
    }
    let expected_rounds = n.trailing_zeros() as usize;

    let mut current_evals = evals;
    let mut current_domain = domain;
    let mut roots = Vec::with_capacity(expected_rounds + 1);
    let mut trees = Vec::with_capacity(expected_rounds + 1);

    if bind_profile {
        observe_fri_profile(challenger, false, &current_domain, 1, 0, num_queries);
    }
    let initial_tree = MerkleTree::build(current_evals.clone());
    let initial_root = initial_tree.root();
    challenger.observe(initial_root.clone());
    roots.push(initial_root);
    trees.push(initial_tree);

    for _ in 0..expected_rounds {
        let beta: BabyBear = challenger.sample();
        current_evals = fri_fold_step(&current_evals, &current_domain, beta);
        current_domain = fold_domain(&current_domain);

        let tree = MerkleTree::build(current_evals.clone());
        let root = tree.root();
        challenger.observe(root.clone());
        roots.push(root);
        trees.push(tree);
    }

    assert_eq!(
        current_evals.len(),
        1,
        "after log2(n) folds exactly one value must remain"
    );
    let commitment = FriCommitment {
        roots,
        final_value: current_evals[0],
    };

    // Query phase: sample indices only now, after every round's root
    // is already in the transcript.
    let initial_leaf_count = trees[0].leaves.len();
    let mut query_indices = Vec::with_capacity(num_queries);
    let mut query_proofs = Vec::with_capacity(num_queries);

    if bind_profile {
        challenger.observe(BabyBear::from_u64(0x4652_4955)); // "FRIU"
    }
    for _ in 0..num_queries {
        let index = if bind_profile {
            sample_uniform_query_index(challenger, initial_leaf_count)
        } else {
            sample_legacy_query_index(challenger, initial_leaf_count)
        };
        query_indices.push(index);

        let mut rounds_for_this_query = Vec::with_capacity(expected_rounds);
        for r in 0..expected_rounds {
            rounds_for_this_query.push(fri_query_round(&trees[r], &trees[r + 1], index));
        }
        query_proofs.push(rounds_for_this_query);
    }

    FriProof {
        commitment,
        query_proofs,
        query_indices,
    }
}

/// Runs the full FRI verifier: re-derives the same betas and query
/// indices from a fresh transcript (which must be seeded identically
/// to the prover's), then checks every round of every query proof
/// against the claimed roots.
///
/// `domain` is the original (pre-fold) evaluation domain -- needed to
/// recover the `x` value at each query index for each round's fold
/// check.
pub fn fri_verify<C>(
    domain: &[BabyBear],
    proof: &FriProof,
    challenger: &mut C,
    num_queries: usize,
) -> bool
where
    C: FieldChallenger<BabyBear>
        + CanObserve<[BabyBear; 8]>
        + CanObserve<Commitment>
        + CanSampleUniformBits<BabyBear>,
{
    fri_verify_inner(domain, proof, challenger, num_queries, true, true)
}

/// Compatibility-only verifier for the pre-profile v1 transcript.
pub fn fri_verify_legacy_v1_unchecked_domain<C>(
    domain: &[BabyBear],
    proof: &FriProof,
    challenger: &mut C,
    num_queries: usize,
) -> bool
where
    C: FieldChallenger<BabyBear>
        + CanObserve<[BabyBear; 8]>
        + CanObserve<Commitment>
        + CanSampleUniformBits<BabyBear>,
{
    fri_verify_inner(domain, proof, challenger, num_queries, false, false)
}

fn fri_verify_inner<C>(
    domain: &[BabyBear],
    proof: &FriProof,
    challenger: &mut C,
    num_queries: usize,
    bind_profile: bool,
    require_canonical_domain: bool,
) -> bool
where
    C: FieldChallenger<BabyBear>
        + CanObserve<[BabyBear; 8]>
        + CanObserve<Commitment>
        + CanSampleUniformBits<BabyBear>,
{
    let initial_leaf_count = domain.len();
    if num_queries == 0
        || initial_leaf_count < 2
        || !initial_leaf_count.is_power_of_two()
        || (require_canonical_domain && !is_canonical_domain(domain))
    {
        return false;
    }

    let expected_rounds = initial_leaf_count.trailing_zeros() as usize;
    if proof.commitment.roots.len() != expected_rounds + 1
        || proof.query_indices.len() != num_queries
        || proof.query_proofs.len() != num_queries
    {
        return false;
    }

    // Re-derive the profile before observing the first commitment root.
    if bind_profile {
        observe_fri_profile(challenger, false, domain, 1, 0, num_queries);
    }
    // Re-derive betas the same way the prover did, observing the same
    // roots in the same order.
    challenger.observe(proof.commitment.roots[0].clone());
    let mut betas = Vec::with_capacity(expected_rounds);
    for r in 0..expected_rounds {
        let beta: BabyBear = challenger.sample();
        betas.push(beta);
        challenger.observe(proof.commitment.roots[r + 1].clone());
    }

    // Re-derive query indices the same way.
    let mut domains = Vec::with_capacity(expected_rounds + 1);
    let mut current_domain = domain.to_vec();
    domains.push(current_domain.clone());
    for _ in 0..expected_rounds {
        current_domain = fold_domain(&current_domain);
        domains.push(current_domain.clone());
    }

    if bind_profile {
        challenger.observe(BabyBear::from_u64(0x4652_4955)); // "FRIU"
    }
    for q in 0..num_queries {
        let expected_index = if bind_profile {
            sample_uniform_query_index(challenger, initial_leaf_count)
        } else {
            sample_legacy_query_index(challenger, initial_leaf_count)
        };
        if proof.query_indices[q] != expected_index {
            return false;
        }

        let index = proof.query_indices[q];
        if proof.query_proofs[q].len() != expected_rounds {
            return false;
        }

        for r in 0..expected_rounds {
            let root_current = &proof.commitment.roots[r];
            let root_next = &proof.commitment.roots[r + 1];
            let current_leaf_count = domains[r].len();
            let next_leaf_count = domains[r + 1].len();
            let half = domains[r].len() / 2;
            if half == 0 {
                return false;
            }
            let expected_x_index = index % half;
            let expected_neg_x_index = expected_x_index + half;
            let expected_folded_index = expected_x_index;
            let x = domains[r][expected_x_index];
            let beta = betas[r];
            let query = &proof.query_proofs[q][r];

            let context = FriQueryRoundContext {
                roots: (root_current, root_next),
                leaf_counts: (current_leaf_count, next_leaf_count),
                expected_indices: [
                    expected_x_index,
                    expected_neg_x_index,
                    expected_folded_index,
                ],
                x,
                beta,
            };
            if !verify_fri_query_round(&context, query) {
                return false;
            }
        }

        // Bind the claimed final constant (Issue #37 mutation gate):
        // the last fold round's folded opening is verified against the
        // final single-leaf root; that leaf IS the constant the polynomial
        // folded to, so it must equal commitment.final_value. Pre-#37,
        // final_value was carried in the proof but never checked.
        let last_round = &proof.query_proofs[q][expected_rounds - 1];
        if last_round.opening_folded.leaf_value != proof.commitment.final_value {
            return false;
        }
    }

    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fft::Radix2Interpolator;
    use crate::fri::fri_fold_step;
    use p3_baby_bear::{default_babybear_poseidon2_16, BabyBear};

    type F = BabyBear;

    fn fresh_challenger() -> Challenger {
        Challenger::new(default_babybear_poseidon2_16())
    }

    fn omega8() -> F {
        let g = F::from_u64(31);
        let exp = (F::ORDER_U64 - 1) / 8;
        g.exp_u64(exp)
    }

    fn negation_closed_domain(w: F, n: usize) -> Vec<F> {
        let half = n / 2;
        let mut d: Vec<F> = (0..half as u64).map(|i| w.exp_u64(i)).collect();
        let negs: Vec<F> = d.iter().map(|&x| F::ZERO - x).collect();
        d.extend(negs);
        d
    }

    fn verify_one_round(
        root_current: &Commitment,
        root_next: &Commitment,
        x: F,
        beta: F,
        query: &FriQueryRound,
    ) -> bool {
        verify_fri_query_round(
            &FriQueryRoundContext {
                roots: (root_current, root_next),
                leaf_counts: (8, 4),
                expected_indices: [0, 4, 0],
                x,
                beta,
            },
            query,
        )
    }

    fn setup_one_round() -> (MerkleTree, MerkleTree, Vec<BabyBear>, BabyBear) {
        let w = omega8();
        let domain = negation_closed_domain(w, 8);
        let coeffs = vec![
            F::from_u64(1),
            F::from_u64(2),
            F::from_u64(3),
            F::from_u64(4),
            F::ZERO,
            F::ZERO,
            F::ZERO,
            F::ZERO,
        ];
        let evals: Vec<F> = domain
            .iter()
            .map(|&x| Radix2Interpolator::evaluate_coeffs(&coeffs, x))
            .collect();
        let beta = F::from_u64(10);
        let folded = fri_fold_step(&evals, &domain, beta);

        let current_tree = MerkleTree::build(evals);
        let next_tree = MerkleTree::build(folded);
        (current_tree, next_tree, domain, beta) // current has 8 leaves, next has 4
    }

    #[test]
    fn zero_query_count_is_rejected() {
        let domain = negation_closed_domain(omega8(), 8);
        let evals = vec![F::ZERO; 8];
        let mut prover_challenger = fresh_challenger();
        let proof = fri_prove(evals, domain.clone(), &mut prover_challenger, 0);
        let mut verifier_challenger = fresh_challenger();
        assert!(!fri_verify(&domain, &proof, &mut verifier_challenger, 0));
    }

    #[test]
    fn verifier_requires_exact_query_count_below_exact_and_above() {
        let domain = negation_closed_domain(omega8(), 8);
        let evals = vec![F::ZERO; 8];
        let mut prover_challenger = fresh_challenger();
        let proof = fri_prove(evals, domain.clone(), &mut prover_challenger, 4);

        assert!(!fri_verify(&domain, &proof, &mut fresh_challenger(), 3));
        assert!(fri_verify(&domain, &proof, &mut fresh_challenger(), 4));
        assert!(!fri_verify(&domain, &proof, &mut fresh_challenger(), 5));
    }

    #[test]
    fn honest_query_verifies_for_every_index() {
        let (current_tree, next_tree, domain, beta) = setup_one_round();
        let root_current = current_tree.root();
        let root_next = next_tree.root();

        for (idx, &x) in domain.iter().enumerate().take(4) {
            let query = fri_query_round(&current_tree, &next_tree, idx);
            assert!(
                verify_fri_query_round(
                    &FriQueryRoundContext {
                        roots: (&root_current, &root_next),
                        leaf_counts: (8, 4),
                        expected_indices: [idx % 4, idx % 4 + 4, idx % 4],
                        x,
                        beta,
                    },
                    &query
                ),
                "honest query at index {idx} must verify"
            );
        }
    }

    #[test]
    fn tampered_folded_value_fails_verification() {
        let (current_tree, next_tree, domain, beta) = setup_one_round();
        let root_current = current_tree.root();
        let root_next = next_tree.root();

        let mut query = fri_query_round(&current_tree, &next_tree, 0);
        query.opening_folded.leaf_value = F::from_u64(999999);
        let x = domain[0];
        assert!(!verify_one_round(&root_current, &root_next, x, beta, &query),
            "a tampered folded value must fail verification even if its Merkle path is internally consistent with a different root");
    }

    #[test]
    fn valid_merkle_openings_at_wrong_leaf_positions_are_rejected() {
        let (current_tree, next_tree, domain, beta) = setup_one_round();
        let root_current = current_tree.root();
        let root_next = next_tree.root();
        let x = domain[0];

        let mut wrong_x = fri_query_round(&current_tree, &next_tree, 0);
        wrong_x.opening_x = current_tree.open(1);
        assert!(!verify_one_round(
            &root_current,
            &root_next,
            x,
            beta,
            &wrong_x
        ));

        let mut wrong_neg_x = fri_query_round(&current_tree, &next_tree, 0);
        wrong_neg_x.opening_neg_x = current_tree.open(5);
        assert!(!verify_one_round(
            &root_current,
            &root_next,
            x,
            beta,
            &wrong_neg_x
        ));

        let mut wrong_folded = fri_query_round(&current_tree, &next_tree, 0);
        wrong_folded.opening_folded = next_tree.open(1);
        assert!(!verify_one_round(
            &root_current,
            &root_next,
            x,
            beta,
            &wrong_folded
        ));
    }

    #[test]
    fn wrong_beta_fails_verification() {
        let (current_tree, next_tree, domain, beta) = setup_one_round();
        let root_current = current_tree.root();
        let root_next = next_tree.root();

        let query = fri_query_round(&current_tree, &next_tree, 0);
        let x = domain[0];
        let wrong_beta = beta + F::ONE;
        assert!(
            !verify_one_round(&root_current, &root_next, x, wrong_beta, &query),
            "verifying with the wrong beta must fail, since the fold relation no longer holds"
        );
    }

    #[test]
    fn mismatched_x_and_neg_x_openings_fails_verification() {
        let (current_tree, next_tree, domain, beta) = setup_one_round();
        let root_current = current_tree.root();
        let root_next = next_tree.root();

        let mut query = fri_query_round(&current_tree, &next_tree, 0);
        query.opening_neg_x = current_tree.open(2); // wrong pairing
        let x = domain[0];
        assert!(
            !verify_one_round(&root_current, &root_next, x, beta, &query),
            "mismatched x/-x pairing must fail the fold relation check"
        );
    }

    #[test]
    fn forged_opening_with_wrong_root_fails_even_with_correct_arithmetic() {
        let (current_tree, next_tree, _domain, beta) = setup_one_round();
        let root_next = next_tree.root();
        let bogus_root_current = MerkleTree::build(vec![F::from_u64(1); 8]).root();

        let query = fri_query_round(&current_tree, &next_tree, 0);
        let x = F::from_u64(1);
        assert!(
            !verify_one_round(&bogus_root_current, &root_next, x, beta, &query),
            "verification must fail immediately if the current root doesn't match"
        );
    }

    #[test]
    #[allow(unused_assignments)]
    fn full_protocol_honest_proof_verifies() {
        let w = omega8();
        let mut domain = negation_closed_domain(w, 8);
        // Extend to a slightly bigger domain (16 points) so there's
        // more than one fold round to exercise the multi-round driver.
        // We rebuild from scratch with n=16 instead of reusing omega8.
        let g16 = {
            let base = F::from_u64(31);
            let exp = (F::ORDER_U64 - 1) / 16;
            base.exp_u64(exp)
        };
        let half = 8;
        let mut d: Vec<F> = (0..half as u64).map(|i| g16.exp_u64(i)).collect();
        let negs: Vec<F> = d.iter().map(|&x| F::ZERO - x).collect();
        d.extend(negs);
        domain = d;

        let coeffs = vec![
            F::from_u64(1),
            F::from_u64(2),
            F::from_u64(3),
            F::from_u64(4),
            F::from_u64(5),
            F::from_u64(6),
            F::from_u64(7),
            F::from_u64(8),
            F::ZERO,
            F::ZERO,
            F::ZERO,
            F::ZERO,
            F::ZERO,
            F::ZERO,
            F::ZERO,
            F::ZERO,
        ];
        let evals: Vec<F> = domain
            .iter()
            .map(|&x| Radix2Interpolator::evaluate_coeffs(&coeffs, x))
            .collect();

        let num_queries = 5;

        let mut prover_challenger = fresh_challenger();
        let proof = fri_prove(evals, domain.clone(), &mut prover_challenger, num_queries);

        let mut verifier_challenger = fresh_challenger();
        assert!(
            fri_verify(&domain, &proof, &mut verifier_challenger, num_queries),
            "an honestly generated proof must verify against a freshly-seeded transcript"
        );
    }

    #[test]
    fn full_protocol_tampered_query_opening_fails_verification() {
        let g16 = {
            let base = F::from_u64(31);
            let exp = (F::ORDER_U64 - 1) / 16;
            base.exp_u64(exp)
        };
        let half = 8;
        let mut d: Vec<F> = (0..half as u64).map(|i| g16.exp_u64(i)).collect();
        let negs: Vec<F> = d.iter().map(|&x| F::ZERO - x).collect();
        d.extend(negs);
        let domain = d;

        let coeffs = vec![
            F::from_u64(2),
            F::from_u64(0),
            F::from_u64(1),
            F::from_u64(3),
            F::from_u64(0),
            F::from_u64(0),
            F::from_u64(0),
            F::from_u64(0),
            F::ZERO,
            F::ZERO,
            F::ZERO,
            F::ZERO,
            F::ZERO,
            F::ZERO,
            F::ZERO,
            F::ZERO,
        ];
        let evals: Vec<F> = domain
            .iter()
            .map(|&x| Radix2Interpolator::evaluate_coeffs(&coeffs, x))
            .collect();

        let num_queries = 4;
        let mut prover_challenger = fresh_challenger();
        let mut proof = fri_prove(evals, domain.clone(), &mut prover_challenger, num_queries);

        // Tamper with one opening in one query's first round.
        proof.query_proofs[0][0].opening_x.leaf_value = F::from_u64(7777777);

        let mut verifier_challenger = fresh_challenger();
        assert!(
            !fri_verify(&domain, &proof, &mut verifier_challenger, num_queries),
            "a tampered query opening must cause verification to fail"
        );
    }

    #[test]
    fn full_protocol_tampered_final_value_fails_verification() {
        let domain = negation_closed_domain(omega8(), 8);
        let coeffs = vec![
            F::from_u64(7),
            F::from_u64(2),
            F::ZERO,
            F::ZERO,
            F::ZERO,
            F::ZERO,
            F::ZERO,
            F::ZERO,
        ];
        let evals: Vec<F> = domain
            .iter()
            .map(|&x| Radix2Interpolator::evaluate_coeffs(&coeffs, x))
            .collect();
        let mut prover_challenger = fresh_challenger();
        let mut proof = fri_prove(evals, domain.clone(), &mut prover_challenger, 4);
        proof.commitment.final_value += F::ONE;

        assert!(!fri_verify(&domain, &proof, &mut fresh_challenger(), 4));
    }

    #[test]
    fn full_protocol_missing_authentication_path_fails_verification() {
        let domain = negation_closed_domain(omega8(), 8);
        let coeffs = vec![
            F::from_u64(7),
            F::from_u64(2),
            F::ZERO,
            F::ZERO,
            F::ZERO,
            F::ZERO,
            F::ZERO,
            F::ZERO,
        ];
        let evals: Vec<F> = domain
            .iter()
            .map(|&x| Radix2Interpolator::evaluate_coeffs(&coeffs, x))
            .collect();
        let mut prover_challenger = fresh_challenger();
        let mut proof = fri_prove(evals, domain.clone(), &mut prover_challenger, 4);
        proof.query_proofs[0][0].opening_x.proof.clear();

        assert!(!fri_verify(&domain, &proof, &mut fresh_challenger(), 4));
    }

    #[test]
    fn full_protocol_wrong_query_indices_fail_verification() {
        let g16 = {
            let base = F::from_u64(31);
            let exp = (F::ORDER_U64 - 1) / 16;
            base.exp_u64(exp)
        };
        let half = 8;
        let mut d: Vec<F> = (0..half as u64).map(|i| g16.exp_u64(i)).collect();
        let negs: Vec<F> = d.iter().map(|&x| F::ZERO - x).collect();
        d.extend(negs);
        let domain = d;

        let coeffs = vec![
            F::from_u64(1),
            F::from_u64(1),
            F::from_u64(1),
            F::from_u64(1),
            F::from_u64(0),
            F::from_u64(0),
            F::from_u64(0),
            F::from_u64(0),
            F::ZERO,
            F::ZERO,
            F::ZERO,
            F::ZERO,
            F::ZERO,
            F::ZERO,
            F::ZERO,
            F::ZERO,
        ];
        let evals: Vec<F> = domain
            .iter()
            .map(|&x| Radix2Interpolator::evaluate_coeffs(&coeffs, x))
            .collect();

        let num_queries = 4;
        let mut prover_challenger = fresh_challenger();
        let mut proof = fri_prove(evals, domain.clone(), &mut prover_challenger, num_queries);

        // A malicious prover swaps in a different (but still in-range)
        // query index than the one the transcript actually committed to.
        proof.query_indices[0] = (proof.query_indices[0] + 1) % 8;

        let mut verifier_challenger = fresh_challenger();
        assert!(!fri_verify(&domain, &proof, &mut verifier_challenger, num_queries),
            "substituting a different query index than the transcript-derived one must fail verification");
    }
}
#[cfg(test)]
mod transcript_binding_tests {
    //! Pins the FRI transcript absorption ORDER, which is the property the
    //! two-chain design question (Aria, 2026-12-17) turns on.
    //!
    //! Claim under test: in the single-chain implementation, `beta_r` depends on
    //! `roots[0..=r]` and on nothing later. That is what makes a challenge
    //! demonstrably bound to the layers committed before it. A design that
    //! absorbs roots after sampling, or absorbs a later root early, would break
    //! this property and is exactly what a two-chain schedule must not do.
    use super::*;
    use p3_baby_bear::default_babybear_poseidon2_16;
    use p3_challenger::{CanSampleBits, ResamplingError};
    use p3_symmetric::MerkleCap;

    /// Records every `sample()` while delegating everything to a real challenger.
    struct RecordingChallenger {
        inner: Challenger,
        samples: Vec<BabyBear>,
        uniform_samples: Vec<usize>,
    }

    impl RecordingChallenger {
        fn new() -> Self {
            Self {
                inner: Challenger::new(default_babybear_poseidon2_16()),
                samples: Vec::new(),
                uniform_samples: Vec::new(),
            }
        }
    }

    impl CanObserve<BabyBear> for RecordingChallenger {
        fn observe(&mut self, value: BabyBear) {
            self.inner.observe(value);
        }
    }

    impl CanObserve<[BabyBear; 8]> for RecordingChallenger {
        fn observe(&mut self, value: [BabyBear; 8]) {
            self.inner.observe(value);
        }
    }

    impl CanObserve<MerkleCap<BabyBear, [BabyBear; 8]>> for RecordingChallenger {
        fn observe(&mut self, value: MerkleCap<BabyBear, [BabyBear; 8]>) {
            self.inner.observe(value);
        }
    }

    impl CanSample<BabyBear> for RecordingChallenger {
        fn sample(&mut self) -> BabyBear {
            let v = self.inner.sample();
            self.samples.push(v);
            v
        }
    }

    impl CanSampleBits<usize> for RecordingChallenger {
        fn sample_bits(&mut self, bits: usize) -> usize {
            self.inner.sample_bits(bits)
        }
    }

    impl CanSampleUniformBits<BabyBear> for RecordingChallenger {
        fn sample_uniform_bits<const RESAMPLE: bool>(
            &mut self,
            bits: usize,
        ) -> Result<usize, ResamplingError> {
            let index = self.inner.sample_uniform_bits::<RESAMPLE>(bits)?;
            self.uniform_samples.push(index);
            Ok(index)
        }
    }

    impl FieldChallenger<BabyBear> for RecordingChallenger {}

    fn honest_proof(height: usize, num_queries: usize) -> (Vec<BabyBear>, Vec<BabyBear>, FriProof) {
        // A small negation-closed domain, as the rest of this module's tests use.
        let n = height;
        let log_n = n.trailing_zeros() as usize;
        let w = {
            let g = BabyBear::from_u64(31);
            g.exp_u64((BabyBear::ORDER_U64 - 1) / n as u64)
        };
        let mut domain: Vec<BabyBear> = (0..(n / 2) as u64).map(|i| w.exp_u64(i)).collect();
        let negs: Vec<BabyBear> = domain.iter().map(|&x| BabyBear::ZERO - x).collect();
        domain.extend(negs);
        assert_eq!(domain.len(), n);
        let _ = log_n;

        let mut state = 0xC0FFEEu64;
        let evals: Vec<BabyBear> = (0..n)
            .map(|_| {
                state = state
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                BabyBear::from_u64((state >> 33) % 2013265921)
            })
            .collect();

        let mut prover_ch = Challenger::new(default_babybear_poseidon2_16());
        let proof = fri_prove(evals.clone(), domain.clone(), &mut prover_ch, num_queries);
        (evals, domain, proof)
    }

    /// Returns a cap identical to `cap` but with the first coordinate of its first
    /// digest incremented. `MerkleCap` has no `IndexMut`, so it is rebuilt.
    fn bump_digest(cap: &MerkleCap<BabyBear, [BabyBear; 8]>) -> MerkleCap<BabyBear, [BabyBear; 8]> {
        let mut digests: Vec<[BabyBear; 8]> = cap.as_ref().to_vec();
        digests[0][0] += BabyBear::ONE;
        MerkleCap::new(digests)
    }

    fn betas_under(domain: &[BabyBear], proof: &FriProof, num_queries: usize) -> Vec<BabyBear> {
        let mut rec = RecordingChallenger::new();
        let _ = fri_verify(domain, proof, &mut rec, num_queries);
        let rounds = domain.len().trailing_zeros() as usize;
        rec.samples[..rounds].to_vec()
    }

    #[test]
    fn each_beta_depends_on_exactly_the_root_prefix() {
        let (_, domain, proof) = honest_proof(8, 2);
        let rounds = domain.len().trailing_zeros() as usize;
        assert!(
            rounds >= 2,
            "need at least two fold rounds for a meaningful ordering test"
        );

        let baseline = betas_under(&domain, &proof, 2);

        for k in 0..=rounds {
            // FriProof is not Clone; the prover is deterministic, so a fresh proof
            // from the same inputs is byte-identical. Asserted, not assumed.
            let (_, domain_b, mut mutated) = honest_proof(8, 2);
            assert_eq!(
                betas_under(&domain_b, &mutated, 2),
                baseline,
                "prover not deterministic"
            );
            mutated.commitment.roots[k] = bump_digest(&mutated.commitment.roots[k]);
            let got = betas_under(&domain, &mutated, 2);

            // Rounds strictly before k must be untouched: those betas were drawn
            // before root k was ever absorbed.
            for r in 0..k.min(rounds) {
                assert_eq!(
                    got[r], baseline[r],
                    "beta_{r} changed when only roots[{k}] was mutated, so it is \
                     absorbing a root that comes later in the schedule"
                );
            }
            // Rounds at and after k must change: the mutated root is in their prefix.
            for r in k..rounds {
                assert_ne!(
                    got[r], baseline[r],
                    "beta_{r} did NOT change when roots[{k}] was mutated, so the \
                     challenge is not bound to that commitment"
                );
            }
        }
    }

    #[test]
    fn query_indices_depend_on_the_whole_root_chain() {
        let (_, domain, proof) = honest_proof(8, 2);
        let rounds = domain.len().trailing_zeros() as usize;

        let mut rec = RecordingChallenger::new();
        let _ = fri_verify(&domain, &proof, &mut rec, 2);
        let baseline = rec.uniform_samples.clone();
        assert_eq!(
            baseline.len(),
            2,
            "expected one exact-uniform bit sample per query"
        );

        let (_, domain_b, mut mutated) = honest_proof(8, 2);
        assert_eq!(
            betas_under(&domain_b, &mutated, 2),
            betas_under(&domain, &proof, 2)
        );
        mutated.commitment.roots[rounds] = bump_digest(&mutated.commitment.roots[rounds]);
        let mut rec2 = RecordingChallenger::new();
        let _ = fri_verify(&domain_b, &mutated, &mut rec2, 2);

        assert_ne!(
            rec2.uniform_samples, baseline,
            "query-index draws must depend on the final root"
        );
    }

    #[test]
    fn unbounded_query_indices_use_rejection_backed_uniform_bits() {
        let (_, domain, proof) = honest_proof(16, 8);
        let mut verifier = RecordingChallenger::new();
        assert!(fri_verify(&domain, &proof, &mut verifier, 8));
        assert_eq!(
            verifier.uniform_samples, proof.query_indices,
            "profile-bound unbounded FRI must derive indices through sample_uniform_bits"
        );
        assert!(
            verifier.uniform_samples.iter().all(|&i| i < domain.len()),
            "uniform bit sampling must stay inside the power-of-two query domain"
        );
    }

    #[test]
    fn bounded_query_indices_use_rejection_backed_uniform_bits() {
        let n = 16usize;
        let omega = {
            let g = BabyBear::from_u64(31);
            g.exp_u64((BabyBear::ORDER_U64 - 1) / n as u64)
        };
        let mut coeffs = vec![
            BabyBear::ONE,
            BabyBear::from_u64(2),
            BabyBear::from_u64(3),
            BabyBear::from_u64(4),
        ];
        coeffs.resize(n, BabyBear::ZERO);
        let evals = Radix2Interpolator::fft(&coeffs, omega);
        let domain: Vec<BabyBear> = (0..n as u64).map(|i| omega.exp_u64(i)).collect();

        let mut prover = Challenger::new(default_babybear_poseidon2_16());
        let proof = fri_prove_bounded(evals, domain.clone(), &mut prover, 8, 8, 8);

        let mut verifier = RecordingChallenger::new();
        assert!(fri_verify_bounded(&domain, &proof, &mut verifier, 8, 8, 8,));
        assert_eq!(
            verifier.uniform_samples, proof.query_indices,
            "bounded verifier must derive each index through sample_uniform_bits"
        );
        assert!(
            verifier.uniform_samples.iter().all(|&i| i < n),
            "uniform bit sampling must stay inside the power-of-two query domain"
        );
    }

    #[test]
    fn beta_count_matches_fold_rounds_for_every_height() {
        for height in [4usize, 8, 16, 32] {
            let (_, domain, proof) = honest_proof(height, 1);
            let rounds = height.trailing_zeros() as usize;
            let mut rec = RecordingChallenger::new();
            let ok = fri_verify(&domain, &proof, &mut rec, 1);
            assert!(ok, "honest proof of height {height} must verify");
            assert_eq!(
                rec.samples.len(),
                rounds,
                "height {height}: expected {rounds} beta field samples"
            );
            assert_eq!(
                rec.uniform_samples.len(),
                1,
                "height {height}: expected one exact-uniform query-index draw"
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Degree-bounded FRI (condition D)
//
// The protocol above folds every layer down to a single leaf and checks only
// fold consistency. Those checks hold for every genuine polynomial, and the
// verifier owns no degree parameter, so the degree claim is the producer's and
// nothing in the protocol contradicts it. The bounded variant below makes the
// degree bound explicit and verifier-owned:
//
// - the verifier supplies `terminal_len = 2^k`, the claimed degree bound;
// - the fold depth is derived from that bound, `log2(n) - k`, never from `n`;
// - the terminal layer must have exactly `terminal_len` leaves, so a prover
//   cannot fold past the bound it claims;
// - a terminal layer of `2^k` leaves is a complete evaluation set for a
//   degree `< 2^k` polynomial, so the claim is at least well-posed.
//
// What this does and does not buy is stated at the call site: the structural
// bound is now enforced; the probabilistic strength still comes from the
// blowup factor `n / 2^k` and the query count, which the caller must choose
// against a stated error target.
// ---------------------------------------------------------------------------

/// A FRI proof whose fold depth is set by a claimed degree bound.
///
/// `Clone` is derived so transport codecs can re-encode a proof without
/// consuming it. Deriving it changes no behaviour.
#[derive(Clone)]
pub struct BoundedFriProof {
    /// One root per layer, ending with the terminal layer's root.
    pub roots: Vec<Commitment>,
    /// Leaf count of the terminal layer, `2^k`.
    pub terminal_len: usize,
    /// Coefficients of the terminal polynomial, low to high. The prover
    /// supplies this so the verifier can recompute the whole terminal layer
    /// from it; it must have at most `terminal_coeff_bound(degree_bound,
    /// rounds)` entries, and its evaluations over the terminal domain must
    /// reproduce the committed terminal root exactly.
    pub terminal_coeffs: Vec<BabyBear>,
    /// `query_proofs[q][r]` is fold round `r` for query `q`.
    pub query_proofs: Vec<Vec<FriQueryRound>>,
    pub query_indices: Vec<usize>,
}

/// FRI with an explicit terminal layer size.
///
/// Folds `log2(evals.len()) - log2(terminal_len)` times and commits each layer,
/// including the terminal one. The terminal layer is a complete evaluation set
/// over a domain of size `terminal_len`, so the proof's claim is "the committed
/// polynomial is close to one of degree `< terminal_len`".
/// Maximum coefficient count of the terminal polynomial for a claim of
/// `deg < degree_bound` after `rounds` binary folds:
/// `floor((degree_bound - 1) / 2^rounds) + 1`.
///
/// This is the terminal *polynomial* length. It is **not** the terminal
/// *evaluation* length (`domain.len() >> rounds`); the two coincide only in
/// the degenerate no-fold case, and treating them as the same quantity is what
/// leaves the degree claim unenforced.
pub fn terminal_coeff_bound(degree_bound: usize, rounds: usize) -> usize {
    if degree_bound == 0 {
        return 0;
    }
    // Shifting a `usize` by at least its bit width is an overflow panic in debug
    // builds. For any `rounds` at or above the word size the shift result is 0,
    // so the coefficient count is exactly 1.
    if rounds >= usize::BITS as usize {
        return 1;
    }
    ((degree_bound - 1) >> rounds) + 1
}

/// The degree bound the verifier **actually** enforces after `rounds` binary
/// folds, as an exclusive upper bound: acceptance means `deg < this`.
///
/// `terminal_coeff_bound` bounds the terminal *polynomial*; unfolding maps a
/// terminal polynomial of degree `t` back to an original degree anywhere in
/// `[2^rounds * t, 2^rounds * (t + 1) - 1]`. So the largest original degree the
/// verifier can be forced to accept is
///
/// ```text
/// 2^rounds * terminal_coeff_bound(D, rounds) - 1
/// ```
///
/// and the exclusive bound is `2^rounds * terminal_coeff_bound(D, rounds)`.
///
/// **Exactness.** `terminal_coeff_bound(D, r) == ceil(D / 2^r)`, so
///
/// ```text
/// effective_degree_bound(D, r) == D  <=>  2^r * ceil(D / 2^r) == D  <=>  2^r | D
/// ```
///
/// When `2^r` does not divide `D`, the verifier silently accepts up to
/// `2^r - 1` degrees above the stated claim. That slack is invisible in the
/// terminal coefficient count, so it must be closed here or stated as a term in
/// the soundness target.
/// Saturates at `usize::MAX` when the mathematical bound does not fit in a
/// `usize`. Saturation is a reporting convenience for an unbounded quantity, so
/// **do not decide exactness from this value**: a saturated product can land
/// back on the claimed bound and read as exact when it is not. Use
/// [`terminal_bound_is_exact`], which tests divisibility directly.
pub fn effective_degree_bound(degree_bound: usize, rounds: usize) -> usize {
    if degree_bound == 0 {
        return 0;
    }
    let coeffs = terminal_coeff_bound(degree_bound, rounds);
    if coeffs == 0 {
        return 0;
    }
    if rounds >= usize::BITS as usize {
        return usize::MAX;
    }
    coeffs.saturating_mul(1usize << rounds)
}

/// Whether the enforced bound equals the claimed bound at this shape.
///
/// True exactly when `2^rounds` divides `degree_bound`. See
/// [`effective_degree_bound`] for the derivation.
pub fn terminal_bound_is_exact(degree_bound: usize, rounds: usize) -> bool {
    if degree_bound == 0 {
        return false;
    }
    // `2^rounds | D` is exactly `v2(D) >= rounds`, with no product to overflow.
    // A fold count at or above the word size cannot divide a nonzero `usize`.
    if rounds >= usize::BITS as usize {
        return false;
    }
    (degree_bound.trailing_zeros() as usize) >= rounds
}

/// The largest fold count at or below `max_rounds` that keeps the terminal
/// degree bound exact, i.e. `min(max_rounds, v2(degree_bound))` where `v2` is
/// the 2-adic valuation (the number of trailing zero bits).
///
/// For a power-of-two degree bound `2^k` this is `min(max_rounds, k)`, so a
/// blowup of at most `2^k` costs nothing.
pub fn exact_fold_rounds(degree_bound: usize, max_rounds: usize) -> usize {
    if degree_bound == 0 {
        return 0;
    }
    (degree_bound.trailing_zeros() as usize).min(max_rounds)
}

/// The smallest terminal layer length that both covers a `deg < degree_bound`
/// claim and keeps the terminal bound exact.
///
/// The terminal layer is a complete evaluation set for a polynomial of degree
/// below its length, so it must be at least `degree_bound`. It must also be at
/// least `evals_len >> v2(degree_bound)`, otherwise the fold count exceeds the
/// 2-adic valuation of the bound and the verifier accepts degrees above the
/// claim. The result is
///
/// ```text
/// max(next_power_of_two(degree_bound) capped at evals_len,
///     evals_len >> v2(degree_bound))
/// ```
///
/// clamped to `[2, evals_len]`. The first term covers the claim: a terminal
/// layer must be a complete evaluation set for a polynomial of degree below its
/// length, so a non-power-of-two bound is rounded **up** to the next power of
/// two. The second term is the exactness requirement, and it dominates whenever
/// `v2(degree_bound)` is small.
///
/// For a power-of-two bound `2^k` and blowup `n / 2^k <= 2^k` this returns
/// `2^k` unchanged, so the ordinary shape is preserved. It grows when the
/// blowup exceeds the bound, which is the regime where the bound would otherwise
/// be slack.
///
/// **Consequence for non-power-of-two bounds.** Exactness permits exactly
/// `v2(D)` folds, so a bound with low 2-adic valuation cannot be folded at all:
/// an odd `D` yields `terminal_len = evals_len` and zero folds. That is correct,
/// not a defect, and it is a concrete argument for stating degree bounds as
/// powers of two.
pub fn exact_terminal_len(evals_len: usize, degree_bound: usize) -> usize {
    if evals_len < 2 {
        return evals_len.max(1);
    }
    if degree_bound == 0 {
        return 2;
    }
    // `next_power_of_two()` panics above 2^(BITS-1); an extreme public input is
    // clamped to the domain rather than rounded.
    let cover = degree_bound
        .checked_next_power_of_two()
        .unwrap_or(evals_len)
        .min(evals_len);
    let shrink = degree_bound.trailing_zeros() as usize;
    let by_bound = if shrink >= usize::BITS as usize {
        1
    } else {
        evals_len >> shrink
    };
    by_bound.max(cover).min(evals_len).max(2)
}

pub fn fri_prove_bounded(
    evals: Vec<BabyBear>,
    domain: Vec<BabyBear>,
    challenger: &mut Challenger,
    num_queries: usize,
    terminal_len: usize,
    degree_bound: usize,
) -> BoundedFriProof {
    let n = evals.len();
    assert!(
        n.is_power_of_two(),
        "evaluation count must be a power of two"
    );
    assert_eq!(domain.len(), n, "domain length must equal evaluation count");
    assert!(
        is_canonical_domain(&domain),
        "bounded FRI requires the canonical natural-order two-adic domain"
    );
    assert!(num_queries > 0, "bounded FRI requires at least one query");
    assert!(
        terminal_len.is_power_of_two() && terminal_len >= 2 && terminal_len <= n,
        "terminal layer must be a power of two, at least 2, and no larger than the domain"
    );
    assert!(
        degree_bound >= 1 && degree_bound <= n,
        "the claimed degree bound must be at least 1 and no larger than the domain"
    );

    let rounds = n.trailing_zeros() as usize - terminal_len.trailing_zeros() as usize;
    assert!(
        terminal_bound_is_exact(degree_bound, rounds),
        "degree_bound {degree_bound} with {rounds} folds enforces deg < {} instead of \
         deg < {degree_bound}: 2^{rounds} does not divide {degree_bound}. Use \
         exact_terminal_len({n}, {degree_bound}) to pick a terminal layer that keeps the \
         bound exact",
        effective_degree_bound(degree_bound, rounds)
    );
    let max_terminal_coeffs = terminal_coeff_bound(degree_bound, rounds);

    let mut current_evals = evals;
    let mut current_domain = domain;
    let mut roots = Vec::with_capacity(rounds + 1);
    let mut trees = Vec::with_capacity(rounds + 1);

    observe_fri_profile(
        challenger,
        true,
        &current_domain,
        terminal_len,
        degree_bound,
        num_queries,
    );
    let initial_tree = MerkleTree::build(current_evals.clone());
    let initial_root = initial_tree.root();
    challenger.observe(initial_root.clone());
    roots.push(initial_root);
    trees.push(initial_tree);

    for _ in 0..rounds {
        let beta: BabyBear = challenger.sample();
        current_evals = fri_fold_step(&current_evals, &current_domain, beta);
        current_domain = fold_domain(&current_domain);

        let tree = MerkleTree::build(current_evals.clone());
        let root = tree.root();
        challenger.observe(root.clone());
        roots.push(root);
        trees.push(tree);
    }

    assert_eq!(
        current_evals.len(),
        terminal_len,
        "the fold chain must end at the claimed terminal layer"
    );

    // Terminal polynomial: interpolate the terminal layer and keep only the
    // coefficients the verifier's degree bound allows. An in-bound input has
    // zero coefficients above that bound, so truncation is lossless and the
    // verifier's recomputation reproduces the committed terminal layer. An
    // out-of-bound input loses its high coefficients here, and the verifier's
    // recomputation then cannot reproduce the committed terminal root.
    let terminal_omega = current_domain[1];
    let mut terminal_coeffs = Radix2Interpolator::ifft(&current_evals, terminal_omega);
    terminal_coeffs.truncate(max_terminal_coeffs);

    let initial_leaf_count = trees[0].leaves.len();
    let query_bits = initial_leaf_count.trailing_zeros() as usize;
    let mut query_indices = Vec::with_capacity(num_queries);
    let mut query_proofs = Vec::with_capacity(num_queries);
    // Version the bounded query sampler and use rejection-backed uniform bits.
    // The legacy FRI API retains its v1 field-modulo mapping for compatibility.
    challenger.observe(BabyBear::from_u64(0x4652_4955)); // "FRIU"
    for _ in 0..num_queries {
        let index = challenger
            .sample_uniform_bits::<true>(query_bits)
            .expect("a supported power-of-two FRI domain has uniform BabyBear bits");
        query_indices.push(index);
        let mut rounds_for_this_query = Vec::with_capacity(rounds);
        for r in 0..rounds {
            rounds_for_this_query.push(fri_query_round(&trees[r], &trees[r + 1], index));
        }
        query_proofs.push(rounds_for_this_query);
    }

    BoundedFriProof {
        roots,
        terminal_len,
        terminal_coeffs,
        query_proofs,
        query_indices,
    }
}

/// Verify a [`BoundedFriProof`] against a verifier-owned terminal layer size.
///
/// The round count is derived from `terminal_len`, not from the domain, so a
/// proof folded past the claimed bound is rejected as a shape mismatch rather
/// than accepted as a stronger claim.
/// On success returns the reconstructed terminal evaluation vector. At zero
/// folding rounds that vector is the whole codeword and has just been matched
/// against `roots[0]`, so a caller may use it as the authenticated quotient
/// evaluations. At one or more rounds it is the folded terminal layer and must
/// not be treated as the codeword.
pub fn fri_verify_bounded_terminal<C>(
    domain: &[BabyBear],
    proof: &BoundedFriProof,
    challenger: &mut C,
    num_queries: usize,
    terminal_len: usize,
    degree_bound: usize,
) -> Option<Vec<BabyBear>>
where
    C: FieldChallenger<BabyBear>
        + CanObserve<[BabyBear; 8]>
        + CanObserve<Commitment>
        + CanSampleUniformBits<BabyBear>,
{
    let initial_leaf_count = domain.len();
    if num_queries == 0
        || initial_leaf_count < 2
        || !initial_leaf_count.is_power_of_two()
        || !is_canonical_domain(domain)
    {
        return None;
    }
    if !terminal_len.is_power_of_two()
        || terminal_len < 2
        || terminal_len > initial_leaf_count
        || proof.terminal_len != terminal_len
    {
        return None;
    }

    if degree_bound == 0 || degree_bound > initial_leaf_count {
        return None;
    }

    let rounds =
        initial_leaf_count.trailing_zeros() as usize - terminal_len.trailing_zeros() as usize;
    // Close the rounding slack: refuse a shape whose enforced bound is not the
    // claimed bound. Without this the verifier accepts up to 2^rounds - 1
    // degrees above the claim whenever 2^rounds does not divide degree_bound.
    if !terminal_bound_is_exact(degree_bound, rounds) {
        return None;
    }
    let max_terminal_coeffs = terminal_coeff_bound(degree_bound, rounds);
    if max_terminal_coeffs == 0 || proof.terminal_coeffs.len() > max_terminal_coeffs {
        return None;
    }
    if proof.roots.len() != rounds + 1
        || proof.query_indices.len() != num_queries
        || proof.query_proofs.len() != num_queries
    {
        return None;
    }

    observe_fri_profile(
        challenger,
        true,
        domain,
        terminal_len,
        degree_bound,
        num_queries,
    );
    challenger.observe(proof.roots[0].clone());
    let mut betas = Vec::with_capacity(rounds);
    for r in 0..rounds {
        let beta: BabyBear = challenger.sample();
        betas.push(beta);
        challenger.observe(proof.roots[r + 1].clone());
    }

    let mut domains = Vec::with_capacity(rounds + 1);
    let mut current_domain = domain.to_vec();
    domains.push(current_domain.clone());
    for _ in 0..rounds {
        current_domain = fold_domain(&current_domain);
        domains.push(current_domain.clone());
    }
    if domains[rounds].len() != terminal_len {
        return None;
    }

    // Condition D — terminal degree binding. The terminal layer must be
    // exactly the evaluation of a polynomial whose coefficient count the
    // verifier bounds. Recomputing the whole terminal vector and comparing
    // roots makes this a deterministic check rather than a sampled one: a
    // terminal layer that is not low-degree cannot reproduce the committed
    // root, whatever the prover claims.
    let recomputed = {
        let terminal_domain = &domains[rounds];
        let mut padded = proof.terminal_coeffs.clone();
        padded.resize(terminal_len, BabyBear::ZERO);
        let recomputed = Radix2Interpolator::fft(&padded, terminal_domain[1]);
        if MerkleTree::build(recomputed.clone()).root() != proof.roots[rounds] {
            return None;
        }
        recomputed
    };

    // Version the bounded sampler independently of legacy FRI v1.
    challenger.observe(BabyBear::from_u64(0x4652_4955)); // "FRIU"
    let query_bits = initial_leaf_count.trailing_zeros() as usize;
    for q in 0..num_queries {
        let expected_index = challenger.sample_uniform_bits::<true>(query_bits).ok()?;
        if proof.query_indices[q] != expected_index {
            return None;
        }
        if proof.query_proofs[q].len() != rounds {
            return None;
        }
        for r in 0..rounds {
            let half = domains[r].len() / 2;
            if half == 0 {
                return None;
            }
            let expected_x_index = proof.query_indices[q] % half;
            let context = FriQueryRoundContext {
                roots: (&proof.roots[r], &proof.roots[r + 1]),
                leaf_counts: (domains[r].len(), domains[r + 1].len()),
                expected_indices: [expected_x_index, expected_x_index + half, expected_x_index],
                x: domains[r][expected_x_index],
                beta: betas[r],
            };
            if !verify_fri_query_round(&context, &proof.query_proofs[q][r]) {
                return None;
            }
        }
    }

    Some(recomputed)
}

/// Verify a bounded FRI proof, discarding the reconstructed terminal layer.
pub fn fri_verify_bounded<C>(
    domain: &[BabyBear],
    proof: &BoundedFriProof,
    challenger: &mut C,
    num_queries: usize,
    terminal_len: usize,
    degree_bound: usize,
) -> bool
where
    C: FieldChallenger<BabyBear>
        + CanObserve<[BabyBear; 8]>
        + CanObserve<Commitment>
        + CanSampleUniformBits<BabyBear>,
{
    fri_verify_bounded_terminal(
        domain,
        proof,
        challenger,
        num_queries,
        terminal_len,
        degree_bound,
    )
    .is_some()
}

/// Structural tests for the degree-bounded variant.
///
/// These test what the bounded protocol actually enforces: the fold depth
/// follows the verifier's `terminal_len`, the terminal layer has that many
/// leaves, and a proof folded past the bound is refused. They do NOT test a
/// degree violation, because fold consistency holds for every genuine
/// polynomial; the degree claim's strength is a separate, quantified matter.
#[cfg(test)]
mod bounded_tests {
    use super::*;
    use crate::fft::Radix2Interpolator;
    use p3_baby_bear::{default_babybear_poseidon2_16, BabyBear};
    use p3_field::PrimeCharacteristicRing;

    fn challenger() -> Challenger {
        Challenger::new(default_babybear_poseidon2_16())
    }

    fn root_of_unity(n: usize) -> BabyBear {
        let g = BabyBear::from_u64(31);
        g.exp_u64((BabyBear::ORDER_U64 - 1) / n as u64)
    }

    /// Evaluations of a degree-`deg` polynomial over an `n`-point two-adic
    /// domain, in the natural order the fold pairing requires.
    fn evals_of(deg: usize, n: usize) -> (Vec<BabyBear>, Vec<BabyBear>) {
        let mut coeffs: Vec<BabyBear> = (0..=deg)
            .map(|i| BabyBear::from_u64((i as u64 % 5) + 1))
            .collect();
        coeffs.resize(n, BabyBear::ZERO);
        let omega = root_of_unity(n);
        let evals = Radix2Interpolator::fft(&coeffs, omega);
        let domain = (0..n as u64).map(|i| omega.exp_u64(i)).collect();
        (evals, domain)
    }

    #[test]
    fn round_trip_accepts_at_the_claimed_terminal_layer() {
        // Only shapes whose fold count divides the bound. (16, 2) and (32, 4)
        // were previously in this list and were slack: 2^3 does not divide 2,
        // and 2^3 does not divide 4, so the verifier accepted degrees above the
        // claim. They are now refused at the parameter level.
        for (n, terminal) in [(16usize, 4usize), (16, 8), (32, 8), (64, 8), (64, 16)] {
            let (evals, domain) = evals_of(3, n);
            let mut pch = challenger();
            let proof = fri_prove_bounded(evals, domain.clone(), &mut pch, 8, terminal, terminal);
            assert_eq!(
                proof.roots.len(),
                n.trailing_zeros() as usize - terminal.trailing_zeros() as usize + 1,
                "fold depth must follow the claimed bound, not the domain"
            );
            let mut vch = challenger();
            assert!(
                fri_verify_bounded(&domain, &proof, &mut vch, 8, terminal, terminal),
                "honest bounded proof rejected at n={n} terminal={terminal}"
            );
        }
    }

    #[test]
    fn verifier_rejects_a_proof_folded_past_the_claimed_bound() {
        let (evals, domain) = evals_of(3, 16);
        let mut pch = challenger();
        // Exact shape: 1 fold, bound 8, 2^1 divides 8.
        let proof = fri_prove_bounded(evals, domain.clone(), &mut pch, 8, 8, 8);
        let mut vch = challenger();
        // Verifier demands a terminal layer of 16: the shape no longer matches.
        assert!(
            !fri_verify_bounded(&domain, &proof, &mut vch, 8, 16, 16),
            "a proof folded past the claimed bound must be refused"
        );
    }

    #[test]
    fn verifier_rejects_a_tampered_terminal_len_field() {
        let (evals, domain) = evals_of(3, 16);
        let mut pch = challenger();
        let mut proof = fri_prove_bounded(evals, domain.clone(), &mut pch, 8, 4, 4);
        proof.terminal_len = 2;
        let mut vch = challenger();
        assert!(!fri_verify_bounded(&domain, &proof, &mut vch, 8, 4, 4));
    }

    #[test]
    fn verifier_rejects_a_tampered_terminal_root() {
        let (evals, domain) = evals_of(3, 16);
        let mut pch = challenger();
        let mut proof = fri_prove_bounded(evals, domain.clone(), &mut pch, 8, 4, 4);
        let last = proof.roots.len() - 1;
        let mut other_leaves = vec![BabyBear::from_u64(7); 4];
        other_leaves[0] += BabyBear::ONE;
        let other_tree = MerkleTree::build(other_leaves);
        proof.roots[last] = other_tree.root();
        let mut vch = challenger();
        assert!(
            !fri_verify_bounded(&domain, &proof, &mut vch, 8, 4, 4),
            "a substituted terminal root must break verification"
        );
    }

    #[test]
    fn verifier_rejects_an_out_of_range_terminal_len() {
        let (evals, domain) = evals_of(3, 16);
        let mut pch = challenger();
        let proof = fri_prove_bounded(evals, domain.clone(), &mut pch, 8, 4, 4);
        for bad in [0usize, 1, 3, 32] {
            let mut vch = challenger();
            assert!(
                !fri_verify_bounded(&domain, &proof, &mut vch, 8, bad, 4),
                "terminal_len={bad} must be refused"
            );
        }
    }

    // -----------------------------------------------------------------------
    // Condition D: terminal degree binding.
    //
    // The obligation these tests encode: the terminal *evaluation* length is
    // not the terminal *polynomial* length, and the verifier must bound the
    // latter from its own degree parameter and then check the committed
    // terminal layer against it.
    // -----------------------------------------------------------------------

    #[test]
    fn terminal_polynomial_length_is_not_terminal_evaluation_length() {
        // Adjudicated example: N = 128, claim deg < 16, 3 folds.
        assert_eq!(terminal_coeff_bound(16, 3), 2);
        assert_ne!(terminal_coeff_bound(16, 3), 16);
        // The two coincide only in the degenerate no-fold case.
        assert_eq!(terminal_coeff_bound(16, 0), 16);
        // Monotone in the fold count, and never zero for a live bound.
        assert!(terminal_coeff_bound(16, 5) <= terminal_coeff_bound(16, 3));
        assert_eq!(terminal_coeff_bound(1, 4), 1);
        assert_eq!(terminal_coeff_bound(0, 4), 0);
    }

    #[test]
    fn honest_boundary_degree_is_accepted() {
        // deg == D - 1 sits exactly on the claimed bound.
        // terminal is the terminal layer length; it must be large enough that
        // 2^rounds divides degree_bound. (32, 3, 4) was slack and is now (32, 3, 8).
        for (n, d, terminal) in [(128usize, 15usize, 16usize), (64, 7, 8), (32, 3, 8)] {
            let (evals, domain) = evals_of(d, n);
            let mut pch = challenger();
            let proof = fri_prove_bounded(evals, domain.clone(), &mut pch, 8, terminal, d + 1);
            let mut vch = challenger();
            assert!(
                fri_verify_bounded(&domain, &proof, &mut vch, 8, terminal, d + 1),
                "deg {d} under a claim of deg < {} must verify",
                d + 1
            );
        }
    }

    #[test]
    fn terminal_binding_rejects_a_quotient_above_the_bound() {
        // Degrees 100 / 300 / 1000 under a claim of deg < 16. Before the
        // terminal binding these were all accepted; the fold-consistency
        // checks alone cannot see the degree.
        // terminal is exact_terminal_len(n, 16): 16 for n=128 (blowup 8 <= 16),
        // 32 for n=512 and 64 for n=1024, where the blowup exceeds the bound.
        for (n, d, terminal) in [
            (128usize, 100usize, 16usize),
            (512, 300, 32),
            (1024, 1000, 64),
        ] {
            let (evals, domain) = evals_of(d, n);
            let mut pch = challenger();
            let proof = fri_prove_bounded(evals, domain.clone(), &mut pch, 8, terminal, 16);
            let mut vch = challenger();
            assert!(
                !fri_verify_bounded(&domain, &proof, &mut vch, 8, terminal, 16),
                "deg {d} at n={n} must be refused under a claim of deg < 16"
            );
        }
    }

    #[test]
    fn terminal_binding_rejects_a_tampered_terminal_polynomial() {
        let (evals, domain) = evals_of(15, 128);
        let mut pch = challenger();
        let mut proof = fri_prove_bounded(evals, domain.clone(), &mut pch, 8, 16, 16);
        assert!(!proof.terminal_coeffs.is_empty());
        proof.terminal_coeffs[0] += BabyBear::ONE;
        let mut vch = challenger();
        assert!(
            !fri_verify_bounded(&domain, &proof, &mut vch, 8, 16, 16),
            "a mutated terminal coefficient must break the terminal root"
        );
    }

    #[test]
    fn terminal_binding_rejects_an_over_long_terminal_polynomial() {
        let (evals, domain) = evals_of(15, 128);
        let mut pch = challenger();
        let mut proof = fri_prove_bounded(evals, domain.clone(), &mut pch, 8, 16, 16);
        // The verifier's bound is 2 coefficients at this shape; a third
        // coefficient is a claim the verifier never granted.
        while proof.terminal_coeffs.len() < 3 {
            proof.terminal_coeffs.push(BabyBear::ZERO);
        }
        let mut vch = challenger();
        assert!(
            !fri_verify_bounded(&domain, &proof, &mut vch, 8, 16, 16),
            "a terminal polynomial longer than the verifier's bound must be refused"
        );
    }

    #[test]
    fn terminal_binding_refuses_a_vacuous_degree_bound() {
        let (evals, domain) = evals_of(3, 16);
        let mut pch = challenger();
        let proof = fri_prove_bounded(evals, domain.clone(), &mut pch, 8, 4, 4);
        for bad in [0usize, 17, 1_000] {
            let mut vch = challenger();
            assert!(
                !fri_verify_bounded(&domain, &proof, &mut vch, 8, 4, bad),
                "degree_bound={bad} must be refused at n=16"
            );
        }
    }

    #[test]
    fn prover_and_verifier_agree_on_the_terminal_shape() {
        // Both sides derive the fold count, the terminal layer length and the
        // terminal polynomial length from verifier-owned (n, degree_bound).
        for (n, db) in [(16usize, 16usize), (128, 16), (128, 128), (1024, 16)] {
            let (evals, domain) = evals_of(3, n);
            let terminal = exact_terminal_len(n, db);
            let mut pch = challenger();
            let proof = fri_prove_bounded(evals, domain.clone(), &mut pch, 8, terminal, db);
            let rounds = n.trailing_zeros() as usize - terminal.trailing_zeros() as usize;
            assert_eq!(proof.roots.len(), rounds + 1);
            assert!(proof.terminal_coeffs.len() <= terminal_coeff_bound(db, rounds));
            let mut vch = challenger();
            assert!(fri_verify_bounded(
                &domain, &proof, &mut vch, 8, terminal, db
            ));
        }
    }

    // -----------------------------------------------------------------------
    // Exactness of the terminal degree bound (rounding-slack closure).
    //
    // `terminal_coeff_bound(D, r)` bounds the terminal *polynomial*;
    // unfolding maps a terminal polynomial of degree `t` back to an original
    // degree anywhere in `[2^r * t, 2^r * (t + 1) - 1]`. So the exclusive
    // bound the verifier actually enforces is
    //
    //     2^r * terminal_coeff_bound(D, r)
    //
    // and `terminal_coeff_bound(D, r) == ceil(D / 2^r)`, so the enforced bound
    // equals the claimed bound exactly when `2^r` divides `D`.
    //
    // These tests pin that theorem and pin the accepted set at the boundary,
    // which is the property the terminal binding exists to provide.
    // -----------------------------------------------------------------------

    #[test]
    fn terminal_bound_exactness_is_divisibility_of_the_bound_by_the_fold_scale() {
        for db in 1usize..=64 {
            for r in 0usize..=8 {
                let scale = 1usize << r;
                let expected_exact = db % scale == 0;
                assert_eq!(
                    terminal_bound_is_exact(db, r),
                    expected_exact,
                    "exactness of deg < {db} at {r} folds should be {} (2^{r} {} divides {db})",
                    expected_exact,
                    if expected_exact { "" } else { "does not" }
                );
                // The enforced bound must never be below the claim: that would
                // reject honest in-bound polynomials.
                assert!(
                    effective_degree_bound(db, r) >= db,
                    "enforced bound for deg < {db} at {r} folds fell below the claim"
                );
            }
        }
    }

    #[test]
    fn exact_fold_rounds_never_exceeds_the_two_adic_valuation() {
        for db in 1usize..=64 {
            for max_rounds in 0usize..=8 {
                let r = exact_fold_rounds(db, max_rounds);
                assert!(r <= max_rounds);
                assert!(db.trailing_zeros() as usize >= r);
                assert!(
                    terminal_bound_is_exact(db, r),
                    "exact_fold_rounds returned a slack fold count for deg < {db}"
                );
            }
        }
    }

    #[test]
    fn exact_terminal_len_keeps_the_ordinary_shape_when_blowup_within_bound() {
        // Power-of-two bound, blowup <= bound: the terminal layer is the bound.
        for (n, db) in [
            (16usize, 16usize),
            (128, 16),
            (256, 16),
            (64, 8),
            (128, 128),
            (16, 4),
        ] {
            let terminal = exact_terminal_len(n, db);
            assert_eq!(
                terminal, db,
                "n={n} db={db}: ordinary shape should be preserved, got terminal={terminal}"
            );
            let rounds = n.trailing_zeros() as usize - terminal.trailing_zeros() as usize;
            assert!(terminal_bound_is_exact(db, rounds));
        }
    }

    #[test]
    fn exact_terminal_len_grows_the_layer_when_blowup_exceeds_the_bound() {
        // n=1024, db=16: blowup 64 > 16, so 1 << k = 16 would give 6 folds and
        // enforce deg < 64 while claiming deg < 16. The helper must enlarge the
        // terminal layer to 1024 >> 4 = 64 so the fold count stays at 4.
        let terminal = exact_terminal_len(1024, 16);
        assert_eq!(terminal, 64, "expected terminal layer 64, got {terminal}");
        let rounds = 1024usize.trailing_zeros() as usize - terminal.trailing_zeros() as usize;
        assert_eq!(rounds, 4, "fold count must stay at v2(16) = 4");
        assert!(terminal_bound_is_exact(16, rounds));
        assert_eq!(effective_degree_bound(16, rounds), 16);
    }

    #[test]
    fn accepted_set_is_exactly_the_claimed_bound() {
        // The money test: for exact shapes, degree D-1 must verify and degree D
        // must be refused. Every triple here is an exact shape.
        for (n, db, terminal) in [
            (32usize, 4usize, 8usize),
            (64, 8, 8),
            (128, 16, 16),
            (1024, 16, 64),
        ] {
            let rounds = n.trailing_zeros() as usize - terminal.trailing_zeros() as usize;
            assert!(
                terminal_bound_is_exact(db, rounds),
                "test shape n={n} db={db} terminal={terminal} is not exact"
            );

            // deg == db - 1: on the boundary, must be accepted.
            let (evals, domain) = evals_of(db - 1, n);
            let mut pch = challenger();
            let proof = fri_prove_bounded(evals, domain.clone(), &mut pch, 8, terminal, db);
            let mut vch = challenger();
            assert!(
                fri_verify_bounded(&domain, &proof, &mut vch, 8, terminal, db),
                "deg {} must verify under a claim of deg < {db} at n={n}",
                db - 1
            );

            // deg == db: one degree above the claim, must be refused.
            let (evals, domain) = evals_of(db, n);
            let mut pch = challenger();
            let proof = fri_prove_bounded(evals, domain.clone(), &mut pch, 8, terminal, db);
            let mut vch = challenger();
            assert!(
                !fri_verify_bounded(&domain, &proof, &mut vch, 8, terminal, db),
                "deg {db} must be refused under a claim of deg < {db} at n={n}"
            );
        }
    }

    #[test]
    fn previously_slack_shape_now_refuses_degrees_above_the_bound() {
        // Regression pin for the closed defect. Before the exactness guard, the
        // route picked terminal_len = 1 << k = 16 at n = 1024, giving 6 folds.
        // terminal_coeff_bound(16, 6) = 1, so every terminal polynomial was
        // forced constant, and any degree up to 2^6 - 1 = 63 folded to a
        // constant and was accepted under a claim of deg < 16. The enforced
        // bound was 64, not 16: 48 degrees of silent slack.
        let (n, db) = (1024usize, 16usize);
        let old_rounds = n.trailing_zeros() as usize - 16usize.trailing_zeros() as usize;
        assert_eq!(old_rounds, 6);
        assert!(
            !terminal_bound_is_exact(db, old_rounds),
            "the old shape must be recognised as slack"
        );
        assert_eq!(
            effective_degree_bound(db, old_rounds),
            64,
            "the old shape enforced deg < 64 while claiming deg < 16"
        );

        // With the derived terminal layer the same degrees are refused.
        let terminal = exact_terminal_len(n, db);
        for deg in [16usize, 31, 32, 48, 63] {
            let (evals, domain) = evals_of(deg, n);
            let mut pch = challenger();
            let proof = fri_prove_bounded(evals, domain.clone(), &mut pch, 8, terminal, db);
            let mut vch = challenger();
            assert!(
                !fri_verify_bounded(&domain, &proof, &mut vch, 8, terminal, db),
                "deg {deg} was silently accepted under the old shape and must now be refused"
            );
        }
    }

    // --- Public-helper contract regressions (raised in C-DEG engineering review) ---

    #[test]
    fn terminal_bound_is_exact_rejects_a_saturated_product() {
        // usize::MAX is odd, so 2^r does not divide it for any r >= 1. A test
        // that compares a saturating product against the bound reports a false
        // positive here, because the product saturates back onto the bound.
        assert!(!terminal_bound_is_exact(usize::MAX, 1));
        assert!(!terminal_bound_is_exact(usize::MAX, 3));
        // r = 0 is the degenerate no-fold case: 2^0 = 1 divides everything.
        assert!(terminal_bound_is_exact(usize::MAX, 0));
    }

    #[test]
    fn terminal_coeff_bound_handles_rounds_at_or_above_word_size() {
        // Shifting a usize by >= its bit width is an overflow panic in debug
        // builds, so the helper must clamp the shift rather than perform it.
        assert_eq!(terminal_coeff_bound(16, usize::BITS as usize), 1);
        assert_eq!(terminal_coeff_bound(16, usize::BITS as usize + 7), 1);
        assert_eq!(terminal_coeff_bound(1, 200), 1);
    }

    #[test]
    fn exact_terminal_len_does_not_overflow_on_extreme_bounds() {
        // next_power_of_two() panics above 2^63, so an extreme public input must
        // be clamped rather than rounded.
        let n = 1024usize;
        assert!(exact_terminal_len(n, usize::MAX) <= n);
        assert!(exact_terminal_len(n, usize::MAX) >= 2);
        assert!(exact_terminal_len(0, usize::MAX) <= 1);
    }

    #[test]
    fn exact_terminal_len_contract_is_cover_and_exactness_taken_together() {
        // The contract is max(next_power_of_two(D) capped at n, n >> v2(D)),
        // clamped to [2, n]. The exactness term dominates whenever v2(D) is
        // small, which is why the cover term alone does not describe the result.
        //
        // D = 17 is odd, so v2 = 0 and exactness permits no folds at all: the
        // terminal layer is the whole domain. Correct, and expensive.
        assert_eq!(exact_terminal_len(1024, 17), 1024);
        assert_eq!(exact_terminal_len(1024, 5), 1024);
        // D = 100 has v2 = 2, so 1024 >> 2 = 256 beats the rounded cover of 128.
        assert_eq!(exact_terminal_len(1024, 100), 256);
        // A power-of-two bound with blowup within the bound keeps the shape.
        assert_eq!(exact_terminal_len(1024, 256), 256);
        assert_eq!(exact_terminal_len(128, 16), 16);
        // The same bound at blowup 64 exceeds it, so the layer grows to 64.
        assert_eq!(exact_terminal_len(1024, 16), 64);
    }

    #[test]
    fn exact_terminal_len_is_always_exact_and_never_exceeds_the_domain() {
        // Property sweep over the public contract, including bounds whose
        // 2-adic valuation is small and bounds that are not powers of two.
        let n = 512usize;
        for db in [
            1usize, 2, 3, 4, 5, 7, 8, 12, 16, 17, 31, 64, 100, 128, 256, 512,
        ] {
            let terminal = exact_terminal_len(n, db);
            assert!(terminal.is_power_of_two(), "db={db} gave non-power-of-two");
            assert!(
                terminal >= 2 && terminal <= n,
                "db={db} gave terminal={terminal}"
            );
            let rounds = n.trailing_zeros() as usize - terminal.trailing_zeros() as usize;
            assert!(
                terminal_bound_is_exact(db, rounds),
                "db={db} terminal={terminal} rounds={rounds} is not exact"
            );
            assert_eq!(effective_degree_bound(db, rounds), db);
        }
    }

    #[test]
    fn verifier_refuses_a_slack_parameter_shape() {
        // A caller that hands the verifier a terminal layer implying more folds
        // than v2(degree_bound) gets a refusal, not a weaker claim.
        let (n, db) = (1024usize, 16usize);
        let (evals, domain) = evals_of(3, n);
        let mut pch = challenger();
        let mut proof = fri_prove_bounded(
            evals,
            domain.clone(),
            &mut pch,
            8,
            exact_terminal_len(n, db),
            db,
        );

        // Re-label the proof for the slack shape: terminal 16 gives 6 folds.
        proof.terminal_len = 16;
        let mut vch = challenger();
        assert!(
            !fri_verify_bounded(&domain, &proof, &mut vch, 8, 16, db),
            "the verifier must refuse a slack shape rather than enforce deg < 64"
        );
    }
}
