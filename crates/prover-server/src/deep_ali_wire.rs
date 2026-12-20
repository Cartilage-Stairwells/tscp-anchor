//! Wire format for a bound DEEP-ALI to FRI proof (2026-12-17).
//!
//! Why this exists rather than a `#[derive(Serialize)]` on `FriProof`: the
//! FRI types in `oracle-layer` carry no serde derives, and their commitment
//! and opening types are *aliases into Plonky3* (`MerkleTreeMmcs::Commitment`
//! = `[BabyBear; 8]`, `::Proof` = `Vec<[BabyBear; 2]>` for the arity-2,
//! digest-8 tree this stack pins). Deriving serde there would push a
//! dependency decision onto a shared crate for one consumer's convenience,
//! and would serialise BabyBear through whatever representation p3 chose.
//!
//! This module instead states the format explicitly in canonical residues:
//! every field is a `u32` in `[0, p)` or a `u64` length, and nothing is
//! reduced on the way in. A value at or above `p` is a rejected proof, not a
//! normalised one — the same doctrine as `dif_ntt_edge_checked` in
//! `avx512-butterfly` and the reason this project exists at all.
//!
//! The domain is deliberately **not** carried. The decoder derives it from
//! `domain_size` via `canonical_two_adic_domain`, so a sender cannot claim a
//! domain; the verifier's own `DomainNotCanonical` check then becomes
//! unreachable over the wire, which is the correct direction for it to fail.

use crate::deep_ali_fri::{
    admit_domain_size, domain_shape_ok, two_adic_domain, BoundError, DeepAliFriBoundOutput,
    VerifierLimits,
};
use oracle_layer::fri_query::{FriProof, FriQueryRound};
use oracle_layer::merkle::MerkleOpening;
use p3_baby_bear::BabyBear;
use p3_field::{PrimeCharacteristicRing, PrimeField32, PrimeField64};
use serde::{Deserialize, Serialize};
use std::num::NonZeroUsize;

/// Number of digest field elements in one commitment (`MerkleTreeMmcs<.., 2, 8>`).
pub const DIGEST_ELEMS: usize = 8;
/// Elements per Merkle sibling node. `MerkleTreeMmcs` stores each sibling as
/// a full digest, so this equals `DIGEST_ELEMS`; the two names are kept apart
/// because they are equal by coincidence of this tree's shape, not by
/// definition.
pub const PROOF_NODE_ELEMS: usize = 8;

/// Why a wire payload was refused. Nothing was verified.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WireError {
    /// A residue was not canonical (`>= p`). Rejected, never reduced.
    NonCanonical {
        field: &'static str,
        index: usize,
        value: u32,
    },
    /// `domain_size` is not a power of two in `2 ..= 2^27`.
    BadDomainSize(u64),
    /// `domain_size` is arithmetically valid but exceeds the verifier's
    /// configured resource policy. Checked before any large allocation.
    DomainExceedsLimit { declared: u64, max: usize },
    /// A length did not fit the platform's `usize`.
    LengthOverflow { field: &'static str },
    /// A verifier request must contain a positive number of FRI queries.
    ZeroQueries,
    /// The proof-declared query count differs from verifier-owned configuration.
    VerifierQueryCountMismatch { required: usize, declared: usize },
    /// The declared query count and a transported per-query array disagree.
    QueryCountMismatch { declared: usize, transported: usize },
    /// The number of openings in a round is not the round count implied by
    /// the commitment roots.
    RoundCountMismatch { round: usize, openings: usize },
    /// DEEP point metadata arrays do not have one common cardinality.
    DeepQueryArrayMismatch {
        points: usize,
        columns: usize,
        evaluations: usize,
    },
    /// A commitment cap had a length that is not a positive power of two.
    /// Rejected here because `MerkleCap::new` would otherwise assert.
    BadCapShape { round: usize, digests: usize },
    /// The proof carried no commitment rounds at all.
    EmptyProof,
}

