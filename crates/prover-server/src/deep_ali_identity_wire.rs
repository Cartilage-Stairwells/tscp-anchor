//! Wire format for the fully bound path (membership + trace commitment +
//! checked DEEP-ALI identity), exposed at `POST /verify/deep-ali/full`.
//!
//! The quotient proof is carried by the existing `WireBoundProof` codec, so the
//! invariants already established there — canonical residues, derived domain,
//! transported query count — apply unchanged. The bounded identity profile
//! additionally transports a versioned trace-combination FRI proof and the
//! trace-root openings that link its scalar oracle to the committed matrix.

use serde::{Deserialize, Serialize};
use std::num::NonZeroUsize;

use crate::deep_ali_identity::{
    IdentityBoundOutput, IdentityDegreeBoundOutput, IdentityQuery, TraceCommitment, TraceRowOpening,
};
use crate::deep_ali_wire::{WireBoundProof, WireBoundedProof, WireError, WireOpening};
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
        if out.queries.len() != out.deep_evals.len() {
            return Err(WireError::DeepQueryArrayMismatch {
                points: out.queries.len(),
                columns: out.queries.len(),
                evaluations: out.deep_evals.len(),
            });
        }
        let required_openings = out.proof.query_indices.len();
        if out.openings.len() != required_openings {
            return Err(WireError::QueryCountMismatch {
                declared: required_openings,
                transported: out.openings.len(),
            });
        }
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
            columns.push(
                u32::try_from(q.column).map_err(|_| WireError::LengthOverflow {
                    field: "identity column",
                })?,
            );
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
                index: u64::try_from(opening.index).map_err(|_| WireError::LengthOverflow {
                    field: "trace opening index",
                })?,
                row,
                proof_digests,
            });
        }

        Ok(Self {
            base,
            trace_width: u64::try_from(out.trace_width).map_err(|_| WireError::LengthOverflow {
                field: "trace width",
            })?,
            trace_commitment,
            columns,
            deep_evals,
            openings,
        })
    }

    pub fn decode(
        &self,
        required_queries: NonZeroUsize,
        limits: crate::deep_ali_fri::VerifierLimits,
    ) -> Result<(IdentityBoundOutput, usize), WireError> {
        // Inherits the base decoder's admission-before-allocation gate.
        let (base, num_queries) = self.base.decode(required_queries, limits)?;
        if self.openings.len() != required_queries.get() {
            return Err(WireError::QueryCountMismatch {
                declared: required_queries.get(),
                transported: self.openings.len(),
            });
        }
        let order = BabyBear::ORDER_U64 as u32;
        let trace_width =
            usize::try_from(self.trace_width).map_err(|_| WireError::LengthOverflow {
                field: "trace width",
            })?;
        if trace_width == 0 {
            return Err(WireError::TraceWidthZero);
        }
        if self.trace_commitment.len() != 1 {
            return Err(WireError::TraceCommitmentCapShape {
                digests: self.trace_commitment.len(),
            });
        }
        let expected_path_len = base.domain_size.trailing_zeros() as usize;
        for (position, opening) in self.openings.iter().enumerate() {
            if opening.row.len() != trace_width {
                return Err(WireError::TraceOpeningShape {
                    position,
                    field: "row elements",
                    expected: trace_width,
                    got: opening.row.len(),
                });
            }
            if opening.proof_digests.len() != expected_path_len {
                return Err(WireError::TraceOpeningShape {
                    position,
                    field: "Merkle path digests",
                    expected: expected_path_len,
                    got: opening.proof_digests.len(),
                });
            }
        }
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
                column: usize::try_from(column).map_err(|_| WireError::LengthOverflow {
                    field: "identity column",
                })?,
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
                index: usize::try_from(w.index).map_err(|_| WireError::LengthOverflow {
                    field: "trace opening index",
                })?,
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
                trace_width,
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
        let (decoded, num_queries) = back
            .decode(
                NonZeroUsize::new(4).unwrap(),
                crate::deep_ali_fri::TEST_LIMITS,
            )
            .expect("decode");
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
        let (decoded, num_queries) = wire
            .decode(
                NonZeroUsize::new(4).unwrap(),
                crate::deep_ali_fri::TEST_LIMITS,
            )
            .expect("decode");
        let mut ch = challenger();
        assert!(verify_identity_bound(&decoded, &mut ch, num_queries).is_err());
    }

    #[test]
    fn deep_query_columns_must_match_the_point_array() {
        let out = honest();
        let mut wire = WireIdentityProof::encode(&out).expect("encode");
        wire.columns.pop();
        assert!(matches!(
            wire.decode(
                NonZeroUsize::new(4).unwrap(),
                crate::deep_ali_fri::TEST_LIMITS
            ),
            Err(WireError::DeepQueryArrayMismatch { .. })
        ));
    }

    #[test]
    fn deep_evaluations_must_match_the_point_array() {
        let out = honest();
        let mut wire = WireIdentityProof::encode(&out).expect("encode");
        wire.deep_evals.pop();
        assert!(matches!(
            wire.decode(
                NonZeroUsize::new(4).unwrap(),
                crate::deep_ali_fri::TEST_LIMITS
            ),
            Err(WireError::DeepQueryArrayMismatch { .. })
        ));
    }

    #[test]
    fn deep_points_must_match_the_column_array() {
        let out = honest();
        let mut wire = WireIdentityProof::encode(&out).expect("encode");
        wire.base.deep_points.pop();
        assert!(matches!(
            wire.decode(
                NonZeroUsize::new(4).unwrap(),
                crate::deep_ali_fri::TEST_LIMITS
            ),
            Err(WireError::DeepQueryArrayMismatch { .. })
        ));
    }

    #[test]
    fn trace_opening_count_must_match_verifier_owned_fri_count() {
        let out = honest();
        let mut wire = WireIdentityProof::encode(&out).expect("encode");
        wire.openings.pop();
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
    fn identity_wire_rejects_a_reduced_proof_query_count() {
        let out = honest();
        let mut wire = WireIdentityProof::encode(&out).expect("encode");
        wire.base.num_queries = 3;
        assert!(matches!(
            wire.decode(
                NonZeroUsize::new(4).unwrap(),
                crate::deep_ali_fri::TEST_LIMITS
            ),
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
            wire.decode(
                NonZeroUsize::new(4).unwrap(),
                crate::deep_ali_fri::TEST_LIMITS
            ),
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

/// The bounded identity payload: identity data plus the terminal layer and the
/// verifier-owned degree bound.
///
/// The full identity HTTP route decodes this bounded representation using the
/// verifier-owned degree bound before it admits the terminal layer.
///
/// The base is `WireBoundedProof`, so the plain route's admission-before-allocation
/// gate, terminal shape checks, fold-count check and canonical-residue checks all
/// apply unchanged. This type adds only what the identity check needs on top.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WireIdentityDegreeBound {
    /// Bounded identity wire protocol version. Version 2 includes trace
    /// proximity proof and trace-root linkage.
    pub profile_version: u32,
    /// Quotient proof, domain, points, heights, terminal layer and fold count.
    pub base: WireBoundedProof,
    pub trace_width: u64,
    /// Merkle cap digests of the trace commitment.
    pub trace_commitment: Vec<[u32; 8]>,
    /// Column index per query, in query order.
    pub columns: Vec<u32>,
    /// `t_i(z_i)`, one per query, in query order.
    pub deep_evals: Vec<u32>,
    pub openings: Vec<WireTraceOpening>,
    /// A bounded FRI proof for the alpha-weighted selected trace columns.
    /// Encoded with quotient_len=trace_height and the same codeword domain.
    pub trace_combo: WireBoundedProof,
    /// Trace-root openings linking the trace-combination FRI oracle to the
    /// committed row matrix at its query indices.
    pub trace_combo_openings: Vec<WireTraceOpening>,
    /// `k` in "the quotient is close to a polynomial of degree < 2^k".
    pub log_degree_bound: u32,
}

impl WireIdentityDegreeBound {
    pub fn encode(out: &IdentityDegreeBoundOutput) -> Result<Self, WireError> {
        if out.trace_height < 2 {
            return Err(WireError::TraceComboProfileMismatch);
        }
        // Validate parallel identity arrays before indexing one by another.
        if out.queries.len() != out.deep_evals.len() {
            return Err(WireError::DeepQueryArrayMismatch {
                points: out.queries.len(),
                columns: out.queries.len(),
                evaluations: out.deep_evals.len(),
            });
        }
        // Trace openings follow FRI query indices, not DEEP identity queries.
        if out.openings.len() != out.proof.query_indices.len() {
            return Err(WireError::QueryCountMismatch {
                declared: out.proof.query_indices.len(),
                transported: out.openings.len(),
            });
        }
        if out.trace_combo_openings.len() != out.trace_combo_proof.query_indices.len() {
            return Err(WireError::QueryCountMismatch {
                declared: out.trace_combo_proof.query_indices.len(),
                transported: out.trace_combo_openings.len(),
            });
        }
        if out.trace_combo_proof.query_indices.len() != out.proof.query_indices.len() {
            return Err(WireError::QueryCountMismatch {
                declared: out.proof.query_indices.len(),
                transported: out.trace_combo_proof.query_indices.len(),
            });
        }
        for (position, opening) in out.trace_combo_openings.iter().enumerate() {
            if opening.index != out.trace_combo_proof.query_indices[position] {
                return Err(WireError::TraceComboProfileMismatch);
            }
        }
        let deep_points: Vec<BabyBear> = out.queries.iter().map(|q| q.point).collect();
        // The identity output is not a plain FRI output, so the base codec is fed
        // the fields it needs. Cloning here keeps `encode_bounded`'s signature and
        // its admission behaviour untouched.
        let base_out = crate::deep_ali_fri::DeepAliFriDegreeBoundOutput {
            proof: out.proof.clone(),
            domain: out.domain.clone(),
            quotient_len: out.quotient_len,
            domain_size: out.domain_size,
            trace_height: out.trace_height,
            deep_points,
            log_degree_bound: out.log_degree_bound,
        };
        let base = WireBoundedProof::encode_bounded(&base_out)?;
        let trace_combo_out = crate::deep_ali_fri::DeepAliFriDegreeBoundOutput {
            proof: out.trace_combo_proof.clone(),
            domain: out.domain.clone(),
            quotient_len: out.trace_height - 1,
            domain_size: out.domain_size,
            trace_height: out.trace_height,
            deep_points: Vec::new(),
            log_degree_bound: out.log_degree_bound,
        };
        let trace_combo = WireBoundedProof::encode_bounded(&trace_combo_out)?;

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
            columns.push(
                u32::try_from(q.column).map_err(|_| WireError::LengthOverflow {
                    field: "identity column",
                })?,
            );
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
                index: u64::try_from(opening.index).map_err(|_| WireError::LengthOverflow {
                    field: "trace opening index",
                })?,
                row,
                proof_digests,
            });
        }

        let mut trace_combo_openings = Vec::with_capacity(out.trace_combo_openings.len());
        for (i, opening) in out.trace_combo_openings.iter().enumerate() {
            let mut row = Vec::with_capacity(opening.row.len());
            for (k, v) in opening.row.iter().enumerate() {
                row.push(canonical(
                    *v,
                    "trace_combo_opening_row",
                    i * opening.row.len() + k,
                )?);
            }
            let mut proof_digests = Vec::with_capacity(opening.proof.len());
            for d in &opening.proof {
                let mut cells = [0u32; 8];
                for (k, cell) in cells.iter_mut().enumerate() {
                    *cell = canonical(d[k], "trace_combo_opening_proof_digests", 0)?;
                }
                proof_digests.push(cells);
            }
            trace_combo_openings.push(WireTraceOpening {
                index: u64::try_from(opening.index).map_err(|_| WireError::LengthOverflow {
                    field: "trace-combination opening index",
                })?,
                row,
                proof_digests,
            });
        }

        Ok(Self {
            profile_version: 2,
            base,
            trace_width: u64::try_from(out.trace_width).map_err(|_| WireError::LengthOverflow {
                field: "trace width",
            })?,
            trace_commitment,
            columns,
            deep_evals,
            openings,
            trace_combo,
            trace_combo_openings,
            log_degree_bound: out.log_degree_bound,
        })
    }

    /// Decode and admit. Semantic checks that need the field algebra (row width
    /// against `trace_width`, column bounds, trace height against the domain) stay
    /// with `verify_identity_degree_bounded`, which already rejects them; this
    /// layer owns shape, counts and canonical residues only.
    pub fn decode(
        &self,
        required_queries: NonZeroUsize,
        required_log_degree_bound: u32,
        limits: crate::deep_ali_fri::VerifierLimits,
    ) -> Result<(IdentityDegreeBoundOutput, usize), WireError> {
        if self.profile_version != 2 {
            return Err(WireError::ProtocolVersionMismatch {
                claimed: self.profile_version,
                required: 2,
            });
        }
        if self.log_degree_bound != required_log_degree_bound {
            return Err(WireError::DegreeBoundMismatch {
                claimed: self.log_degree_bound,
                required: required_log_degree_bound,
            });
        }
        // The trusted exponent constrains terminal shape before allocation.
        let (base, num_queries) =
            self.base
                .decode_bounded(required_queries, limits, required_log_degree_bound)?;
        if base.trace_height < 2 {
            return Err(WireError::TraceComboProfileMismatch);
        }
        let (trace_combo, trace_combo_queries) =
            self.trace_combo
                .decode_bounded(required_queries, limits, required_log_degree_bound)?;
        if trace_combo_queries != num_queries
            || trace_combo.domain_size != base.domain_size
            || trace_combo.trace_height != base.trace_height
            || trace_combo.quotient_len != base.trace_height - 1
            || trace_combo.log_degree_bound != base.log_degree_bound
            || !trace_combo.deep_points.is_empty()
            || trace_combo.domain != base.domain
        {
            return Err(WireError::TraceComboProfileMismatch);
        }

        if self.openings.len() != required_queries.get() {
            return Err(WireError::QueryCountMismatch {
                declared: required_queries.get(),
                transported: self.openings.len(),
            });
        }
        if self.trace_combo_openings.len() != required_queries.get() {
            return Err(WireError::QueryCountMismatch {
                declared: required_queries.get(),
                transported: self.trace_combo_openings.len(),
            });
        }

        let order = BabyBear::ORDER_U64 as u32;
        let trace_width =
            usize::try_from(self.trace_width).map_err(|_| WireError::LengthOverflow {
                field: "trace width",
            })?;
        if trace_width == 0 {
            return Err(WireError::TraceWidthZero);
        }
        if self.trace_commitment.len() != 1 {
            return Err(WireError::TraceCommitmentCapShape {
                digests: self.trace_commitment.len(),
            });
        }
        let expected_path_len = base.domain_size.trailing_zeros() as usize;
        for (position, opening) in self.openings.iter().enumerate() {
            if opening.row.len() != trace_width {
                return Err(WireError::TraceOpeningShape {
                    position,
                    field: "row elements",
                    expected: trace_width,
                    got: opening.row.len(),
                });
            }
            if opening.proof_digests.len() != expected_path_len {
                return Err(WireError::TraceOpeningShape {
                    position,
                    field: "Merkle path digests",
                    expected: expected_path_len,
                    got: opening.proof_digests.len(),
                });
            }
        }
        for (position, opening) in self.trace_combo_openings.iter().enumerate() {
            if opening.row.len() != trace_width {
                return Err(WireError::TraceOpeningShape {
                    position,
                    field: "trace-combination row elements",
                    expected: trace_width,
                    got: opening.row.len(),
                });
            }
            if opening.proof_digests.len() != expected_path_len {
                return Err(WireError::TraceOpeningShape {
                    position,
                    field: "trace-combination Merkle path digests",
                    expected: expected_path_len,
                    got: opening.proof_digests.len(),
                });
            }
        }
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
                column: usize::try_from(column).map_err(|_| WireError::LengthOverflow {
                    field: "identity column",
                })?,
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
                index: usize::try_from(w.index).map_err(|_| WireError::LengthOverflow {
                    field: "trace opening index",
                })?,
                row,
                proof: proof_digests,
            });
        }

        let mut trace_combo_openings = Vec::with_capacity(self.trace_combo_openings.len());
        for (i, w) in self.trace_combo_openings.iter().enumerate() {
            let index = usize::try_from(w.index).map_err(|_| WireError::LengthOverflow {
                field: "trace-combination opening index",
            })?;
            if index != trace_combo.proof.query_indices[i] {
                return Err(WireError::TraceComboProfileMismatch);
            }
            let mut row = Vec::with_capacity(w.row.len());
            for &v in &w.row {
                if v >= order {
                    return Err(WireError::NonCanonical {
                        field: "trace_combo_opening_row",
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
                            field: "trace_combo_opening_proof_digests",
                            index: i,
                            value: d[k],
                        });
                    }
                    *cell = BabyBear::from_u32(d[k]);
                }
                proof_digests.push(cells);
            }
            trace_combo_openings.push(TraceRowOpening {
                index,
                row,
                proof: proof_digests,
            });
        }

        Ok((
            IdentityDegreeBoundOutput {
                proof: base.proof,
                domain: base.domain,
                quotient_len: base.quotient_len,
                domain_size: base.domain_size,
                trace_height: base.trace_height,
                trace_width,
                trace_commitment,
                queries,
                deep_evals,
                openings,
                trace_combo_proof: trace_combo.proof,
                trace_combo_openings,
                log_degree_bound: base.log_degree_bound,
            },
            num_queries,
        ))
    }
}

