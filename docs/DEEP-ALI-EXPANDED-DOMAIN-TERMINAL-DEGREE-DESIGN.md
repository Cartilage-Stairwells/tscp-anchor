# DEEP-ALI expanded-domain and terminal-degree design

Status: DESIGN PROPOSAL — NOT IMPLEMENTED, NOT FROZEN, NOT A SOUNDNESS THEOREM
Date: 2026-12-18
Parent implementation: staging/deep-ali-fri-index-binding-2026-12-18
Parent commit: 3c3d958fb7fa81e1d0995eef0d0799cdb0e15d7f
Tracking blocker: Cartilage-Stairwells/tscp-anchor#86

## 1. Purpose and scope

This note specifies a coherent candidate architecture for closing the source-confirmed gap in which the current FRI routine proves fold consistency but does not enforce the DEEP quotient degree bound.

The proposal is intentionally bounded to:
- binding the trace evaluations used by the DEEP identity to an expanded evaluation domain;
- enforcing the trace-column degree bound;
- enforcing the combined DEEP quotient degree bound;
- defining a nontrivial, authenticated terminal FRI layer.

It does not select a production query count, claim a target security level, settle the global DEEP/FRI transcript design, or prove the total protocol soundness theorem. It is a design artifact for review before implementation.

## 2. Source facts re-confirmed

The following source facts were read from the parent branch at commit 3c3d958fb7fa81e1d0995eef0d0799cdb0e15d7f.

1. crates/prover-server/src/deep_ali_identity.rs:
   - The prover interpolates each H-row trace column over the H-point two-adic subgroup.
   - For each DEEP point z_j it constructs q_j(X) = (t_j(X) - t_j(z_j)) / (X - z_j).
   - It combines q_j with transcript weights alpha_j. The algebraic target is degree at most H-2.
   - It currently chooses the quotient evaluation size from the trimmed coefficient count, yielding N=H in the generic maximum-degree case.
   - It currently commits the original H-row trace matrix and requires quotient domain size to equal trace height. It opens a trace row at the FRI index and uses the quotient-domain point at that same index.

2. crates/prover-server/src/deep_ali_fri.rs:
   - primitive_root(n) derives the two-adic root from BabyBear generator 31.
   - two_adic_domain(n) emits omega^i in natural order.
   - The documented pairing is i and i+n/2, which are x and -x.
   - The current quotient bridge pads only to next_power_of_two(quotient coefficient count), not to a blowup domain.

3. crates/oracle-layer/src/fri.rs:
   - fri_fold_step pairs the first half and second half, computes even and odd parts, and folds to x^2.
   - fold_domain maps the first half by squaring.
   - The fold routine assumes the domain is correctly ordered and nonzero; it is not itself a domain validator.

4. crates/oracle-layer/src/fri_query.rs and fri_protocol.rs:
   - Current FRI folds all the way to one leaf.
   - FriCommitment carries one final_value.
   - The verifier checks fold consistency and the final constant, but a fold-to-one terminal value does not enforce the target degree bound.
   - The staging branch now binds x, -x, and folded Merkle leaf indices to transcript-derived positions, and validates verifier-owned query cardinality.

5. crates/oracle-layer/src/merkle.rs:
   - MerkleTree::open(index) and verify_opening(commitment, leaf_count, opening) support authenticating individual leaves, including both leaves of a two-leaf terminal tree.
   - The existing trace MMCS path uses commit_matrix and open_batch for row commitments.

## 3. Algebraic bounds

Let H be the trace height, and let each trace column be represented by its unique interpolant t_j(X) of degree at most H-1 over the original H-point subgroup.

For each DEEP point z_j, define:

q_j(X) = (t_j(X) - t_j(z_j)) / (X - z_j).

Since the numerator vanishes at z_j, q_j is a polynomial with degree at most H-2.

For transcript-derived coefficients alpha_j, define:

Q(X) = sum_j alpha_j q_j(X).

Therefore deg Q <= H-2. The cross-multiplied identity used by the current verifier is:

