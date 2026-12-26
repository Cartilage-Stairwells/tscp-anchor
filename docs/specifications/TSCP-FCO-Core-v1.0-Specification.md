# TSCP-FCO-Core v1.0 — Constitutional Specification

**Document ID:** TSCP-FCO-CORE-SPEC-1.0  
**Version:** 1.0 (review baseline)  
**Status:** PROPOSED — documentation-only; implementation and formal verification NOT ESTABLISHED  
**Date:** 2026-12-26  
**Repository:** Cartilage-Stairwells/tscp-anchor  
**Branch:** spec/tscp-fco-core-v1.0

## 1. Purpose

This specification defines the constitutional boundary for the FCO and its relationship to the TSCP custody plane and the REO evolution plane.

The governing invariant is:

\[
\boxed{Authority(FCO)=0}
\]

The FCO is an evidence-bearing boundary object. It preserves references to observations, artifacts, identities, transformations, and validation inputs. It does not decide truth, grant permission, approve deployment, or authorize a state transition.

The REO (Resonance Evaluation Object) is a separate exploratory object. It may record a resonance assessment, investigation note, or recommendation. It does not validate custody and cannot authorize or cause a custody transition.

The purpose of this separation is to prevent a useful signal from silently becoming an authority claim.

## 2. Compatibility with existing TSCP invariants

This document supplements, and does not supersede, the repository's existing custody invariants.

The existing VERIFICATION_INVARIANTS.md defines Authority Neutrality and states that a verification receipt grants no authority or permission:

\[
\forall r:\ Authority(r)=\bot
\]

It explicitly rejects consuming a receipt as authorization to deploy, ship, or act.

**Consequently, a custody receipt remains non-authorizing.** A previous architectural sketch placed an “authority-bearing result” downstream of the receipt. That wording is not adopted here because it conflicts with the existing canonical invariant.

The compatible chain is:

~~~text
Transformation Event
        |
        v
       FCO
  Evidence Envelope
        |
        v
Independent Validator
        |
        v
Custody Receipt
(authority = none)
        |
        v
Separate policy / governance decision
        |
        v
New, explicitly authorized Transformation Event (if approved)
~~~

The receipt may report a validation outcome. It cannot itself grant authority to act. Any authority-bearing decision must originate in a separately defined policy or governance mechanism, with its own identity, scope, evidence, and audit record.

## 3. Normative terms

The terms **MUST**, **MUST NOT**, **SHOULD**, and **MAY** are normative.

- **FCO:** the evidence-boundary object defined by this specification. The acronym is retained without expansion pending an authoritative project definition.
- **REO:** Resonance Evaluation Object; an exploratory signal object.
- **Custody receipt:** an append-only record of a validator's scoped result and the evidence references it examined. It is not a permission.
- **Transformation event:** a newly identified operation that creates or derives an object from a source object.
- **Independent validator:** a validator whose identity, execution, inputs, and trust dependencies are separately identifiable. Independence is an evidence requirement, not an adjective that can be self-awarded.
- **Authority:** permission or authorization to perform an action or cause a governed state transition.

## 4. Constitutional rules

### Rule 1 — Evidence is not truth

An FCO MAY state that observations were recorded, artifacts were present, hashes matched, or declared checks passed.

An FCO MUST NOT represent those facts as proof that observations are complete, that the source is truthful, or that the represented real-world claim is true unless a separately specified and evidenced argument supports that stronger claim.

\[
Evidence(x) \ne Truth(x)
\]

A hash establishes byte identity relative to the digest and procedure used. It does not establish the truth, provenance, completeness, or legitimacy of the hashed content.

### Rule 2 — FCO has no authority

The FCO MUST NOT contain an affirmative authorization, permission, approval, promotion, or deployment grant.

Its authority boundary MUST be represented as the literal value "none" in the machine contract. Validators MUST reject any FCO that declares a different authority scope or enables authority transfer.

\[
Authority(FCO)=\bot
\]

No downstream consumer may interpret FCO presence, completeness, validation, or successful hashing as permission to act.

### Rule 3 — Resonance is not custody authority

REO MAY contain a resonance score, exploratory notes, candidate patterns, or recommendations.

REO MUST NOT be an input that independently changes custody status, creates a custody receipt, approves a transformation, or grants authority.

\[
ResonanceScore(x) \not\Rightarrow CustodyAuthority(x)
\]

The implementation SHOULD represent resonance and custody using distinct types and interfaces, rather than relying only on field names or prose.

### Rule 4 — Evolution cannot rewrite custody

A recommendation MUST NOT mutate, overwrite, or retroactively reinterpret an existing custody record.

A decision to act on a recommendation MUST create a separately identified decision record and, where work proceeds, a new transformation event with new evidence and a new custody evaluation.