impl core::fmt::Display for WireError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            WireError::NonCanonical { field, index, value } => write!(
                f,
                "non-canonical residue in {field} at {index}: {value} (must be < p)"
            ),
            WireError::BadDomainSize(n) => {
                write!(f, "domain_size {n} is not a power of two in 2..=2^27")
            }
            WireError::DomainExceedsLimit { declared, max } => write!(
                f,
                "domain_size {declared} exceeds the verifier's admitted maximum of {max}"
            ),
            WireError::LengthOverflow { field } => write!(f, "{field} length exceeds usize"),
            WireError::ZeroQueries => write!(f, "FRI query count must be positive"),
            WireError::VerifierQueryCountMismatch { required, declared } => write!(
                f,
                "proof declares {declared} FRI queries; verifier requires exactly {required}"
            ),
            WireError::QueryCountMismatch { declared, transported } => write!(
                f,
                "declared {declared} queries but {transported} query openings were transported"
            ),
            WireError::RoundCountMismatch { round, openings } => write!(
                f,
                "query round {round} carries {openings} openings, which does not match the commitment"
            ),
            WireError::DeepQueryArrayMismatch { points, columns, evaluations } => write!(
                f,
                "DEEP query metadata lengths differ: {points} points, {columns} columns, {evaluations} evaluations"
            ),
            WireError::BadCapShape { round, digests } => write!(
                f,
                "commitment cap {round} carries {digests} digests, which is not a positive power of two"
            ),
            WireError::EmptyProof => write!(f, "proof carries no commitment rounds"),
        }
    }
}

impl core::error::Error for WireError {}

fn to_canonical(value: BabyBear, field: &'static str, index: usize) -> Result<u32, WireError> {
    let v = value.as_canonical_u32();
    // A BabyBear value is canonical by construction; this is a tripwire, not a
    // reachable branch, kept so the encoder cannot silently emit a residue that
    // the decoder would then reject.
    if v >= (BabyBear::ORDER_U64 as u32) {
        return Err(WireError::NonCanonical {
            field,
            index,
            value: v,
        });
    }
    Ok(v)
}

fn from_canonical(value: u32, field: &'static str, index: usize) -> Result<BabyBear, WireError> {
    if (value as u64) >= BabyBear::ORDER_U64 {
        return Err(WireError::NonCanonical {
            field,
            index,
            value,
        });
    }
    Ok(BabyBear::from_u32(value))
}

fn len_to_usize(n: u64, field: &'static str) -> Result<usize, WireError> {
    usize::try_from(n).map_err(|_| WireError::LengthOverflow { field })
}

/// One Merkle opening, canonicalised.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WireOpening {
    pub leaf_index: u64,
    pub leaf_value: u32,
    pub proof: Vec<[u32; PROOF_NODE_ELEMS]>,
}

/// The three openings that make one FRI round checkable at one index.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WireRound {
    pub x: WireOpening,
    pub neg_x: WireOpening,
    pub folded: WireOpening,
}

/// A FRI proof in canonical residues.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WireFriProof {
    /// One Merkle cap per commitment round. A cap is a `Vec` of digests, not a
    /// single digest: `cap_height: 0` makes it length 1 today, and the format
    /// must not bake that in.
    pub roots: Vec<Vec<[u32; DIGEST_ELEMS]>>,
    pub final_value: u32,
    pub query_proofs: Vec<Vec<WireRound>>,
    pub query_indices: Vec<u64>,
}

/// A bound DEEP-ALI to FRI proof, with the DEEP points that were bound into it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WireBoundProof {
    pub quotient_len: u64,
    pub domain_size: u64,
    pub trace_height: u64,
    pub deep_points: Vec<u32>,
    pub num_queries: u64,
    pub proof: WireFriProof,
}

impl WireBoundProof {
    /// Encode a bound output for transport.
    pub fn encode(out: &DeepAliFriBoundOutput) -> Result<Self, WireError> {
        Self::encode_parts(
            &out.proof,
            &out.domain,
            out.quotient_len,
            out.domain_size,
            out.trace_height,
            &out.deep_points,
        )
    }

