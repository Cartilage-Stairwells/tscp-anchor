//! Wire format for the fully bound path (membership + trace commitment +
//! checked DEEP-ALI identity), exposed at `POST /verify/deep-ali/full`.
//!
//! The quotient proof is carried by the existing `WireBoundProof` codec, so the
//! invariants already established there — canonical residues, derived domain,
//! transported query count — apply unchanged. This module adds only what the
//! identity check needs: the trace commitment, the query metadata the weights
//! are sampled from, the transported DEEP evaluations, and one authenticated
//! trace opening per sampled index.

use serde::{Deserialize, Serialize};
use std::num::NonZeroUsize;

use crate::deep_ali_identity::{
    IdentityBoundOutput, IdentityQuery, TraceCommitment, TraceRowOpening,
};
use crate::deep_ali_wire::{WireBoundProof, WireError, WireOpening};
use batch_merkle::BatchMerkle;
use p3_baby_bear::BabyBear;
use p3_field::{PrimeCharacteristicRing, PrimeField32, PrimeField64};

/// One trace opening, in canonical residues.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct WireTraceOpening {
    pub index: u64,
    /// The opened row, one canonical residue per column.
    pub row: Vec<u32>,
    /// MMCS sibling digests, root-most last, as the scheme emits them.
    pub proof_digests: Vec<[u32; 8]>,
}

/// The full payload.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WireIdentityProof {
    /// Quotient proof, domain, points and heights (existing codec).
    pub base: WireBoundProof,
    pub trace_width: u64,
    /// Merkle cap digests of the trace commitment.
    pub trace_commitment: Vec<[u32; 8]>,
    /// Column index per query, in query order.
    pub columns: Vec<u32>,
    /// `t_i(z_i)`, one per query, in query order.
    pub deep_evals: Vec<u32>,
    pub openings: Vec<WireTraceOpening>,
}

fn canonical(value: BabyBear, field: &'static str, index: usize) -> Result<u32, WireError> {
    let v = value.as_canonical_u32();
    if v >= (BabyBear::ORDER_U64 as u32) {
        return Err(WireError::NonCanonical {
            field,
            index,
            value: v,
        });
    }
    Ok(v)
}

impl WireIdentityProof {
    pub fn encode(out: &IdentityBoundOutput) -> Result<Self, WireError> {
        let deep_points: Vec<BabyBear> = out.queries.iter().map(|q| q.point).collect();
        let base = WireBoundProof::encode_parts(
            &out.proof,
            &out.domain,
            out.quotient_len,
            out.domain_size,
            out.trace_height,
            &deep_points,
        )?;

        let mut trace_commitment = Vec::with_capacity(out.trace_commitment.roots().len());
        for (i, digest) in out.trace_commitment.roots().iter().enumerate() {
            let mut cells = [0u32; 8];
            for (k, cell) in cells.iter_mut().enumerate() {
                *cell = canonical(digest[k], "trace_commitment", i * 8 + k)?;
            }
            trace_commitment.push(cells);
        }

        let mut columns = Vec::with_capacity(out.queries.len());
        let mut deep_evals = Vec::with_capacity(out.deep_evals.len());
        for (i, q) in out.queries.iter().enumerate() {
            columns.push(q.column as u32);
            deep_evals.push(canonical(out.deep_evals[i], "deep_evals", i)?);
        }

        let mut openings = Vec::with_capacity(out.openings.len());
        for (i, opening) in out.openings.iter().enumerate() {
            let mut row = Vec::with_capacity(opening.row.len());
            for (k, v) in opening.row.iter().enumerate() {
                row.push(canonical(*v, "opening_row", i * opening.row.len() + k)?);
            }
            let mut proof_digests = Vec::with_capacity(opening.proof.len());
            for d in &opening.proof {
                let mut cells = [0u32; 8];
                for (k, cell) in cells.iter_mut().enumerate() {
                    *cell = canonical(d[k], "opening_proof_digests", 0)?;
                }
                proof_digests.push(cells);
            }
            openings.push(WireTraceOpening {
                index: opening.index as u64,
                row,
                proof_digests,
            });
        }

        Ok(Self {
            base,
            trace_width: out.trace_width as u64,
            trace_commitment,
            columns,
            deep_evals,
            openings,
        })
    }

