import hashlib
import json
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
from verify_custody_receipts import verify_receipt  # noqa: E402
from unit.test_verifier_v2 import make_case, write_json  # noqa: E402

ROLES = ("HARDWARE_SNAPSHOT", "MINER_BINARY", "POOL_SESSION", "SHARE_WINDOW")
KINDS = ["BUILD_IDENTITY", "EXECUTION_RECORD", "TARGET_BINDING", "SCOPE_RESULT",
         "GATE_RECORD", "LIFECYCLE_HISTORY", "ALGORITHM_TELEMETRY_BUNDLE"]


def make_telemetry_case(root: Path, evidence_class: str = "SYNTHETIC_FIXTURE"):
    evidence_root = root / "telemetry" / "evidence"
    evidence_root.mkdir(parents=True)
    identity = {"hostId": "host-fixture", "canonical": "algo/etchash@1",
                "adapterId": "miner-fixture", "poolEndpointId": "pool-fixture"}
    refs = []
    for role in ROLES:
        record_id = "id-" + role
        record = {
            "schemaVersion": "1.0", "recordId": record_id, "recordType": role,
            "evidenceClass": evidence_class, "subject": identity,
            "payload": {"fixture": True},
        }
        rel = "records/" + role.lower() + ".json"
        digest = write_json(evidence_root / rel, record)
        refs.append({"role": role, "recordId": record_id, "path": rel, "sha256": digest})
    manifest = {
        "schemaVersion": "1.0", "bundleId": "bundle-fixture",
        "evidenceClass": evidence_class, "identity": identity, "records": refs,
    }
    manifest_path = root / "telemetry" / "manifest.json"
    manifest_digest = write_json(manifest_path, manifest)
    origin = "SYNTHETIC_TEST_ONLY" if evidence_class == "SYNTHETIC_FIXTURE" else "PRODUCER_REPORTED"
    canonical_receipt = {
        "schema_version": "1.0", "receipt_id": "bridge-receipt-1",
        "receipt_class": "EVIDENCE_BUNDLE_CUSTODY",
        "subject": {
            "bundle_id": "bundle-fixture", "evidence_class": evidence_class,
            "host_id": identity["hostId"], "canonical": identity["canonical"],
            "adapter_id": identity["adapterId"], "pool_endpoint_id": identity["poolEndpointId"],
        },
        "bundle_manifest_sha256": manifest_digest,
        "verifier": {
            "tool": "canonical-algo-spec/tools/evidence_bundle.py", "result": "VERIFIED",
            "implementation": {"bridge_sha256": "a" * 64, "bundle_verifier_sha256": "b" * 64},
        },
        "records": [
            {"evidence_id": x["recordId"], "path": x["path"], "sha256": x["sha256"],
             "record_type": x["role"], "evidence_class": evidence_class}
            for x in refs
        ],
        "disposition": "VERIFIED", "reason_codes": [], "origin": origin,
        "emitted_at": "2026-12-23T18:00:00Z", "limitations": ["test only"],
    }
    receipt_path = root / "telemetry" / "receipt.json"
    receipt_digest = write_json(receipt_path, canonical_receipt)
    wrapper_payload = {
        "receipt_path": "telemetry/receipt.json", "receipt_sha256": receipt_digest,
        "manifest_path": "telemetry/manifest.json", "manifest_sha256": manifest_digest,
        "evidence_root": "telemetry/evidence",
    }

    def patch(evidence):
        evidence["payload"].update(wrapper_payload)
        evidence["origin"] = origin

    parent_path, parent = make_case(
        root, evidence_patch={"ALGORITHM_TELEMETRY_BUNDLE": patch}, kinds=KINDS
    )
    return parent_path, parent


def rebind_wrapper(parent_path: Path, root: Path, mutate):
    parent = json.loads(parent_path.read_text())
    ref = next(x for x in parent["evidence_refs"] if x["evidence_id"] == "ev-algorithm_telemetry_bundle")
    wrapper_path = root / ref["path"]
    wrapper = json.loads(wrapper_path.read_text())
    mutate(wrapper)
    ref["sha256"] = write_json(wrapper_path, wrapper)
    write_json(parent_path, parent)


def mutate_identity_bundle(parent_path: Path, root: Path, field: str, value, *, remove=False):
    manifest_path = root / "telemetry" / "manifest.json"
    manifest = json.loads(manifest_path.read_text())
    if remove:
        manifest["identity"].pop(field, None)
    else:
        manifest["identity"][field] = value

    subject_fields = {
        "hostId": "host_id",
        "canonical": "canonical",
        "adapterId": "adapter_id",
        "poolEndpointId": "pool_endpoint_id",
    }
    receipt_path = root / "telemetry" / "receipt.json"
    receipt = json.loads(receipt_path.read_text())
    subject_key = subject_fields[field]
    if remove:
        receipt["subject"].pop(subject_key, None)
    else:
        receipt["subject"][subject_key] = value

    receipt_by_role = {item["record_type"]: item for item in receipt["records"]}
    for manifest_ref in manifest["records"]:
        record_path = root / "telemetry" / "evidence" / manifest_ref["path"]
        record = json.loads(record_path.read_text())
        if remove:
            record["subject"].pop(field, None)
        else:
            record["subject"][field] = value
        digest = write_json(record_path, record)
        manifest_ref["sha256"] = digest
        receipt_by_role[manifest_ref["role"]]["sha256"] = digest

    manifest_digest = write_json(manifest_path, manifest)
    receipt["bundle_manifest_sha256"] = manifest_digest
    receipt_digest = write_json(receipt_path, receipt)

    def update_wrapper(wrapper):
        wrapper["payload"]["manifest_sha256"] = manifest_digest
        wrapper["payload"]["receipt_sha256"] = receipt_digest

    rebind_wrapper(parent_path, root, update_wrapper)


class AlgorithmTelemetryAdmissionTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)

    def tearDown(self):
        self.tmp.cleanup()

    def test_valid_synthetic_bundle_is_limited_not_promoted(self):
        path, _ = make_telemetry_case(self.root)
        result = verify_receipt(path, self.root)
        self.assertEqual(result.disposition, "LIMITED")
        self.assertIn("W_AUTHENTICITY_UNVERIFIED", result.reason_codes)
        self.assertFalse(any(code.startswith("E_ALGORITHM_TELEMETRY_") for code in result.reason_codes))

    def test_real_observed_remains_producer_reported(self):
        path, _ = make_telemetry_case(self.root, "REAL_OBSERVED")
        result = verify_receipt(path, self.root)
        self.assertEqual(result.disposition, "LIMITED")
        self.assertFalse(any(code.startswith("E_ALGORITHM_TELEMETRY_") for code in result.reason_codes))

    def test_declared_bundle_remains_producer_reported(self):
        path, _ = make_telemetry_case(self.root, "DECLARED")
        result = verify_receipt(path, self.root)
        self.assertEqual(result.disposition, "LIMITED")
        self.assertFalse(any(code.startswith("E_ALGORITHM_TELEMETRY_") for code in result.reason_codes))

    def test_manifest_tamper_rejected(self):
        path, _ = make_telemetry_case(self.root)
        target = self.root / "telemetry" / "manifest.json"
        target.write_bytes(target.read_bytes() + b" ")
        result = verify_receipt(path, self.root)
        self.assertEqual(result.disposition, "FAILED")
        self.assertIn("E_ALGORITHM_TELEMETRY_DIGEST_MISMATCH", result.reason_codes)

    def test_record_tamper_rejected(self):
        path, _ = make_telemetry_case(self.root)
        target = self.root / "telemetry/evidence/records/miner_binary.json"
        target.write_bytes(target.read_bytes() + b" ")
        result = verify_receipt(path, self.root)
        self.assertEqual(result.disposition, "FAILED")
        self.assertIn("E_ALGORITHM_TELEMETRY_DIGEST_MISMATCH", result.reason_codes)

    def test_path_traversal_rejected(self):
        path, _ = make_telemetry_case(self.root)
        rebind_wrapper(path, self.root, lambda e: e["payload"].update(evidence_root="../outside"))
        result = verify_receipt(path, self.root)
        self.assertEqual(result.disposition, "FAILED")
        self.assertIn("E_ALGORITHM_TELEMETRY_PATH_ESCAPE", result.reason_codes)

    def test_independent_observation_escalation_rejected(self):
        path, _ = make_telemetry_case(self.root)
        rebind_wrapper(path, self.root, lambda e: e.update(origin="INDEPENDENTLY_OBSERVED"))
        result = verify_receipt(path, self.root)
        self.assertEqual(result.disposition, "FAILED")
        self.assertIn("E_ALGORITHM_TELEMETRY_ORIGIN_ESCALATION", result.reason_codes)

    def test_replayed_wrapper_for_another_execution_rejected(self):
        path, _ = make_telemetry_case(self.root)
        rebind_wrapper(path, self.root, lambda e: e.update(execution_id="other-execution"))
        result = verify_receipt(path, self.root)
        self.assertEqual(result.disposition, "FAILED")
        self.assertIn("E_IDENTITY_MISMATCH", result.reason_codes)


    def test_missing_telemetry_identity_fields_rejected_after_digest_rebinding(self):
        for field in ("hostId", "canonical", "adapterId", "poolEndpointId"):
            with self.subTest(field=field):
                case_root = self.root / ("missing-" + field)
                case_root.mkdir()
                path, _ = make_telemetry_case(case_root)
                mutate_identity_bundle(path, case_root, field, None, remove=True)
                result = verify_receipt(path, case_root)
                self.assertEqual(result.disposition, "FAILED")
                self.assertIn("E_ALGORITHM_TELEMETRY_SCHEMA", result.reason_codes)

    def test_non_string_and_empty_telemetry_identity_fields_rejected(self):
        for field in ("hostId", "canonical", "adapterId", "poolEndpointId"):
            for value in (7, ""):
                with self.subTest(field=field, value=value):
                    case_root = self.root / ("invalid-" + field + "-" + str(value))
                    case_root.mkdir()
                    path, _ = make_telemetry_case(case_root)
                    mutate_identity_bundle(path, case_root, field, value)
                    result = verify_receipt(path, case_root)
                    self.assertEqual(result.disposition, "FAILED")
                    self.assertIn("E_ALGORITHM_TELEMETRY_SCHEMA", result.reason_codes)

    def test_noncanonical_algorithm_identifier_rejected(self):
        case_root = self.root / "malformed-canonical"
        case_root.mkdir()
        path, _ = make_telemetry_case(case_root)
        mutate_identity_bundle(path, case_root, "canonical", "etchash@1")
        result = verify_receipt(path, case_root)
        self.assertEqual(result.disposition, "FAILED")
        self.assertIn("E_ALGORITHM_TELEMETRY_SCHEMA", result.reason_codes)


if __name__ == "__main__":
    unittest.main(verbosity=2)