#[cfg(test)]
mod bounded_identity_wire_tests {
    use super::*;
    use crate::deep_ali_identity::honest_bounded_identity;
    use std::num::NonZeroUsize;

    fn limits() -> crate::deep_ali_fri::VerifierLimits {
        crate::deep_ali_fri::TEST_LIMITS
    }

    fn queries() -> NonZeroUsize {
        NonZeroUsize::new(4).expect("nonzero")
    }

    /// An honest bounded identity proof survives transport unchanged.
    ///
    /// This is transport fidelity only; the HTTP handler has end-to-end tests.
    #[test]
    fn bounded_identity_wire_round_trips() {
        let out = honest_bounded_identity();
        let wire = WireIdentityDegreeBound::encode(&out).expect("encode");
        let (back, num_queries) = wire.decode(queries(), 3, limits()).expect("decode");

        assert_eq!(back.domain_size, out.domain_size, "domain size");
        assert_eq!(back.trace_height, out.trace_height, "trace height");
        assert_eq!(back.trace_width, out.trace_width, "trace width");
        assert_eq!(back.quotient_len, out.quotient_len, "quotient length");
        assert_eq!(
            back.log_degree_bound, out.log_degree_bound,
            "the verifier-owned bound must survive transport"
        );
        assert_eq!(back.queries.len(), out.queries.len(), "query count");
        assert_eq!(
            back.deep_evals.len(),
            out.deep_evals.len(),
            "deep eval count"
        );
        assert_eq!(back.openings.len(), out.openings.len(), "opening count");
        assert_eq!(
            back.trace_combo_openings.len(),
            out.trace_combo_openings.len(),
            "trace-combination opening count"
        );
        assert_eq!(
            back.trace_combo_proof.query_indices, out.trace_combo_proof.query_indices,
            "trace-combination FRI query indices"
        );
        assert_eq!(num_queries, 4, "the derived query count is returned");
    }