    /// The same encoder over borrowed parts, so a caller that already holds the
    /// pieces (the fully bound path) need not clone a `FriProof`, which carries
    /// no `Clone` in the shared crate.
    pub fn encode_parts(
        proof: &oracle_layer::fri_query::FriProof,
        domain: &[BabyBear],
        quotient_len: usize,
        domain_size: usize,
        trace_height: usize,
        deep_points: &[BabyBear],
    ) -> Result<Self, WireError> {
        // The domain is not transported: the decoder derives it from
        // `quotient_len` and checks it is the canonical two-adic domain.
        let _ = domain;
        let mut roots = Vec::with_capacity(proof.commitment.roots.len());
        for (i, cap) in proof.commitment.roots.iter().enumerate() {
            let mut digests = Vec::with_capacity(cap.num_roots());
            for (j, digest) in cap.roots().iter().enumerate() {
                let mut cells = [0u32; DIGEST_ELEMS];
                for (k, cell) in cells.iter_mut().enumerate() {
                    *cell = to_canonical(
                        digest[k],
                        "roots",
                        (i * DIGEST_ELEMS + j) * DIGEST_ELEMS + k,
                    )?;
                }
                digests.push(cells);
            }
            roots.push(digests);
        }

        let mut query_proofs = Vec::with_capacity(proof.query_proofs.len());
        for round in &proof.query_proofs {
            let mut rounds = Vec::with_capacity(round.len());
            for r in round {
                rounds.push(WireRound {
                    x: encode_opening(&r.opening_x)?,
                    neg_x: encode_opening(&r.opening_neg_x)?,
                    folded: encode_opening(&r.opening_folded)?,
                });
            }
            query_proofs.push(rounds);
        }

        let mut wire_points = Vec::with_capacity(deep_points.len());
        for (i, z) in deep_points.iter().enumerate() {
            wire_points.push(to_canonical(*z, "deep_points", i)?);
        }

        Ok(WireBoundProof {
            quotient_len: quotient_len as u64,
            domain_size: domain_size as u64,
            trace_height: trace_height as u64,
            deep_points: wire_points,
            num_queries: proof.query_indices.len() as u64,
            proof: WireFriProof {
                roots,
                final_value: to_canonical(proof.commitment.final_value, "final_value", 0)?,
                query_proofs,
                query_indices: proof.query_indices.iter().map(|&q| q as u64).collect(),
            },
        })
    }