Q(x) * product_k(x - z_k)
  = sum_j alpha_j * (t_j(x) - t_j(z_j)) * product_{k != j}(x - z_k).

The product factors belong to the identity check; they do not increase the degree of Q itself.

A separate degree statement is needed for the trace columns: every t_j must have degree at most H-1. The trace-column statement and quotient statement are distinct obligations and must not be conflated.

## 4. Candidate domain geometry

Candidate blowup: b=2.
Candidate FRI evaluation size: N=2H.
Candidate number of binary folds: r=log2(H).
Candidate terminal domain size: N / 2^r = 2.

The fold recurrence for a polynomial of degree at most d is:

d_(k+1) <= floor(d_k / 2).

After r=log2(H) folds:
- trace-column bound d <= H-1 gives residual degree <= floor((H-1)/H)=0;
- quotient bound d <= H-2 gives residual degree <= floor((H-2)/H)=0.

Thus each FRI instance must end with a constant polynomial on the two-point terminal domain. Both terminal evaluations must be equal, and both must be authenticated against the final root.

This is a candidate construction, not a selected security profile. The query soundness error, grinding effects, field/domain assumptions, and total composition bound still require a formal analysis.

### 4.1 BabyBear capacity

BabyBear has two-adicity 27. N=2H must fit a supported two-adic domain of size at most 2^27. Therefore this candidate requires H <= 2^26.

The existing trace-height validator permits heights through 2^27. It must be tightened or parameterized if this candidate is adopted. This is a field-capacity constraint only; it does not establish a security level.

### 4.2 Exact subgroup embedding and row order

Let omega_N be the primitive N-th root and omega_H the primitive H-th root produced by the same generator convention. For N=2H, omega_H = omega_N^2.

The original H-point trace subgroup is therefore represented by the even-indexed positions of the N-point LDE domain:
- original trace row j corresponds to LDE index 2j;
- the LDE domain is omega_N^i for i in [0,N);
- FRI's x/-x pair for i in [0,N/2) is at i and i+N/2.

The implementation must test this exact relation against the repository's FFT output order. It must not assume that row indices remain unchanged after expansion.

## 5. Trace commitment and low-degree binding

### 5.1 Authoritative trace commitment

The current identity-bound wire payload carries a proof-created trace commitment; it does not take an independently fixed H-row trace root as a public input. The candidate protocol can therefore make the N-row trace LDE matrix the authoritative trace commitment:
1. Interpolate each input trace column from its H original subgroup values.
2. Evaluate each interpolant at all N points of the expanded domain.
3. Commit the resulting N-by-width matrix with the existing MMCS matrix commitment.
4. Define the protocol trace as the restriction of this committed degree-<H polynomial to the original H-point subgroup. Those H values occur at even LDE indices 2j.

This changes the trace-commitment semantics from an H-row matrix root to an N-row LDE matrix root. The new wire version must state that explicitly. It avoids pretending that an H-row commitment authenticates arbitrary N-domain positions.

If a higher-level protocol later supplies an independently fixed H-row trace root, the current proposal does not link that external root to the LDE root. That case needs a separately specified and analyzed consistency proof; do not infer that two independently created roots are linked.

The versioned p3-commit 0.6.1 MMCS interface was checked: Mmcs::commit accepts a vector of matrices, including different dimensions, and open_batch uses a global index with a documented bit-shift mapping for shorter matrices. This makes a shared multi-matrix commitment mechanically available, but does not by itself prove that two matrices encode the same polynomial. In particular, sampling a few even-index openings to compare H trace rows with LDE rows has only the mismatch-fraction soundness of spot checks; a degree-<H difference can be nonzero at just one of H subgroup points. Do not present that as a strong equality proof. See https://docs.rs/p3-commit/0.6.1/p3_commit/trait.Mmcs.html.

### 5.2 Conservative per-column trace degree test

The first implementation should avoid a random-linear-combination batching lemma. Commit the complete N-by-width trace LDE matrix as one matrix. At each FRI round:
1. For every trace column, fold its evaluation vector with the same beta and the same x/-x domain pairing.
2. Place the folded columns into one matrix of height N/2^r and width W.
3. Commit that folded matrix as the next trace-FRI layer root.
4. At each sampled pair, open the two current trace rows and the next folded row. Verify the fold equation independently for every column.