~~~text
REO recommendation
        |
        v
Explicit policy / human decision
        |
        v
New transformation event
        |
        v
New FCO and new custody evaluation
~~~

Prior records remain addressable and unchanged.

### Rule 5 — Identity and lineage are explicit

An FCO MUST preserve the source identity as a distinct field. A normalized or transformed identity MUST NOT silently replace the source identity.

Where normalization changes an identifier, the FCO MUST record the normalization procedure/version and the relationship between source identity and derived identity. The invariant is preservation of the original identity and traceable derivation—not equality between an original identifier and a normalized identifier that may legitimately differ.

### Rule 6 — Validation is scoped

The independent validator MUST validate only declared, mechanically checkable properties within its specified trust boundary, including:

- schema and version conformance;
- required identity and lineage fields;
- artifact and digest consistency;
- declared evidence-reference integrity;
- mutation or forbidden-transition detection;
- authority-boundary conformance.

The validator MUST NOT claim to determine real-world truth, assign intrinsic value, score ideas, rank evolution paths, or make governance decisions.

A passing validator result means only that the specified checks passed for the supplied inputs under the recorded validator identity and execution context.

## 5. Separation of planes

### 5.1 TSCP custody plane

The custody plane answers:

> Was the declared continuity and evidence relationship preserved under the specified checks?

It consumes FCO evidence references and validator results. It produces a custody receipt whose authority remains "none".

### 5.2 Evolution plane

The evolution plane answers:

> Is this pattern or possibility worth further investigation?

It consumes exploratory information and produces REO signals or recommendations. It does not modify custody state.

### 5.3 The membrane

The FCO boundary prevents information from one plane from silently acquiring the semantics of the other.

~~~text
             Transformation Event
                      |
                      v
                 +---------+
                 |   FCO   |
                 | Evidence|
                 +---------+
                   /     \
                  /       \
                 v         v
       Custody Plane     Evolution Plane
       -------------     --------------
       Validator         REO evaluation
       Receipt           Recommendation
       Authority: none   Authority: none

       Separate policy / governance decision
       is required before any authorized action.
~~~

No direct REO-to-custody or REO-to-authority transition is permitted.

## 6. Machine contract direction

The following is an illustrative contract direction, not yet an adopted JSON Schema. The final schema MUST pin a JSON Schema dialect, define strict property handling, and make the authority boundary machine-enforceable.

~~~json
{
  "fco_version": "1.0",
  "identity": {
    "object_id": "",
    "source_identity": "",
    "transformation_id": "",
    "lineage_reference": "",
    "normalization": null
  },
  "evidence": {
    "observations": [],
    "hashes": [],
    "artifacts": [],
    "timestamps": []
  },
  "assessment": {
    "custody_checks": [],
    "validation_inputs": []
  },
  "interpretation": {
    "resonance_score": null,
    "exploration_notes": [],
    "recommendations": []
  },
  "boundary": {
    "authority_scope": "none",
    "authority_transfer_allowed": false
  }
}
~~~

Contract requirements:

1. boundary.authority_scope MUST be constrained to the single value "none".
2. boundary.authority_transfer_allowed MUST be constrained to false.
3. Unknown authority-bearing fields MUST be rejected, not silently ignored.
4. The schema MUST distinguish source identity from derived/normalized identity.
5. The schema MUST distinguish evidence references from interpretation.
6. The schema MUST NOT make a resonance score a required custody input.
7. Schema validity MUST NOT be described as proof of truth or proof of independent execution.

The word “immutable” refers to the protocol rule that an accepted record is not edited in place. JSON itself does not provide storage immutability. Append-only custody, content addressing, access controls, and independently verifiable history are separate implementation requirements.

## 7. Validator requirements

The validator is deliberately narrow.

### Required responsibilities

- Validate the selected schema version.
- Validate identity and lineage structure.
- Recompute and compare declared artifact digests using the declared algorithms.
- Verify that referenced evidence artifacts are present and match their declared identities.
- Detect mutation of protected prior records when prior commitments are supplied.
- Reject forbidden transitions and any non-"none" authority declaration.
- Emit a machine-readable result bound to validator identity, version, inputs, and execution context.

### Explicit non-responsibilities

- Determine whether an observation is true.
- Decide whether an artifact is valuable.
- Score or rank ideas.
- Recommend policy.
- Approve deployment, release, promotion, or expenditure.
- Infer authority from a successful validation.

### Independence boundary

A validator is not independent merely because it has a different name or process. Its independence claim MUST be supported by recorded implementation identity, build identity, execution provenance, input custody, and disclosure of shared dependencies or trust roots. Where those facts are unavailable, independence status MUST be reported as NOT ESTABLISHED.

## 8. Custody receipt requirements

A custody receipt MUST record at minimum:

- receipt schema/version;
- FCO identity and digest;
- validator identity and version;
- validator build/execution identity where available;
- exact input references and digest results;
- checks performed and their individual outcomes;
- limitations, missing inputs, and unresolved trust assumptions;
- timestamp and receipt identity;
- explicit authority.granted = false and authority.jurisdiction_crossed = false, consistent with the existing TSCP invariant.

A receipt MUST NOT contain an affirmative permission or promotion grant. A receipt status such as PASS or VERIFIED is scoped to the checks actually performed and MUST NOT be interpreted as universal truth or authorization.

## 9. Formal verification strategy

Formalization MUST prove the separation properties of the model, not claim that the model discovers truth.

The Lean design SHOULD use distinct types for evidence, interpretation, custody results, and authority decisions. It SHOULD make forbidden conversions unrepresentable or prove that no permitted constructor produces them.

Target properties:

1. **FCO authority neutrality:** every well-formed FCO has authority scope "none".
2. **Receipt neutrality:** every custody receipt grants no authority.
3. **REO separation:** an REO recommendation alone cannot construct or alter a custody receipt.
4. **Lineage preservation:** source identity remains present and unchanged across a transformation record; any derived identity is linked by an explicit derivation record.
5. **Evidence precondition:** validator acceptance implies the declared evidence-completeness predicate for the specified validation profile.
6. **Append-only evolution:** a new transformation creates a new event/record rather than mutating a prior custody record.

Illustrative theorem names (not Lean declarations and not proof claims):

~~~lean
theorem fco_authority_neutrality :
  WellFormedFCO fco -> fco.boundary.authorityScope = .none

theorem receipt_authority_neutrality :
  ValidReceipt receipt -> receipt.authority.granted = false

theorem reo_cannot_authorize_custody :
  REORecommendation r -> ¬ GrantsCustodyAuthority r

theorem source_identity_preserved :
  Transform source event = result ->
  result.sourceIdentity = source.identity

theorem validator_requires_declared_evidence :
  ValidatorAccepts profile fco ->
  EvidenceComplete profile fco
~~~

These are proof targets. They are NOT established theorems until implemented, compiled under the pinned Lean toolchain, and independently inspected for axioms, sorry, and build-root coverage.

## 10. Implementation sequence and gates

| Phase | Artifact | Exit condition |
|---|---|---|
| 1 | This specification | Review of compatibility, terminology, and normative rules |
| 2 | fco.schema.json | Pinned dialect; positive and negative schema tests |
| 3 | reo.schema.json | Distinct exploratory contract; no custody authority fields |
| 4 | custody-receipt.schema.json | Receipt neutrality mechanically constrained |
| 5 | Validator implementation | Adversarial tests for malformed identity, digest mismatch, mutation, and forbidden authority transitions |
| 6 | Lean formalization | Pinned-toolchain build; proof and axiom/sorry inventory |
| 7 | Evidence package | Reproducible test outputs, hashes, build identity, and independent review |

No phase inherits a PASS from the previous phase. Each exit condition requires its own evidence.

## 11. Non-claims and unresolved decisions

This specification does not claim:

- that an FCO implementation already exists;
- that any schema or validator is implemented;
- that any Lean theorem in Section 9 has been proved;
- that validator independence has been established;
- that a receipt proves real-world truth;
- that a receipt grants authority;
- that any production deployment or commercial assurance is ready.

The following remain open for explicit design review:

1. The authoritative expansion, if any, of the acronym FCO.
2. The canonical identity and lineage model and its relation to existing TSCP receipt structures.
3. The JSON Schema dialect and canonicalization rules.
4. The exact validator trust model and independent-verification procedure.
5. The Lean module boundaries and pinned build roots.
6. The compatibility mapping to existing receipt fields and Authority Neutrality invariant.

## 12. Governing statement

\[
\boxed{\text{Continuity Under Transformation}}
\]

The system is designed to preserve a verifiable account of what happened while allowing new transformations and explorations to occur.

**Evidence can inform a decision. It cannot impersonate the authority to make that decision.**

---

## Provenance and status

- **Actor:** ChatGPT, assisting the repository owner
- **Platform:** GitHub
- **Account/seat:** Connected GitHub account; exact human seat attribution NOT ESTABLISHED by this commit
- **Repository:** Cartilage-Stairwells/tscp-anchor
- **Branch:** spec/tscp-fco-core-v1.0
- **Path:** docs/specifications/TSCP-FCO-Core-v1.0-Specification.md
- **Base revision:** 0599792c6a02add371a8786619171e311905198b
- **Activity:** Documentation-only specification proposal
- **Work status:** Draft committed to isolated branch; no PR opened
- **Evidence status:** GitHub commit response is available; schema, validator, Lean proofs, and independent review NOT ESTABLISHED