    /// Decode into a bound output the verifier accepts.
    ///
    /// Every length and residue is validated here. The required count comes
    /// from verifier-owned configuration; the proof count is consistency data
    /// only and can never select or reduce the verifier's work.
    pub fn decode(
        &self,
        required_queries: NonZeroUsize,
        limits: VerifierLimits,
    ) -> Result<(DeepAliFriBoundOutput, usize), WireError> {
        let domain_size = len_to_usize(self.domain_size, "domain_size")?;
        // Admission before allocation. A proof-declared integer must not be able
        // to trigger a large allocation, so the arithmetic shape and the
        // verifier's resource policy are both settled here, before the domain
        // vector is built and before the remaining shape checks run.
        if !domain_shape_ok(domain_size) {
            return Err(WireError::BadDomainSize(self.domain_size));
        }
        if admit_domain_size(domain_size, limits).is_none() {
            return Err(WireError::DomainExceedsLimit {
                declared: self.domain_size,
                max: limits.max_domain_size,
            });
        }

        if self.proof.roots.is_empty() {
            return Err(WireError::EmptyProof);
        }
        let expected_rounds = self.proof.roots.len() - 1;

        // Query-count admission also runs before the Merkle caps are allocated:
        // a proof-declared count must be refused before any proof-controlled
        // allocation, not after it.
        let transported = self.proof.query_proofs.len();
        let declared = len_to_usize(self.num_queries, "num_queries")?;
        if declared == 0 {
            return Err(WireError::ZeroQueries);
        }
        let required = required_queries.get();
        if declared != required {
            return Err(WireError::VerifierQueryCountMismatch { required, declared });
        }
        if transported != required {
            return Err(WireError::QueryCountMismatch {
                declared: required,
                transported,
            });
        }
        let transported_indices = self.proof.query_indices.len();
        if transported_indices != required {
            return Err(WireError::QueryCountMismatch {
                declared: required,
                transported: transported_indices,
            });
        }

        let mut roots = Vec::with_capacity(self.proof.roots.len());
        for (i, cap) in self.proof.roots.iter().enumerate() {
            // `MerkleCap::new` asserts a power-of-two length. A remote payload
            // must never be able to trip an assertion in the server, so the
            // shape is validated here and reported as a wire error.
            if cap.is_empty() || !cap.len().is_power_of_two() {
                return Err(WireError::BadCapShape {
                    round: i,
                    digests: cap.len(),
                });
            }
            let mut digests = Vec::with_capacity(cap.len());
            for (j, digest) in cap.iter().enumerate() {
                let mut cells = [BabyBear::ZERO; DIGEST_ELEMS];
                for (k, cell) in cells.iter_mut().enumerate() {
                    *cell = from_canonical(
                        digest[k],
                        "roots",
                        (i * DIGEST_ELEMS + j) * DIGEST_ELEMS + k,
                    )?;
                }
                digests.push(cells);
            }
            roots.push(p3_symmetric::MerkleCap::new(digests));
        }

        let mut query_proofs = Vec::with_capacity(transported);
        for (q, round) in self.proof.query_proofs.iter().enumerate() {
            if round.len() != expected_rounds {
                return Err(WireError::RoundCountMismatch {
                    round: q,
                    openings: round.len(),
                });
            }
            let mut rounds = Vec::with_capacity(round.len());
            for r in round {
                rounds.push(FriQueryRound {
                    opening_x: decode_opening(&r.x)?,
                    opening_neg_x: decode_opening(&r.neg_x)?,
                    opening_folded: decode_opening(&r.folded)?,
                });
            }
            query_proofs.push(rounds);
        }

        let mut query_indices = Vec::with_capacity(self.proof.query_indices.len());
        for (i, &q) in self.proof.query_indices.iter().enumerate() {
            query_indices.push(len_to_usize(q, "query_indices").map_err(|_| {
                WireError::LengthOverflow {
                    field: "query_indices",
                }
            })?);
            let _ = i;
        }

        let mut deep_points = Vec::with_capacity(self.deep_points.len());
        for (i, &z) in self.deep_points.iter().enumerate() {
            deep_points.push(from_canonical(z, "deep_points", i)?);
        }

        Ok((
            DeepAliFriBoundOutput {
                proof: FriProof {
                    commitment: oracle_layer::fri_protocol::FriCommitment {
                        roots,
                        final_value: from_canonical(self.proof.final_value, "final_value", 0)?,
                    },
                    query_proofs,
                    query_indices,
                },
                domain: two_adic_domain(domain_size),
                quotient_len: len_to_usize(self.quotient_len, "quotient_len")?,
                domain_size,
                trace_height: len_to_usize(self.trace_height, "trace_height")?,
                deep_points,
            },
            required,
        ))
    }
}

fn encode_opening(opening: &MerkleOpening) -> Result<WireOpening, WireError> {
    let mut proof = Vec::with_capacity(opening.proof.len());
    for (i, node) in opening.proof.iter().enumerate() {
        let mut pair = [0u32; PROOF_NODE_ELEMS];
        for (j, cell) in pair.iter_mut().enumerate() {
            *cell = to_canonical(node[j], "opening.proof", i * PROOF_NODE_ELEMS + j)?;
        }
        proof.push(pair);
    }
    Ok(WireOpening {
        leaf_index: opening.leaf_index as u64,
        leaf_value: to_canonical(opening.leaf_value, "opening.leaf_value", 0)?,
        proof,
    })
}

fn decode_opening(opening: &WireOpening) -> Result<MerkleOpening, WireError> {
    let mut proof = Vec::with_capacity(opening.proof.len());
    for (i, pair) in opening.proof.iter().enumerate() {
        let mut node = [BabyBear::ZERO; PROOF_NODE_ELEMS];
        for (j, cell) in node.iter_mut().enumerate() {
            *cell = from_canonical(pair[j], "opening.proof", i * PROOF_NODE_ELEMS + j)?;
        }
        proof.push(node);
    }
    Ok(MerkleOpening {
        leaf_index: len_to_usize(opening.leaf_index, "opening.leaf_index")?,
        leaf_value: from_canonical(opening.leaf_value, "opening.leaf_value", 0)?,
        proof,
    })
}