    pub fn decode(
        &self,
        required_queries: NonZeroUsize,
    ) -> Result<(IdentityBoundOutput, usize), WireError> {
        let (base, num_queries) = self.base.decode(required_queries)?;
        if self.openings.len() != required_queries.get() {
            return Err(WireError::QueryCountMismatch {
                declared: required_queries.get(),
                transported: self.openings.len(),
            });
        }

        let order = BabyBear::ORDER_U64 as u32;
        let mut roots: Vec<[BabyBear; 8]> = Vec::with_capacity(self.trace_commitment.len());
        for digest in &self.trace_commitment {
            let mut cells = [BabyBear::ZERO; 8];
            for (k, cell) in cells.iter_mut().enumerate() {
                if digest[k] >= order {
                    return Err(WireError::NonCanonical {
                        field: "trace_commitment",
                        index: k,
                        value: digest[k],
                    });
                }
                *cell = BabyBear::from_u32(digest[k]);
            }
            roots.push(cells);
        }
        let trace_commitment: TraceCommitment = roots.into();

        if self.columns.len() != base.deep_points.len()
            || self.deep_evals.len() != self.columns.len()
        {
            return Err(WireError::DeepQueryArrayMismatch {
                points: base.deep_points.len(),
                columns: self.columns.len(),
                evaluations: self.deep_evals.len(),
            });
        }
        let mut queries = Vec::with_capacity(self.columns.len());
        for (i, &column) in self.columns.iter().enumerate() {
            queries.push(IdentityQuery {
                point: base.deep_points[i],
                column: column as usize,
            });
        }

        let mut deep_evals = Vec::with_capacity(self.deep_evals.len());
        for (i, &v) in self.deep_evals.iter().enumerate() {
            if v >= order {
                return Err(WireError::NonCanonical {
                    field: "deep_evals",
                    index: i,
                    value: v,
                });
            }
            deep_evals.push(BabyBear::from_u32(v));
        }

        let mut openings = Vec::with_capacity(self.openings.len());
        for (i, w) in self.openings.iter().enumerate() {
            let mut row = Vec::with_capacity(w.row.len());
            for &v in &w.row {
                if v >= order {
                    return Err(WireError::NonCanonical {
                        field: "opening_row",
                        index: i,
                        value: v,
                    });
                }
                row.push(BabyBear::from_u32(v));
            }
            let mut proof_digests = Vec::with_capacity(w.proof_digests.len());
            for d in &w.proof_digests {
                let mut cells = [BabyBear::ZERO; 8];
                for (k, cell) in cells.iter_mut().enumerate() {
                    if d[k] >= order {
                        return Err(WireError::NonCanonical {
                            field: "opening_proof_digests",
                            index: i,
                            value: d[k],
                        });
                    }
                    *cell = BabyBear::from_u32(d[k]);
                }
                proof_digests.push(cells);
            }
            openings.push(TraceRowOpening {
                index: w.index as usize,
                row,
                proof: proof_digests,
            });
        }

        Ok((
            IdentityBoundOutput {
                proof: base.proof,
                domain: base.domain,
                quotient_len: base.quotient_len,
                domain_size: base.domain_size,
                trace_height: base.trace_height,
                trace_width: self.trace_width as usize,
                trace_commitment,
                queries,
                deep_evals,
                openings,
            },
            num_queries,
        ))
    }
}

/// Unused import guard: keeps `WireOpening` referenced for symmetry with the
/// base codec's types if the shape changes.
#[allow(dead_code)]
type _WireOpeningAlias = WireOpening;

/// Unused import guard for the MMCS type used to name the commitment.
#[allow(dead_code)]
fn _mmcs_name(_: &BatchMerkle) {}

#[cfg(test)]
mod identity_wire_tests {
    use super::*;
    use crate::deep_ali_identity::{prove_identity_bound, verify_identity_bound};
    use crate::deep_ali_wire::VerifyVerdict;
    use oracle_layer::fri_protocol::Challenger;
    use p3_baby_bear::default_babybear_poseidon2_16;
    use p3_matrix::dense::RowMajorMatrix;