    #[test]
    fn bounded_decoder_rejects_an_old_identity_profile_version() {
        let out = honest_bounded_identity();
        let mut wire = WireIdentityDegreeBound::encode(&out).expect("encode");
        wire.profile_version = 1;
        assert!(matches!(
            wire.decode(queries(), 3, limits()),
            Err(WireError::ProtocolVersionMismatch {
                claimed: 1,
                required: 2
            })
        ));
    }

    #[test]
    fn bounded_decoder_rejects_missing_trace_combo_openings() {
        let out = honest_bounded_identity();
        let mut wire = WireIdentityDegreeBound::encode(&out).expect("encode");
        wire.trace_combo_openings.pop();
        assert!(matches!(
            wire.decode(queries(), 3, limits()),
            Err(WireError::QueryCountMismatch { .. })
        ));
    }

    #[test]
    fn bounded_decoder_rejects_trace_combo_profile_substitution() {
        let out = honest_bounded_identity();
        let mut wire = WireIdentityDegreeBound::encode(&out).expect("encode");
        wire.trace_combo.quotient_len = wire.base.trace_height;
        assert!(matches!(
            wire.decode(queries(), 3, limits()),
            Err(WireError::TraceComboProfileMismatch)
        ));
    }

    #[test]
    fn bounded_decoder_rejects_trace_combo_opening_index_substitution() {
        let out = honest_bounded_identity();
        let mut wire = WireIdentityDegreeBound::encode(&out).expect("encode");
        wire.trace_combo_openings[0].index = wire.trace_combo_openings[0].index.wrapping_add(1);
        assert!(matches!(
            wire.decode(queries(), 3, limits()),
            Err(WireError::TraceComboProfileMismatch)
        ));
    }