/// The verdict a `/verify/deep-ali` caller receives.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum VerifyVerdict {
    /// The proof verified against the bound DEEP points.
    Ok { num_queries: usize },
    /// The transport was malformed; nothing was verified.
    Wire { error: String },
    /// The proof was well formed and was rejected.
    Rejected { error: String },
}

impl VerifyVerdict {
    /// Map the two error layers onto one verdict without collapsing them: a
    /// malformed payload and a rejected proof are different facts and the
    /// caller should be able to tell them apart.
    pub fn from_wire(e: WireError) -> Self {
        VerifyVerdict::Wire {
            error: e.to_string(),
        }
    }

    pub fn from_bound(e: BoundError) -> Self {
        VerifyVerdict::Rejected {
            error: e.to_string(),
        }
    }

    /// The fully bound path rejects in two layers too: a transport-level
    /// refusal (`WireError`) and a verification refusal (`IdentityError`).
    /// Only the second is a rejection of the proof.
    pub fn from_identity(e: crate::deep_ali_identity::IdentityError) -> Self {
        use crate::deep_ali_identity::IdentityError;
        match e {
            IdentityError::Bound(_) => VerifyVerdict::Rejected {
                error: e.to_string(),
            },
            IdentityError::DomainTraceMismatch { .. }
            | IdentityError::TraceWidth(_)
            | IdentityError::QueryAbsent
            | IdentityError::FriQueryCountMismatch { .. }
            | IdentityError::ColumnOutOfBounds { .. }
            | IdentityError::DeepEvalCount { .. }
            | IdentityError::OpeningCount { .. }
            | IdentityError::OpeningShape { .. } => VerifyVerdict::Wire {
                error: e.to_string(),
            },
            _ => VerifyVerdict::Rejected {
                error: e.to_string(),
            },
        }
    }
}

#[cfg(test)]
mod wire_tests {
    use super::*;
    use crate::deep_ali_fri::{deep_ali_fri_prove_bound, deep_ali_fri_verify_bound};
    use oracle_layer::fri_protocol::Challenger;
    use p3_baby_bear::default_babybear_poseidon2_16;
    use p3_field::{PrimeCharacteristicRing, PrimeField64};

    const OUT_OF_DOMAIN: u64 = 31;

    fn challenger() -> Challenger {
        Challenger::new(default_babybear_poseidon2_16())
    }

    fn honest() -> DeepAliFriBoundOutput {
        let quotient: Vec<BabyBear> = (1u64..=4).map(BabyBear::from_u64).collect();
        deep_ali_fri_prove_bound(
            &quotient,
            &[BabyBear::from_u64(OUT_OF_DOMAIN)],
            8,
            &mut challenger(),
            4,
        )
        .expect("honest bound proof")
    }

    #[test]
    fn round_trip_through_the_wire_verifies() {
        let out = honest();
        let wire = WireBoundProof::encode(&out).expect("encode");
        let (decoded, num_queries) = wire
            .decode(
                NonZeroUsize::new(4).unwrap(),
                crate::deep_ali_fri::TEST_LIMITS,
            )
            .expect("decode");
        assert_eq!(
            deep_ali_fri_verify_bound(&decoded, &mut challenger(), num_queries),
            Ok(())
        );
    }

    #[test]
    fn a_tampered_leaf_survives_the_wire_and_is_rejected_by_the_verifier() {
        let out = honest();
        let mut wire = WireBoundProof::encode(&out).expect("encode");
        wire.proof.query_proofs[0][0].x.leaf_value += 1;
        let (decoded, num_queries) = wire
            .decode(
                NonZeroUsize::new(4).unwrap(),
                crate::deep_ali_fri::TEST_LIMITS,
            )
            .expect("still well formed");
        assert_eq!(
            deep_ali_fri_verify_bound(&decoded, &mut challenger(), num_queries),
            Err(BoundError::FriRejected)
        );
    }