This proves each trace column against the degree-at-most-H-1 target, rather than proving only one random linear combination of columns. The trace LDE matrix root is also the initial root of this trace-FRI chain, so no duplicate trace commitment or spot-check equality claim is needed.

A random-linear-combination optimization may be considered later: sample nonzero rho only after the trace-LDE root, form T[i]=sum_c rho_c*trace_lde[i,c], and FRI-test T. It requires a formal soundness lemma for the chance that an out-of-bound column matrix nevertheless produces an in-bound combination. It is not part of the conservative baseline.

The versioned p3-commit 0.6.1 MMCS API supports committing multiple matrices and opening their rows together. That capability does not remove the transcript-phase dependency: the trace root must be absorbed before DEEP challenges, while Q is not defined until after the DEEP evaluations and alpha challenges. A single joint trace-plus-Q root would therefore require a duplicate trace commitment and a separate consistency proof. The baseline keeps separate trace and quotient root chains, with shared fold challenges and query indices.

## 6. Quotient LDE and DEEP identity checks

1. Construct Q(X) from the same interpolated trace polynomials and the same DEEP evaluations used in the identity.
2. Reject unless the quotient coefficient vector has length at most H-1, corresponding to degree at most H-2. The verifier's target bound is protocol data, not a proof-declared quotient_len.
3. Evaluate Q over the same N-point domain and commit it as a separate quotient-FRI initial vector/root after the DEEP values and alpha coefficients are fixed.
4. Keep the trace-LDE matrix root as the initial root of the trace-column FRI chain. Keep the quotient vector root as the initial root of the quotient FRI chain.
5. For each fold round, sample one beta only after both current roots (trace and quotient) are absorbed. Fold every trace column and Q with that same beta; commit the next trace matrix and quotient vector under their respective roots; absorb both roots before the next beta.
6. Use one shared pair-index query schedule for both chains. At each pair, authenticate the trace rows and quotient values at x and -x, plus the folded values in the next layer.
7. Check every trace-column fold equation, the quotient fold equation, and the cross-multiplied DEEP identity independently at both x and -x, using authenticated trace-row values and verifier-replayed alpha_j values.

Every DEEP point z_j must be outside the full N-point LDE domain, not merely outside the original H-point trace subgroup. Otherwise x-z_j can be zero at a queried LDE point and the quotient identity's denominator semantics are invalid.

The DEEP points z_j must be pairwise distinct and outside the full N-point LDE domain. Sample them with rejection sampling; duplicate points are not admissible because they can merge denominator factors and weaken the per-query evaluation constraints. Each alpha_j must be sampled from the nonzero field F* with rejection sampling. A zero alpha_j would remove that query's DEEP evaluation from the combined quotient and leave it unconstrained by this identity. The DEEP values y_j=t_j(z_j) must be derived or authenticated under the protocol's transcript and commitment rules. A transported value alone is not evidence that it is the evaluation of the committed trace polynomial.

## 7. Pair-index query semantics

The verifier should sample a pair index i in [0,N/2), not treat a single arbitrary index as though it were both the x and -x position.

Each sampled pair requires:
- trace-FRI row openings at i and i+N/2, carrying every trace column;
- quotient-FRI scalar openings at i and i+N/2;
- the per-round folded trace-row and quotient-scalar openings derived from pair index i.

The FRI query proof format must state pair-index semantics explicitly. Existing query_indices currently range over N and are reduced modulo each round's half-size. That legacy representation should not be reused ambiguously in the expanded protocol. The proof decoder must enforce exactly the verifier-owned number of pair queries.

At later fold rounds, the pair index is reduced modulo the current half-domain size. At the final two-leaf layer, the authenticated terminal index is i mod 2.

## 8. Two-leaf terminal proof format