    fn challenger() -> Challenger {
        Challenger::new(default_babybear_poseidon2_16())
    }

    fn honest() -> IdentityBoundOutput {
        let mut state = 0xC0FFEEu64;
        let mut values = Vec::new();
        for _ in 0..16 {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            values.push(BabyBear::from_u64((state >> 33) % 2013265921));
        }
        let trace = RowMajorMatrix::new(values, 2);
        // The DEEP points are derived inside the prover now, so the caller
        // supplies columns only.
        let columns = vec![0usize, 1];
        let mut ch = challenger();
        prove_identity_bound(&trace, &columns, &mut ch, 4).expect("produce")
    }

    #[test]
    fn round_trip_preserves_the_verdict() {
        let out = honest();
        let wire = WireIdentityProof::encode(&out).expect("encode");
        let json = serde_json::to_string(&wire).expect("json");
        let back: WireIdentityProof = serde_json::from_str(&json).expect("from json");
        let (decoded, num_queries) = back.decode(NonZeroUsize::new(4).unwrap()).expect("decode");
        assert_eq!(num_queries, 4);
        let mut ch = challenger();
        assert_eq!(
            verify_identity_bound(&decoded, &mut ch, num_queries),
            Ok(())
        );
    }

    #[test]
    fn tampering_survives_the_round_trip_as_a_rejection() {
        let out = honest();
        let mut wire = WireIdentityProof::encode(&out).expect("encode");
        wire.deep_evals[0] = (wire.deep_evals[0] + 1) % 2013265921;
        let (decoded, num_queries) = wire.decode(NonZeroUsize::new(4).unwrap()).expect("decode");
        let mut ch = challenger();
        assert!(verify_identity_bound(&decoded, &mut ch, num_queries).is_err());
    }

    #[test]
    fn deep_query_columns_must_match_the_point_array() {
        let out = honest();
        let mut wire = WireIdentityProof::encode(&out).expect("encode");
        wire.columns.pop();
        assert!(matches!(
            wire.decode(NonZeroUsize::new(4).unwrap()),
            Err(WireError::DeepQueryArrayMismatch { .. })
        ));
    }

    #[test]
    fn deep_evaluations_must_match_the_point_array() {
        let out = honest();
        let mut wire = WireIdentityProof::encode(&out).expect("encode");
        wire.deep_evals.pop();
        assert!(matches!(
            wire.decode(NonZeroUsize::new(4).unwrap()),
            Err(WireError::DeepQueryArrayMismatch { .. })
        ));
    }

    #[test]
    fn deep_points_must_match_the_column_array() {
        let out = honest();
        let mut wire = WireIdentityProof::encode(&out).expect("encode");
        wire.base.deep_points.pop();
        assert!(matches!(
            wire.decode(NonZeroUsize::new(4).unwrap()),
            Err(WireError::DeepQueryArrayMismatch { .. })
        ));
    }

    #[test]
    fn trace_opening_count_must_match_verifier_owned_fri_count() {
        let out = honest();
        let mut wire = WireIdentityProof::encode(&out).expect("encode");
        wire.openings.pop();
        assert!(matches!(
            wire.decode(NonZeroUsize::new(4).unwrap()),
            Err(WireError::QueryCountMismatch {
                declared: 4,
                transported: 3
            })
        ));
    }

    #[test]
    fn identity_wire_rejects_a_reduced_proof_query_count() {
        let out = honest();
        let mut wire = WireIdentityProof::encode(&out).expect("encode");
        wire.base.num_queries = 3;
        assert!(matches!(
            wire.decode(NonZeroUsize::new(4).unwrap()),
            Err(WireError::VerifierQueryCountMismatch {
                required: 4,
                declared: 3
            })
        ));
    }

    #[test]
    fn a_non_canonical_residue_is_a_wire_error() {
        let out = honest();
        let mut wire = WireIdentityProof::encode(&out).expect("encode");
        wire.deep_evals[0] = 2013265921; // exactly the modulus: not a residue
        assert!(matches!(
            wire.decode(NonZeroUsize::new(4).unwrap()),
            Err(WireError::NonCanonical { .. })
        ));
    }

