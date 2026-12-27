# Vendored telemetry record schema — provenance

`telemetry-evidence.schema.json` in this directory is a byte-identical
vendored copy of the canonical telemetry record schema, enforced by
`verify_custody_receipts.py` (A11 record-schema enforcement).

- Source repository: `Cartilage-Stairwells/canonical-algo-spec`
- Source path: `schemas/telemetry-evidence.schema.json`
- Source pull request: #10, head `90f2d0af843f5fc4b2573e73d1f284da2e4b2c9b`
- Git blob ID (provenance only): `b13522aecdd30c947cf7e37a2bd2f3507dd1efe4`
- Raw-byte SHA-256 (runtime pin): `96ad75824a013deb4bfc48b6794fa640d0258b42ab8c1682b592f8956844c3cd`
- Size: 5,377 bytes

The verifier asserts the raw-byte SHA-256 pin at load; a mismatch is a
hard error, never a fallback. Runtime fetching from canonical-algo-spec
is prohibited (offline, deterministic admission path).

The enforced contract is the pinned schema plus the A11 validation
profile (`format: date-time` asserted under an explicit RFC 3339
profile; see the verifier). Schema updates require the canonical
change to be reviewed there first, then a tscp-anchor change updating
the vendored bytes, the SHA-256 pin, this provenance record, and the
controls together. Never update one side silently.

Boundary: schema conformance of declared records only. This does not
establish producer authenticity, collector identity, measurement
truth, or collection during the claimed execution.
HOLD — SOUNDNESS OPEN; no merge or promotion follows from this.