The trace-column FRI chain commits one N-row matrix of width W at each layer; the quotient FRI chain commits one N-row vector at each layer. The proof must carry:
- exactly r+1 roots for the trace chain and r+1 roots for the quotient chain, including both final two-leaf roots;
- two authenticated terminal openings for indices 0 and 1 in each chain (the trace opening returns W values; the quotient opening returns one value);
- per-query trace and quotient fold openings for exactly r rounds.

Verifier checks:
1. Both root counts are exactly r+1 for N initial leaves and a two-leaf terminal layer.
2. Both terminal openings for each chain verify against that chain's final root with verifier-known dimensions.
3. The terminal leaf indices are exactly 0 and 1.
4. For every trace column, the two terminal values are equal; the two quotient terminal values are equal. This enforces residual degree zero for all claimed bounds.
5. For each query pair i, the final folded trace row and quotient value verify at index i mod 2 and equal the corresponding authenticated terminal values.
6. Every earlier round's x, -x, and folded openings are bound to the exact transcript-derived positions and roots; each trace column and Q must satisfy its fold equation.

The existing single final_value field is insufficient and must not be treated as the terminal degree proof. The new protocol-specific FRI module must use verifier-known matrix order and dimensions; no hand-rolled Merkle root computation should be introduced.

## 9. Transcript schedule requirements

A single, fully specified transcript is still required. The current code uses separate DEEP and FRI challenger constructions; this proposal does not claim they are unified. The following is the candidate order for the conservative per-column trace path.

1. Absorb protocol/version, field and commitment identifiers, public inputs, H, N, blowup, degree bounds, domain generator/order, fold schedule, verifier-owned pair-query count, and grinding parameters.
2. Prover commits the complete trace LDE matrix; absorb its root. This is also the initial trace-FRI root.
3. Sample pairwise-distinct DEEP points z_j and queried column indices from the transcript using a specified rejection sampler that excludes the entire N-point LDE domain. If these are instead externally fixed query statements, absorb and validate that statement here.
4. Prover supplies y_j values claiming t_j(z_j); absorb every y_j before sampling the DEEP combination coefficients.
5. Sample each alpha_j from F* only after the y_j values are fixed in the transcript; reject zero coefficients.
6. Prover forms Q and commits its N evaluations as the initial quotient-FRI root; absorb that root.
7. For each fold round, sample beta only after both current roots (trace and quotient) have been absorbed. Fold every trace column and Q with that beta; commit the next trace matrix and quotient vector under their respective roots; absorb both roots before sampling the next beta.
8. Prover supplies both terminal openings (indices 0 and 1) for each chain; verify them against the final trace and quotient roots. The terminal values are already bound by those roots; the opening paths themselves need not be transcript-absorbed.
9. After both terminal roots are absorbed and their openings are validated, sample exactly the verifier-owned number of pair indices independently with replacement from [0,N/2), using unbiased rejection sampling.

The pair-query count must be a distinct verifier-owned setting from the legacy raw-index query count used by the current FRI API. Do not silently reuse `TSCP_DEEP_ALI_FRI_QUERIES`, whose existing meaning is tied to the legacy proof path. A candidate new setting is `TSCP_DEEP_ALI_FRI_PAIR_QUERIES`; the name and production value remain NOT FROZEN. It must be positive, required at startup, and bound into the transcript.

The quotient degree proof plus random identity checks is what must force each y_j to equal the evaluation of the committed low-degree trace polynomial at z_j; a transported y_j is not trusted merely because it was absorbed. The soundness proof must explicitly analyze the possibility of incorrect y_j values and cancellations in the alpha-weighted combined identity.

At minimum, the final transcript contract must bind, in a canonical encoding:
- protocol/version identifier;
- field identifier and commitment/hash configuration;
- H, N, blowup b, trace degree bound H-1, quotient degree bound H-2;
- domain generator and ordering convention;
- fold factor and exact number of folds;
- trace-LDE commitment root;
- any public/original-trace commitment and its consistency proof, if applicable;
- DEEP query statement, sampled points/columns, and supplied y_j evaluations;
- all DEEP combination coefficients alpha_j;
- the trace-LDE / trace-FRI initial root;
- the quotient-FRI initial root;
- every per-round root before the challenge used to fold that round;
- all terminal roots before pair-index sampling;
- verifier-owned pair-query count and any grinding/PoW parameters.

