//! Does the batch commitment bind a matrix's width?
//!
//! GHSA-3g92-f9ch-qjcm: `PaddingFreeSponge::hash_iter` pads a partial final
//! block by leaving the previous permutation output in the remaining rate
//! positions. Hashing `[a]` and hashing `[a, 0, 0, 0, 0, 0, 0, 0]` therefore
//! reach the same state: the short input's unwritten positions are already zero
//! from the all-zero initial state, and the long input writes those same zeros.
//!
//! These tests do not argue the vulnerability in the abstract. They ask the
//! question that matters for this repository: if two matrices of different
//! widths produce the same leaf digests, do they produce the same commitment
//! root, and therefore does a root bind the width it was built over?

use batch_merkle::{new_batch_merkle, Hasher, Perm};
use p3_baby_bear::{default_babybear_poseidon2_16, BabyBear};
use p3_commit::Mmcs;
use p3_field::PrimeCharacteristicRing;
use p3_matrix::dense::RowMajorMatrix;
use p3_matrix::Matrix;
use p3_symmetric::CryptographicHasher;

fn perm() -> Perm {
    default_babybear_poseidon2_16()
}

#[test]
fn sponge_collides_between_a_row_and_its_zero_padded_form() {
    let hasher = Hasher::new(perm());
    let a = BabyBear::from_u64(7);

    let short: Vec<BabyBear> = vec![a];
    let mut padded = short.clone();
    padded.resize(8, BabyBear::from_u64(0));

    assert_eq!(
        hasher.hash_iter(short.clone()),
        hasher.hash_iter(padded.clone()),
        "recorded collision no longer holds: the sponge's padding changed and this \
         characterization is stale"
    );
}

/// The root does not determine the shape it was built over.
///
/// A width-1 matrix and the width-8 matrix obtained by zero-padding each row to
/// the rate produce the same commitment root. Anything that treats a root as
/// pinning (height, width) is therefore reading a shape that was never
/// committed; the shape has to be carried by the statement and absorbed into
/// the transcript instead (see `deep_ali_identity`, where the prover and
/// verifier now observe height and width before the roots).
#[test]
fn commitment_root_does_not_distinguish_width_one_from_width_eight() {
    let mmcs = new_batch_merkle();
    let (a, b) = (BabyBear::from_u64(7), BabyBear::from_u64(11));

    let narrow = RowMajorMatrix::new(vec![a, b], 1);
    let z = BabyBear::from_u64(0);
    let wide = RowMajorMatrix::new(vec![a, z, z, z, z, z, z, z, b, z, z, z, z, z, z, z], 8);
    assert_eq!((narrow.height(), narrow.width()), (2, 1));
    assert_eq!((wide.height(), wide.width()), (2, 8));

    let (c_narrow, _) = mmcs.commit_matrix(narrow);
    let (c_wide, _) = mmcs.commit_matrix(wide);

    assert_eq!(
        c_narrow.roots(),
        c_wide.roots(),
        "if this now differs, the commitment gained width binding and this test \
         should be replaced by a positive binding test"
    );
}