    #[test]
    fn encoder_refuses_mismatched_parallel_identity_arrays_without_panicking() {
        let mut out = honest_bounded_identity();
        out.deep_evals.pop();
        assert!(matches!(
            WireIdentityDegreeBound::encode(&out),
            Err(WireError::DeepQueryArrayMismatch { .. })
        ));
    }

    #[test]
    fn bounded_decoder_rejects_wrong_trace_commitment_cap_shape() {
        let out = honest_bounded_identity();
        let mut wire = WireIdentityDegreeBound::encode(&out).expect("encode");
        wire.trace_commitment.push(wire.trace_commitment[0]);
        assert!(matches!(
            wire.decode(queries(), 3, limits()),
            Err(WireError::TraceCommitmentCapShape { digests: 2 })
        ));
    }

    #[test]
    fn bounded_decoder_rejects_wrong_trace_opening_shapes_before_conversion() {
        let out = honest_bounded_identity();
        let mut row_wire = WireIdentityDegreeBound::encode(&out).expect("encode");
        row_wire.openings[0].row.pop();
        assert!(matches!(
            row_wire.decode(queries(), 3, limits()),
            Err(WireError::TraceOpeningShape {
                field: "row elements",
                ..
            })
        ));

        let mut path_wire = WireIdentityDegreeBound::encode(&out).expect("encode");
        path_wire.openings[0].proof_digests.pop();
        assert!(matches!(
            path_wire.decode(queries(), 3, limits()),
            Err(WireError::TraceOpeningShape {
                field: "Merkle path digests",
                ..
            })
        ));
    }