The trace and quotient FRI chains share one beta and pair-index schedule, but retain separate roots because the trace commitment must be absorbed before DEEP challenges while Q cannot be committed until after alpha is sampled. Both current roots must be absorbed before each shared beta; both next roots must be absorbed before the next beta. Pair indices are sampled only after all layer roots and both terminal roots are bound.

The exact challenge order, rejection sampler, canonical encoding, and domain-separation labels must be frozen in a protocol specification and tested with prover/verifier transcript replay. No challenge may be sampled from an unbound or prover-selectable parameter.

## 10. Compatibility boundary and existing FRI callers

The new two-leaf, degree-bounded protocol must not silently change the existing shared FRI API or its serialized artifacts. The caller inventory was checked against the parent branch source and repository code search.

Confirmed consumers of the legacy fri_prove/fri_verify or FriProof/FriCommitment API include:
- crates/prover-server/src/deep_ali_fri.rs — existing DEEP-ALI-to-FRI bridge;
- crates/prover-server/src/deep_ali_identity.rs — identity-bound verifier/prover path;
- crates/tscp-verifier/src/oracle_bridge.rs — typed proof serialization, decoding, in-process verification, timing, and golden-vector tests;
- crates/oracle-layer/benches/stark_prove.rs — FRI performance benchmark;
- crates/oracle-layer/tests/fri_0_6_1_correctness.rs — API smoke test;
- crates/oracle-layer/src/fri_protocol.rs — FriCommitment and commit/verify transcript helpers and tests.

The tscp-verifier bridge implements tscp-fri-proof-serialization-v1. Its CONTRACT.md specifies a single final_value, the complete root chain, query indices, and three openings per round. The bridge tests assert canonical bytes, frozen fixture equality, fixed proof/transcript digests, decode/re-verify behavior, mutation sensitivity, and malformed-input rejection. Those are compatibility gates, not incidental implementation details.

Required isolation:
1. Do not change the semantics or layout of legacy FriProof or FriCommitment.
2. Do not change fri_prove/fri_verify default behavior or tscp-fri-proof-serialization-v1 bytes as part of the DEEP-ALI degree-bound work.
3. Add a separate degree-bounded FRI module/API with distinct proof and commitment types, explicit target degree/final-layer size, pair-index semantics, and two authenticated terminal openings.
4. Reuse only lower-level primitives whose contracts are compatible (for example, the existing fold operation after validating its domain assumptions, and the existing MMCS Merkle opening API).
5. Define a new versioned serialization contract for the new proof type if it crosses the tscp-verifier artifact boundary. Do not overload the v1 magic/version or reinterpret its final_value field.
6. Add regression tests that the v1 golden fixture and digests remain byte-identical after the new API is introduced.

This inventory is based on source/code-search results for the listed paths; it is not a claim that every transitive or downstream consumer has been exhaustively audited. Before modifying any shared FRI primitive, rerun the caller inventory and inspect the exact call sites on the implementation base branch.

## 11. Required adversarial and positive tests

### Domain and embedding
- H=2 and small power-of-two fixtures: original row j equals LDE row 2j.
- Confirm omega_H = omega_N^2 and natural FFT output ordering.
- Reject N=0, non-power-of-two N, unsupported N, H>2^26 for b=2, malformed domain length, noncanonical domain, and invalid x/-x pairing.
- Reject every DEEP point that lies in the expanded N-point domain.

### Trace LDE and degree
- Honest columns of degree H-1 pass.
- A column of degree H or higher fails the degree test.
- For the conservative per-column path, mutate one column's LDE values and demonstrate that its trace-FRI degree test rejects. Verify the trace-matrix and quotient-vector root order and dimensions at every layer.
- Mutate a trace-LDE row opening, index, or value; reject.
- If the optional random-linear-combination optimization is implemented later, mutate rho coefficients or their transcript order; reject.
- If an original H-row commitment is retained, mutate one side of the original/LDE consistency relation; reject.