    #[test]
    fn a_non_canonical_residue_is_refused_at_the_wire() {
        let out = honest();
        let mut wire = WireBoundProof::encode(&out).expect("encode");
        wire.deep_points[0] = BabyBear::ORDER_U64 as u32; // exactly p
        assert!(matches!(
            wire.decode(
                NonZeroUsize::new(4).unwrap(),
                crate::deep_ali_fri::TEST_LIMITS
            ),
            Err(WireError::NonCanonical {
                field: "deep_points",
                index: 0,
                ..
            })
        ));
    }

    #[test]
    fn an_in_domain_point_travels_intact_and_is_rejected_by_the_verifier() {
        // The wire must not launder an inadmissible point: it decodes and the
        // obligation, not the parser, refuses it.
        let out = honest();
        let mut wire = WireBoundProof::encode(&out).expect("encode");
        wire.deep_points[0] = 1; // 1 is in every subgroup
        let (decoded, num_queries) = wire
            .decode(
                NonZeroUsize::new(4).unwrap(),
                crate::deep_ali_fri::TEST_LIMITS,
            )
            .expect("well formed");
        assert_eq!(
            deep_ali_fri_verify_bound(&decoded, &mut challenger(), num_queries),
            Err(BoundError::PointInTraceDomain { index: 0 })
        );
    }

    #[test]
    fn a_bad_domain_size_is_refused_before_any_verification() {
        let out = honest();
        let mut wire = WireBoundProof::encode(&out).expect("encode");
        wire.domain_size = 6;
        assert!(matches!(
            wire.decode(
                NonZeroUsize::new(4).unwrap(),
                crate::deep_ali_fri::TEST_LIMITS
            ),
            Err(WireError::BadDomainSize(6))
        ));
    }

    #[test]
    fn zero_queries_are_refused_even_when_all_query_arrays_are_empty() {
        let out = honest();
        let mut wire = WireBoundProof::encode(&out).expect("encode");
        wire.num_queries = 0;
        wire.proof.query_proofs.clear();
        wire.proof.query_indices.clear();
        assert!(matches!(
            wire.decode(
                NonZeroUsize::new(4).unwrap(),
                crate::deep_ali_fri::TEST_LIMITS
            ),
            Err(WireError::ZeroQueries)
        ));
    }

    #[test]
    fn query_proof_array_must_match_the_verifier_owned_count() {
        let out = honest();
        let mut wire = WireBoundProof::encode(&out).expect("encode");
        wire.proof.query_proofs.pop();
        assert!(matches!(
            wire.decode(
                NonZeroUsize::new(4).unwrap(),
                crate::deep_ali_fri::TEST_LIMITS
            ),
            Err(WireError::QueryCountMismatch {
                declared: 4,
                transported: 3
            })
        ));
    }

    #[test]
    fn query_indices_must_match_the_verifier_owned_count() {
        let out = honest();
        let mut wire = WireBoundProof::encode(&out).expect("encode");
        wire.proof.query_indices.pop();
        assert!(matches!(
            wire.decode(
                NonZeroUsize::new(4).unwrap(),
                crate::deep_ali_fri::TEST_LIMITS
            ),
            Err(WireError::QueryCountMismatch { .. })
        ));
    }

    #[test]
    fn proof_cannot_choose_a_lower_or_higher_query_count() {
        let out = honest();
        let mut lower = WireBoundProof::encode(&out).expect("encode");
        lower.num_queries = 3;
        assert!(matches!(
            lower.decode(
                NonZeroUsize::new(4).unwrap(),
                crate::deep_ali_fri::TEST_LIMITS
            ),
            Err(WireError::VerifierQueryCountMismatch {
                required: 4,
                declared: 3
            })
        ));

        let mut higher = WireBoundProof::encode(&out).expect("encode");
        higher.num_queries = 5;
        assert!(matches!(
            higher.decode(
                NonZeroUsize::new(4).unwrap(),
                crate::deep_ali_fri::TEST_LIMITS
            ),
            Err(WireError::VerifierQueryCountMismatch {
                required: 4,
                declared: 5
            })
        ));
    }