    #[test]
    fn encoder_requires_one_trace_opening_per_fri_query() {
        let mut out = honest_bounded_identity();
        let required = out.proof.query_indices.len();
        assert_eq!(out.openings.len(), required);
        out.openings.pop();
        assert!(matches!(
            WireIdentityDegreeBound::encode(&out),
            Err(WireError::QueryCountMismatch {
                declared,
                transported
            }) if declared == required && transported + 1 == required
        ));
    }

    #[test]
    fn encoder_refuses_columns_that_do_not_fit_the_wire_integer() {
        let mut out = honest_bounded_identity();
        out.queries[0].column = usize::MAX;
        assert!(matches!(
            WireIdentityDegreeBound::encode(&out),
            Err(WireError::LengthOverflow {
                field: "identity column"
            })
        ));
    }

    #[test]
    fn proof_cannot_select_the_degree_bound_used_for_decoding() {
        let out = honest_bounded_identity();
        let mut wire = WireIdentityDegreeBound::encode(&out).expect("encode");
        wire.log_degree_bound = 2;
        assert!(matches!(
            wire.decode(queries(), 3, limits()),
            Err(WireError::DegreeBoundMismatch {
                claimed: 2,
                required: 3
            })
        ));
    }

    /// A non-canonical residue in the trace commitment is refused at decode.
    #[test]
    fn a_non_canonical_trace_commitment_is_refused() {
        let out = honest_bounded_identity();
        let mut wire = WireIdentityDegreeBound::encode(&out).expect("encode");
        wire.trace_commitment[0][0] = u32::MAX;
        assert!(
            matches!(
                wire.decode(queries(), 3, limits()),
                Err(WireError::NonCanonical {
                    field: "trace_commitment",
                    ..
                })
            ),
            "a non-canonical commitment residue must be refused"
        );
    }

    /// A transported opening count that disagrees with the required query count
    /// is refused.
    #[test]
    fn a_wrong_opening_count_is_refused() {
        let out = honest_bounded_identity();
        let mut wire = WireIdentityDegreeBound::encode(&out).expect("encode");
        wire.openings.pop();
        assert!(
            matches!(
                wire.decode(queries(), 3, limits()),
                Err(WireError::QueryCountMismatch { .. })
            ),
            "an opening count that disagrees with the query count must be refused"
        );
    }
}