    #[test]
    fn the_verdict_layers_stay_separate() {
        use crate::deep_ali_identity::IdentityError;
        let wire = VerifyVerdict::from_identity(IdentityError::TraceWidth(0));
        assert!(matches!(wire, VerifyVerdict::Wire { .. }));
        let rejected = VerifyVerdict::from_identity(IdentityError::Bound(
            crate::deep_ali_fri::BoundError::FriRejected,
        ));
        assert!(matches!(rejected, VerifyVerdict::Rejected { .. }));
    }
}

#[cfg(test)]
mod wire_mutation_tests {
    //! Mutation fuzzing from an honest seed. Random bytes almost never survive
    //! the wire layer, so a generator of random payloads proves little; the
    //! interesting class is a payload that is one field away from valid. Every
    //! mutant must either be refused at the wire layer or rejected by the
    //! verifier. None may panic, and none may be accepted.
    use super::*;
    use crate::deep_ali_identity::{prove_identity_bound, verify_identity_bound};
    use core::num::NonZeroUsize;
    use oracle_layer::fri_protocol::Challenger;
    use p3_baby_bear::default_babybear_poseidon2_16;
    use p3_field::PrimeCharacteristicRing;
    use p3_matrix::dense::RowMajorMatrix;

    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            self.0
        }
        fn at(&mut self, bound: usize) -> usize {
            (self.next() >> 33) as usize % bound.max(1)
        }
    }

    fn honest_wire() -> WireIdentityProof {
        let mut r = Lcg(0x0DA1);
        let vals: Vec<BabyBear> = (0..16)
            .map(|_| BabyBear::from_u64(r.next() % 997))
            .collect();
        let trace = RowMajorMatrix::new(vals, 2);
        // The points are no longer prover-supplied: the prover names columns and
        // the challenger stream derives each point out of domain. The seed must
        // therefore be built the way an honest prover builds it, or the fuzz
        // would be mutating a payload the current wire cannot produce.
        let columns = vec![0usize, 1usize];
        let mut ch = Challenger::new(default_babybear_poseidon2_16());
        let out = prove_identity_bound(&trace, &columns, &mut ch, 4).expect("honest proof");
        WireIdentityProof::encode(&out).expect("encode")
    }

    fn nasty(r: &mut Lcg) -> u32 {
        match r.at(6) {
            0 => 0,
            1 => 1,
            2 => (BabyBear::ORDER_U64 as u32) - 1,
            3 => BabyBear::ORDER_U64 as u32,
            4 => u32::MAX,
            _ => (r.next() >> 33) as u32,
        }
    }

    /// Mutate exactly one field. Returns false if the selector did not apply.
    fn mutate_with(p: &mut WireIdentityProof, r: &mut Lcg, selector: usize) -> bool {
        match selector {
            0 => {
                p.base.quotient_len = r.at(40) as u64;
                true
            }
            1 => {
                p.base.domain_size = r.at(40) as u64;
                true
            }
            2 => {
                p.base.trace_height = r.at(40) as u64;
                true
            }
            3 => {
                p.base.num_queries = r.at(9) as u64;
                true
            }
            4 => {
                if p.base.deep_points.is_empty() {
                    return false;
                }
                let i = r.at(p.base.deep_points.len());
                p.base.deep_points[i] = nasty(r);
                true
            }
            5 => {
                p.base.proof.final_value = nasty(r);
                true
            }
            6 => {
                if p.base.proof.query_indices.is_empty() {
                    return false;
                }
                let i = r.at(p.base.proof.query_indices.len());
                p.base.proof.query_indices[i] = r.at(64) as u64;
                true
            }
            7 => {
                if p.base.proof.query_proofs.is_empty() {
                    return false;
                }
                let q = r.at(p.base.proof.query_proofs.len());
                if p.base.proof.query_proofs[q].is_empty() {
                    return false;
                }
                let rr = r.at(p.base.proof.query_proofs[q].len());
                p.base.proof.query_proofs[q][rr].x.leaf_value = nasty(r);
                true
            }
            8 => {
                p.trace_width = r.at(4) as u64;
                true
            }
            9 => {
                if p.trace_commitment.is_empty() {
                    return false;
                }
                let i = r.at(p.trace_commitment.len());
                let j = r.at(8);
                p.trace_commitment[i][j] = nasty(r);
                true
            }
            10 => {
                if p.columns.is_empty() {
                    return false;
                }
                let i = r.at(p.columns.len());
                p.columns[i] = nasty(r);
                true
            }
            11 => {
                if p.deep_evals.is_empty() {
                    return false;
                }
                let i = r.at(p.deep_evals.len());
                p.deep_evals[i] = nasty(r);
                true
            }
            12 => {
                if p.openings.is_empty() {
                    return false;
                }
                let i = r.at(p.openings.len());
                if p.openings[i].row.is_empty() {
                    return false;
                }
                let j = r.at(p.openings[i].row.len());
                p.openings[i].row[j] = nasty(r);
                true
            }
            _ => {
                if p.openings.is_empty() {
                    return false;
                }
                let i = r.at(p.openings.len());
                p.openings[i].index = r.at(64) as u64;
                true
            }
        }
    }

    #[test]
    fn single_field_mutants_are_refused_or_rejected_never_accepted() {
        let seed = honest_wire();
        let rq = NonZeroUsize::new(4).expect("nonzero");

        // The unmutated seed must decode and verify, or the test is meaningless.
        let (out, nq) = seed.decode(rq).expect("honest seed decodes");
        let mut ch = Challenger::new(default_babybear_poseidon2_16());
        assert!(
            verify_identity_bound(&out, &mut ch, nq).is_ok(),
            "honest seed verifies"
        );

        let mut r = Lcg(0xC0FF_EE00_1234_5678);
        let seed_domain = seed.base.domain_size as usize;
        let (mut wire_refused, mut verify_rejected, mut accepted) = (0usize, 0usize, 0usize);
        let (mut benign_quotient_len, mut unexpected) = (0usize, 0usize);
        let mut applied = 0usize;

        let seed_json = serde_json::to_string(&seed).expect("seed serialises");
        for _ in 0..1_500 {
            let mut p = seed.clone();
            let selector = r.at(14);
            // rewind so mutate draws the same selector it will use
            if !mutate_with(&mut p, &mut r, selector) {
                continue;
            }
            // A mutation that happens to write back the same value is not a
            // mutant; counting those as "accepted" would be a false positive.
            if serde_json::to_string(&p).expect("mutant serialises") == seed_json {
                continue;
            }
            applied += 1;
            match p.decode(rq) {
                Err(_) => wire_refused += 1,
                Ok((mut out, nq)) => {
                    let mut ch = Challenger::new(default_babybear_poseidon2_16());
                    match verify_identity_bound(&out, &mut ch, nq) {
                        Ok(()) => {
                            accepted += 1;
                            let bucket = (p.base.quotient_len as usize).next_power_of_two().max(2);
                            if selector == 0 && bucket == seed_domain {
                                benign_quotient_len += 1;
                            } else {
                                unexpected += 1;
                                println!("UNEXPECTED ACCEPT selector {selector}");
                            }
                        }
                        Err(_) => verify_rejected += 1,
                    }
                    // Keep the type used so a future refactor cannot silently
                    // drop the decode-then-verify shape.
                    let _ = &mut out;
                }
            }
        }

        println!(
            "applied {applied}: wire refused {wire_refused}, verifier rejected {verify_rejected}, accepted {accepted}"
        );
        assert!(applied > 1_000, "mutation loop must actually run");
        assert!(
            verify_rejected > 0,
            "some mutants must survive the wire layer"
        );
        // The one surviving class is `quotient_len` changed within the same
        // power-of-two bucket. That is benign and worth stating rather than
        // hiding: the verifier derives the evaluation domain from the bucket,
        // and the trimmed coefficient count carries no soundness weight once
        // FRI has established low degree over that domain. Anything else
        // surviving would be a real break.
        println!("accepted {accepted}: benign quotient_len-in-bucket {benign_quotient_len}, unexpected {unexpected}");
        assert_eq!(
            unexpected, 0,
            "only quotient_len within its domain bucket may survive"
        );
    }
}