    #[test]
    fn a_query_count_that_disagrees_with_the_transport_is_refused() {
        let out = honest();
        let mut wire = WireBoundProof::encode(&out).expect("encode");
        wire.num_queries += 1;
        assert!(matches!(
            wire.decode(
                NonZeroUsize::new(4).unwrap(),
                crate::deep_ali_fri::TEST_LIMITS
            ),
            Err(WireError::VerifierQueryCountMismatch { .. })
        ));
    }

    /// A payload carrying nothing but a large `domain_size` must be refused
    /// before the domain vector is built.
    ///
    /// The ordering is what makes this a resource-admission test rather than a
    /// shape test: the payload also has empty `roots`, which would otherwise be
    /// reported first as `EmptyProof`. Observing `DomainExceedsLimit` therefore
    /// proves the limit was checked before both the allocation and the remaining
    /// shape checks. `2^27` elements is about 512 MiB of `BabyBear`, so the
    /// defect this pins is a memory-amplification one, reachable from a single
    /// integer in the request body.
    #[test]
    fn an_oversized_domain_is_refused_before_any_allocation() {
        let wire = WireBoundProof {
            quotient_len: 8,
            domain_size: 1u64 << 27,
            trace_height: 8,
            deep_points: Vec::new(),
            num_queries: 4,
            proof: WireFriProof {
                roots: Vec::new(),
                final_value: 0,
                query_proofs: Vec::new(),
                query_indices: Vec::new(),
            },
        };
        let limits = VerifierLimits {
            max_domain_size: 1 << 12,
            max_terminal_layer: 1 << 12,
        };
        assert_eq!(
            wire.decode(NonZeroUsize::new(4).unwrap(), limits).err(),
            Some(WireError::DomainExceedsLimit {
                declared: 1u64 << 27,
                max: 1 << 12,
            }),
            "an oversized domain must be refused at admission, not after allocation"
        );
    }

    #[test]
    fn an_arithmetically_invalid_domain_is_still_reported_as_a_shape_error() {
        // Shape is checked before policy, so a non-power-of-two size keeps its
        // own diagnostic rather than being reported as an oversize.
        for bad in [0u64, 1, 3, 6, 1u64 << 40] {
            let wire = WireBoundProof {
                quotient_len: 8,
                domain_size: bad,
                trace_height: 8,
                deep_points: Vec::new(),
                num_queries: 4,
                proof: WireFriProof {
                    roots: Vec::new(),
                    final_value: 0,
                    query_proofs: Vec::new(),
                    query_indices: Vec::new(),
                },
            };
            let limits = VerifierLimits {
                max_domain_size: 1 << 12,
                max_terminal_layer: 1 << 12,
            };
            assert_eq!(
                wire.decode(NonZeroUsize::new(4).unwrap(), limits).err(),
                Some(WireError::BadDomainSize(bad)),
                "domain_size {bad} should be a shape error"
            );
        }
    }

    #[test]
    fn admission_boundary_is_inclusive_at_the_configured_maximum() {
        // The limit is a maximum admitted size, so exactly `max` is admitted and
        // `2 * max` is not. The honest proof's own domain is small, so a limit
        // equal to it must still decode.
        let out = honest();
        let wire = WireBoundProof::encode(&out).expect("encode");
        let n = wire.domain_size as usize;
        let exact = VerifierLimits {
            max_domain_size: n,
            max_terminal_layer: 1 << 20,
        };
        assert!(
            wire.decode(NonZeroUsize::new(4).unwrap(), exact).is_ok(),
            "a domain exactly at the configured maximum must be admitted"
        );
        let below = VerifierLimits {
            max_domain_size: n / 2,
            max_terminal_layer: 1 << 20,
        };
        assert_eq!(
            wire.decode(NonZeroUsize::new(4).unwrap(), below).err(),
            Some(WireError::DomainExceedsLimit {
                declared: wire.domain_size,
                max: n / 2,
            }),
            "one element below the needed size must be refused"
        );
    }
}