### Quotient
- Honest Q of degree H-2 passes.
- A polynomial of degree H-1 and a polynomial at or above the configured bound fail.
- Mutate Q(x), Q(-x), a trace row, a DEEP value, a DEEP point, or alpha; reject.
- Check the identity at both members of every sampled pair.

### FRI terminal and query
- Both terminal leaves authenticate; the T values are equal across leaves and the Q values are equal across leaves for valid in-bound polynomials.
- Unequal terminal values reject even if all supplied query paths are individually valid.
- Wrong terminal index, wrong leaf count, wrong terminal root, or altered terminal value rejects.
- Alter the last folded opening to the other terminal leaf or to a mismatching value; reject.
- Root count exactly matches log2(N/2)+1.
- Pair-index count equals the verifier-owned count; zero and off-by-one counts reject.
- All malformed proof shapes return structured errors/rejection, never panic.

### Transcript
- Prover and verifier replay identical trace/quotient roots, shared betas, DEEP points, alpha coefficients, and pair indices. If optional rho batching is implemented later, replay rho as well.
- Alter every bound parameter/root/phase ordering independently; reject.
- Test that no challenge is sampled before all commitments on which it depends have been absorbed.

## 12. Implementation sequence

1. Freeze the mathematical contract and transcript schedule, including the external trace-binding question.
2. Add pure domain helpers and tests for N=2H, subgroup embedding, x/-x pairing, and BabyBear capacity.
3. Add trace-column interpolation-to-LDE helpers and tests; do not change the active verifier yet.
4. Implement a bounded FRI API with explicit initial size, target degree, terminal size 2, pair-index semantics, and authenticated terminal openings.
5. Test the FRI degree-bound API independently using honest degree H-1 / H-2 polynomials and out-of-bound controls.
6. Implement the trace-LDE commitment and conservative per-column degree test. Treat random-linear-combination batching as a later optimization requiring its own soundness lemma.
7. Implement quotient LDE commitment and pairwise DEEP identity checks.
8. Integrate a single transcript schedule with explicit domain separation and verifier-owned configuration.
9. Add wire decoders and HTTP route tests for every shape/configuration boundary.
10. Run format, Clippy, full release tests, and focused adversarial tests in CI. Update the issue with exact run IDs and test counts.

No step should be represented as complete merely because a local helper test passes.

## 13. Open decisions / blockers

- **Trace commitment semantics:** Is the LDE matrix root the authoritative trace commitment, or must the proof additionally bind to an independently fixed H-row trace root? If the latter, specify the consistency proof.
- **Column degree test:** conservative per-column FRI baseline; random-linear-combination batching is deferred until its soundness bound is formalized.
- **DEEP query derivation:** verifier-sampled DEEP points/columns versus a separately committed public query statement. Current transported IdentityQuery metadata is not by itself a verifier-random challenge.
- **Transcript unification:** exact challenger type, domain separation, observation order, and encoding.
- **Parameter profile:** pair-query count (separate from legacy raw-index count), blowup, FRI query soundness, grinding, and total error composition. Candidate setting name `TSCP_DEEP_ALI_FRI_PAIR_QUERIES` is not frozen.
- **Field/domain edge:** confirm the implementation's maximum supported root and generator convention with executable tests before freezing H<=2^26.

Until these decisions are closed and the theorem is reviewed, the protocol remains OPEN / UNFROZEN / UNPROVEN / UNIMPLEMENTED / UNPROMOTED.

## 14. Provenance and evidence boundary

- Repository: Cartilage-Stairwells/tscp-anchor
- Parent branch: staging/deep-ali-fri-index-binding-2026-12-18
- Parent source commit: 3c3d958fb7fa81e1d0995eef0d0799cdb0e15d7f
- Design branch: design/deep-ali-trace-lde-terminal-2026-12-18
- Activity: ChatGPT connected GitHub integration — source review and design documentation
- Account/account_ref: NOT_ESTABLISHED
- App/seat: NOT_ASSIGNED
- Evidence status: source facts re-read from GitHub; design is proposed, not implemented or independently proven
