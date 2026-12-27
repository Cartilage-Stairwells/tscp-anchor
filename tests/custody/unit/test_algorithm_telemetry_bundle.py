import hashlib
import json
import sys
import tempfile
import unittest
from unittest import mock
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
from verify_custody_receipts import (  # noqa: E402
    TELEMETRY_RECORD_SCHEMA_PATH,
    TELEMETRY_RECORD_SCHEMA_SHA256,
    _UnsupportedSchemaError,
    _load_telemetry_record_schema,
    _parse_telemetry_record_schema,
    _telemetry_record_schema_violations,
    verify_receipt,
)
from unit.test_verifier_v2 import make_case, write_json  # noqa: E402

ROLES = ("HARDWARE_SNAPSHOT", "MINER_BINARY", "POOL_SESSION", "SHARE_WINDOW")
KINDS = ["BUILD_IDENTITY", "EXECUTION_RECORD", "TARGET_BINDING", "SCOPE_RESULT",
         "GATE_RECORD", "LIFECYCLE_HISTORY", "ALGORITHM_TELEMETRY_BUNDLE"]


def make_telemetry_record(role: str, evidence_class: str, identity: dict):
    """Schema-valid record per role and evidence class (A11 fixture
    migration): class-correct source, capturedAt, and role payload."""
    if evidence_class == "REAL_OBSERVED":
        source = {"sourceType": "LOCAL_AGENT", "collectorId": "collector-fixture",
                  "collectorVersion": "1.0", "rawArtifactSha256": "c" * 64}
    elif evidence_class == "DECLARED":
        source = {"sourceType": "OPERATOR_DECLARATION",
                  "declarationRef": "declaration-fixture"}
    else:
        source = {"sourceType": "FIXTURE_GENERATOR", "fixtureId": "fixture-1"}
    payloads = {
        "HARDWARE_SNAPSHOT": {"deviceId": "device-fixture", "vendor": "vendor-fixture",
                              "model": "model-fixture", "driver": "driver-fixture"},
        "MINER_BINARY": {"version": "1.0", "binarySha256": "d" * 64,
                         "distributionSource": "distribution-fixture",
                         "signatureStatus": "UNVERIFIED"},
        "POOL_SESSION": {"endpointId": "pool-fixture", "protocol": "stratum+ssl",
                         "tls": True, "feePercent": 1, "payoutScheme": "PPS"},
        "SHARE_WINDOW": {"windowStart": "2026-12-23T17:00:00Z",
                         "windowEnd": "2026-12-23T18:00:00Z",
                         "acceptedShares": 10, "rejectedShares": 1, "staleShares": 0},
    }
    return {
        "schemaVersion": "1.0", "recordId": "id-" + role, "recordType": role,
        "evidenceClass": evidence_class, "capturedAt": "2026-12-23T18:00:00Z",
        "subject": dict(identity), "source": source, "payload": payloads[role],
    }


def make_telemetry_case(root: Path, evidence_class: str = "SYNTHETIC_FIXTURE"):
    evidence_root = root / "telemetry" / "evidence"
    evidence_root.mkdir(parents=True)
    identity = {"hostId": "host-fixture", "canonical": "algo/etchash@1",
                "adapterId": "miner-fixture", "poolEndpointId": "pool-fixture"}
    refs = []
    for role in ROLES:
        record_id = "id-" + role
        record = make_telemetry_record(role, evidence_class, identity)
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
            "parent_binding": {"subject_id": "subject-1", "repository": "Cartilage-Stairwells/example",
                               "commit_sha": "1" * 40, "execution_id": "exec-1"},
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




def telemetry_ref(parent, evidence_id="ev-algorithm_telemetry_bundle"):
    return next(x for x in parent["evidence_refs"] if x["evidence_id"] == evidence_id)


def mutate_bridge_receipt(parent_path: Path, root: Path, mutate):
    parent = json.loads(parent_path.read_text())
    ref = telemetry_ref(parent)
    wrapper_path = root / ref["path"]
    wrapper = json.loads(wrapper_path.read_text())
    receipt_path = root / wrapper["payload"]["receipt_path"]
    bridge = json.loads(receipt_path.read_text())
    mutate(bridge)
    receipt_digest = write_json(receipt_path, bridge)
    wrapper["payload"]["receipt_sha256"] = receipt_digest
    ref["sha256"] = write_json(wrapper_path, wrapper)
    write_json(parent_path, parent)


def rebind_parent_envelope(parent_path: Path, root: Path, *, subject_id, repository, commit_sha, execution_id):
    parent = json.loads(parent_path.read_text())
    parent["subject"].update(subject_id=subject_id, repository=repository, commit_sha=commit_sha)
    parent["execution"]["execution_id"] = execution_id
    for ref in parent["evidence_refs"]:
        evidence_path = root / ref["path"]
        evidence = json.loads(evidence_path.read_text())
        evidence.update(subject_id=subject_id, commit_sha=commit_sha, execution_id=execution_id)
        if evidence.get("evidence_type") == "EXECUTION_RECORD" and isinstance(evidence.get("payload"), dict):
            evidence["payload"]["execution_id"] = execution_id
        ref["sha256"] = write_json(evidence_path, evidence)
    write_json(parent_path, parent)


def update_manifest_path(parent_path: Path, root: Path, role: str, new_path: str):
    parent = json.loads(parent_path.read_text())
    wrapper_ref = telemetry_ref(parent)
    wrapper_path = root / wrapper_ref["path"]
    wrapper = json.loads(wrapper_path.read_text())
    receipt_path = root / wrapper["payload"]["receipt_path"]
    bridge = json.loads(receipt_path.read_text())
    manifest_path = root / wrapper["payload"]["manifest_path"]
    manifest = json.loads(manifest_path.read_text())
    item = next(x for x in manifest["records"] if x["role"] == role)
    item["path"] = new_path
    bridge_item = next(x for x in bridge["records"] if x["record_type"] == role)
    bridge_item["path"] = new_path
    manifest_digest = write_json(manifest_path, manifest)
    bridge["bundle_manifest_sha256"] = manifest_digest
    receipt_digest = write_json(receipt_path, bridge)
    wrapper["payload"]["manifest_sha256"] = manifest_digest
    wrapper["payload"]["receipt_sha256"] = receipt_digest
    wrapper_ref["sha256"] = write_json(wrapper_path, wrapper)
    write_json(parent_path, parent)


def add_second_wrapper(parent_path: Path, root: Path):
    parent = json.loads(parent_path.read_text())
    first_ref = telemetry_ref(parent)
    first_wrapper = json.loads((root / first_ref["path"]).read_text())
    first_bridge = json.loads((root / first_wrapper["payload"]["receipt_path"]).read_text())
    second_bridge = json.loads(json.dumps(first_bridge))
    second_bridge["receipt_id"] = "bridge-receipt-2"
    second_bridge["subject"]["parent_binding"]["subject_id"] = "other-subject"
    second_receipt_path = root / "telemetry/receipt-2.json"
    second_receipt_digest = write_json(second_receipt_path, second_bridge)
    second_wrapper = json.loads(json.dumps(first_wrapper))
    second_wrapper["payload"]["receipt_path"] = "telemetry/receipt-2.json"
    second_wrapper["payload"]["receipt_sha256"] = second_receipt_digest
    second_wrapper_path = root / "evidence/extra-telemetry.json"
    second_wrapper["evidence_id"] = "ev-algorithm_telemetry_bundle-2"
    second_wrapper_digest = write_json(second_wrapper_path, second_wrapper)
    parent["evidence_refs"].append({"evidence_id": second_wrapper["evidence_id"],
                                    "path": "evidence/extra-telemetry.json",
                                    "sha256": second_wrapper_digest})
    write_json(parent_path, parent)
    return first_ref["evidence_id"], second_wrapper["evidence_id"]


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

    def test_p2_same_parent_envelope_reauthoring_remains_limited(self):
        path, parent = make_telemetry_case(self.root)
        parent["receipt_id"] = "receipt-reauthored-same-parent"
        write_json(path, parent)
        result = verify_receipt(path, self.root)
        self.assertEqual(result.disposition, "LIMITED")
        self.assertNotIn("E_ALGORITHM_TELEMETRY_PARENT_BINDING_MISMATCH", result.reason_codes)

    def test_n1_fresh_parent_rewrap_rejects_untouched_bridge_binding(self):
        path, _ = make_telemetry_case(self.root)
        rebind_parent_envelope(path, self.root, subject_id="subject-2", repository="Cartilage-Stairwells/example-2",
                               commit_sha="2" * 40, execution_id="exec-2")
        result = verify_receipt(path, self.root)
        self.assertEqual(result.disposition, "FAILED")
        self.assertIn("E_ALGORITHM_TELEMETRY_PARENT_BINDING_MISMATCH", result.reason_codes)

    def test_n2_subject_only_mismatch(self):
        path, _ = make_telemetry_case(self.root)
        mutate_bridge_receipt(path, self.root, lambda b: b["subject"]["parent_binding"].update(subject_id="other-subject"))
        result = verify_receipt(path, self.root)
        self.assertEqual(result.disposition, "FAILED")
        self.assertIn("E_ALGORITHM_TELEMETRY_PARENT_BINDING_MISMATCH", result.reason_codes)
        self.assertNotIn("E_ALGORITHM_TELEMETRY_ORIGIN_ESCALATION", result.reason_codes)

    def test_n3_commit_only_mismatch(self):
        path, _ = make_telemetry_case(self.root)
        mutate_bridge_receipt(path, self.root, lambda b: b["subject"]["parent_binding"].update(commit_sha="2" * 40))
        result = verify_receipt(path, self.root)
        self.assertEqual(result.disposition, "FAILED")
        self.assertIn("E_ALGORITHM_TELEMETRY_PARENT_BINDING_MISMATCH", result.reason_codes)

    def test_n4_execution_only_mismatch(self):
        path, _ = make_telemetry_case(self.root)
        mutate_bridge_receipt(path, self.root, lambda b: b["subject"]["parent_binding"].update(execution_id="exec-2"))
        result = verify_receipt(path, self.root)
        self.assertEqual(result.disposition, "FAILED")
        self.assertIn("E_ALGORITHM_TELEMETRY_PARENT_BINDING_MISMATCH", result.reason_codes)

    def test_n5_repository_only_mismatch(self):
        path, _ = make_telemetry_case(self.root)
        mutate_bridge_receipt(path, self.root, lambda b: b["subject"]["parent_binding"].update(repository="Other/repo"))
        result = verify_receipt(path, self.root)
        self.assertEqual(result.disposition, "FAILED")
        self.assertIn("E_ALGORITHM_TELEMETRY_PARENT_BINDING_MISMATCH", result.reason_codes)

    def test_n6_swapped_bundle_binding_rejected(self):
        path, _ = make_telemetry_case(self.root)
        mutate_bridge_receipt(path, self.root, lambda b: b["subject"]["parent_binding"].update(
            subject_id="bundle-two-subject", repository="Cartilage-Stairwells/other",
            commit_sha="2" * 40, execution_id="bundle-two-exec"))
        result = verify_receipt(path, self.root)
        self.assertEqual(result.disposition, "FAILED")
        self.assertIn("E_ALGORITHM_TELEMETRY_PARENT_BINDING_MISMATCH", result.reason_codes)

    def test_n7_absent_binding(self):
        path, _ = make_telemetry_case(self.root)
        mutate_bridge_receipt(path, self.root, lambda b: b["subject"].pop("parent_binding"))
        result = verify_receipt(path, self.root)
        self.assertEqual(result.disposition, "FAILED")
        self.assertIn("E_ALGORITHM_TELEMETRY_PARENT_BINDING_MISSING", result.reason_codes)

    def test_n8_null_binding(self):
        path, _ = make_telemetry_case(self.root)
        mutate_bridge_receipt(path, self.root, lambda b: b["subject"].update(parent_binding=None))
        result = verify_receipt(path, self.root)
        self.assertEqual(result.disposition, "FAILED")
        self.assertIn("E_ALGORITHM_TELEMETRY_PARENT_BINDING_MISSING", result.reason_codes)

    def test_n9_partial_nonobject_and_empty_binding_schema(self):
        variants = (
            {"subject_id": "subject-1"},
            [],
            {"subject_id": "", "repository": "Cartilage-Stairwells/example", "commit_sha": "1" * 40, "execution_id": "exec-1"},
        )
        for index, value in enumerate(variants):
            with self.subTest(index=index):
                case_root = self.root / ("n9-" + str(index))
                case_root.mkdir()
                path, _ = make_telemetry_case(case_root)
                mutate_bridge_receipt(path, case_root, lambda b, v=value: b["subject"].update(parent_binding=v))
                result = verify_receipt(path, case_root)
                self.assertEqual(result.disposition, "FAILED")
                self.assertIn("E_ALGORITHM_TELEMETRY_SCHEMA", result.reason_codes)

    def test_n10_extra_binding_field_schema(self):
        path, _ = make_telemetry_case(self.root)
        mutate_bridge_receipt(path, self.root, lambda b: b["subject"]["parent_binding"].update(extra="x"))
        result = verify_receipt(path, self.root)
        self.assertEqual(result.disposition, "FAILED")
        self.assertIn("E_ALGORITHM_TELEMETRY_SCHEMA", result.reason_codes)

    def test_n11a_whitespace_binding_is_exact_mismatch(self):
        path, _ = make_telemetry_case(self.root)
        mutate_bridge_receipt(path, self.root, lambda b: b["subject"]["parent_binding"].update(subject_id=" subject-1"))
        result = verify_receipt(path, self.root)
        self.assertIn("E_ALGORITHM_TELEMETRY_PARENT_BINDING_MISMATCH", result.reason_codes)

    def test_n11b_case_difference_is_exact_mismatch(self):
        path, _ = make_telemetry_case(self.root)
        mutate_bridge_receipt(path, self.root, lambda b: b["subject"]["parent_binding"].update(repository="cartilage-stairwells/example"))
        result = verify_receipt(path, self.root)
        self.assertIn("E_ALGORITHM_TELEMETRY_PARENT_BINDING_MISMATCH", result.reason_codes)

    def test_n11c_type_confusion_is_schema_failure(self):
        path, _ = make_telemetry_case(self.root)
        mutate_bridge_receipt(path, self.root, lambda b: b["subject"]["parent_binding"].update(subject_id=7))
        result = verify_receipt(path, self.root)
        self.assertIn("E_ALGORITHM_TELEMETRY_SCHEMA", result.reason_codes)

    def test_n11d_uppercase_commit_is_schema_failure(self):
        path, _ = make_telemetry_case(self.root)
        mutate_bridge_receipt(path, self.root, lambda b: b["subject"]["parent_binding"].update(commit_sha="A" * 40))
        result = verify_receipt(path, self.root)
        self.assertIn("E_ALGORITHM_TELEMETRY_SCHEMA", result.reason_codes)

    def test_n12a_parent_mismatch_only(self):
        path, _ = make_telemetry_case(self.root)
        mutate_bridge_receipt(path, self.root, lambda b: b["subject"]["parent_binding"].update(subject_id="other"))
        result = verify_receipt(path, self.root)
        self.assertIn("E_ALGORITHM_TELEMETRY_PARENT_BINDING_MISMATCH", result.reason_codes)
        self.assertNotIn("E_ALGORITHM_TELEMETRY_ORIGIN_ESCALATION", result.reason_codes)

    def test_n12b_class_relabel_only(self):
        path, _ = make_telemetry_case(self.root)
        mutate_bridge_receipt(path, self.root, lambda b: b["subject"].update(evidence_class="DECLARED"))
        result = verify_receipt(path, self.root)
        self.assertIn("E_ALGORITHM_TELEMETRY_ORIGIN_ESCALATION", result.reason_codes)
        self.assertNotIn("E_ALGORITHM_TELEMETRY_PARENT_BINDING_MISMATCH", result.reason_codes)

    def test_n12c_compound_attack_accumulates_both_codes(self):
        path, _ = make_telemetry_case(self.root)
        def mutate(b):
            b["subject"]["evidence_class"] = "DECLARED"
            b["subject"]["parent_binding"]["subject_id"] = "other"
        mutate_bridge_receipt(path, self.root, mutate)
        result = verify_receipt(path, self.root)
        self.assertIn("E_ALGORITHM_TELEMETRY_ORIGIN_ESCALATION", result.reason_codes)
        self.assertIn("E_ALGORITHM_TELEMETRY_PARENT_BINDING_MISMATCH", result.reason_codes)

    def test_n13_receipt_edit_and_digest_rebind_remains_limited_residual(self):
        path, _ = make_telemetry_case(self.root)
        rebind_parent_envelope(path, self.root, subject_id="subject-2", repository="Cartilage-Stairwells/example-2",
                               commit_sha="2" * 40, execution_id="exec-2")
        def bind_new_parent(b):
            b["subject"]["parent_binding"] = {"subject_id": "subject-2", "repository": "Cartilage-Stairwells/example-2",
                                               "commit_sha": "2" * 40, "execution_id": "exec-2"}
        mutate_bridge_receipt(path, self.root, bind_new_parent)
        result = verify_receipt(path, self.root)
        self.assertEqual(result.disposition, "LIMITED")
        self.assertNotIn("E_ALGORITHM_TELEMETRY_PARENT_BINDING_MISMATCH", result.reason_codes)

    def test_n14_second_wrapper_is_checked_independently_in_both_orders(self):
        for reverse in (False, True):
            case_root = self.root / ("n14-reverse" if reverse else "n14-forward")
            case_root.mkdir()
            path, parent = make_telemetry_case(case_root)
            first_id, second_id = add_second_wrapper(path, case_root)
            parent = json.loads(path.read_text())
            if reverse:
                parent["evidence_refs"].reverse()
                write_json(path, parent)
            result = verify_receipt(path, case_root)
            self.assertEqual(result.disposition, "FAILED")
            self.assertIn("E_ALGORITHM_TELEMETRY_PARENT_BINDING_MISMATCH", result.reason_codes)
            details = "\n".join(result.details)
            self.assertEqual(len(result.details), 1)
            self.assertEqual(result.details[0].rsplit("for ", 1)[-1], second_id)

    def test_n14_path_aliases_same_bytes_are_accepted(self):
        for index, alias in enumerate(("./records/hardware_snapshot.json", "records//hardware_snapshot.json")):
            case_root = self.root / ("alias-" + str(index))
            case_root.mkdir()
            path, _ = make_telemetry_case(case_root)
            update_manifest_path(path, case_root, "HARDWARE_SNAPSHOT", alias)
            result = verify_receipt(path, case_root)
            self.assertEqual(result.disposition, "LIMITED")
            self.assertNotIn("E_ALGORITHM_TELEMETRY_PATH_ESCAPE", result.reason_codes)

    def test_n14_inroot_symlink_to_correct_bytes_is_accepted(self):
        case_root = self.root / "symlink-good"
        case_root.mkdir()
        path, _ = make_telemetry_case(case_root)
        evidence_root = case_root / "telemetry/evidence"
        target = evidence_root / "records/hardware_snapshot.json"
        alias = evidence_root / "records/hardware-alias.json"
        try:
            alias.symlink_to(target)
        except (OSError, NotImplementedError):
            self.skipTest("symlink creation unavailable on this runner")
        update_manifest_path(path, case_root, "HARDWARE_SNAPSHOT", "records/hardware-alias.json")
        result = verify_receipt(path, case_root)
        self.assertEqual(result.disposition, "LIMITED")

    def test_n14_inroot_symlink_to_differently_bound_bytes_fails_digest(self):
        case_root = self.root / "symlink-wrong"
        case_root.mkdir()
        path, _ = make_telemetry_case(case_root)
        evidence_root = case_root / "telemetry/evidence"
        target = evidence_root / "records/other.json"
        target.write_text('{"different":true}')
        alias = evidence_root / "records/hardware-alias.json"
        try:
            alias.symlink_to(target)
        except (OSError, NotImplementedError):
            self.skipTest("symlink creation unavailable on this runner")
        update_manifest_path(path, case_root, "HARDWARE_SNAPSHOT", "records/hardware-alias.json")
        result = verify_receipt(path, case_root)
        self.assertEqual(result.disposition, "FAILED")
        self.assertIn("E_ALGORITHM_TELEMETRY_DIGEST_MISMATCH", result.reason_codes)

    def test_n14_hardlink_to_same_bytes_is_accepted(self):
        case_root = self.root / "hardlink"
        case_root.mkdir()
        path, _ = make_telemetry_case(case_root)
        evidence_root = case_root / "telemetry/evidence"
        target = evidence_root / "records/hardware_snapshot.json"
        alias = evidence_root / "records/hardware-hardlink.json"
        try:
            alias.hardlink_to(target)
        except (OSError, NotImplementedError, AttributeError):
            self.skipTest("hard links unavailable on this runner")
        update_manifest_path(path, case_root, "HARDWARE_SNAPSHOT", "records/hardware-hardlink.json")
        result = verify_receipt(path, case_root)
        self.assertEqual(result.disposition, "LIMITED")

    def test_n14_dotdot_absolute_and_outside_symlink_rejected(self):
        for index, mode in enumerate(("dotdot", "absolute", "outside-symlink")):
            case_root = self.root / ("escape-" + str(index))
            case_root.mkdir()
            path, _ = make_telemetry_case(case_root)
            evidence_root = case_root / "telemetry/evidence"
            if mode == "dotdot":
                alias = "../outside.json"
            elif mode == "absolute":
                alias = str((case_root / "outside.json").resolve())
            else:
                outside = case_root / "outside.json"
                outside.write_text('{"outside":true}')
                link = evidence_root / "records/outside-link.json"
                try:
                    link.symlink_to(outside)
                except (OSError, NotImplementedError):
                    self.skipTest("symlink creation unavailable on this runner")
                alias = "records/outside-link.json"
            update_manifest_path(path, case_root, "HARDWARE_SNAPSHOT", alias)
            result = verify_receipt(path, case_root)
            self.assertEqual(result.disposition, "FAILED")
            self.assertIn("E_ALGORITHM_TELEMETRY_PATH_ESCAPE", result.reason_codes)

    def test_v1_empty_parent_subject_is_not_binding_evidence(self):
        path, _ = make_telemetry_case(self.root)
        parent = json.loads(path.read_text())
        parent["subject"]["subject_id"] = ""
        write_json(path, parent)
        result = verify_receipt(path, self.root)
        self.assertIn("E_SCHEMA_INVALID_TYPE", result.reason_codes)
        self.assertNotIn("E_ALGORITHM_TELEMETRY_PARENT_BINDING_MISMATCH", result.reason_codes)




def _drop(record, *path):
    target = record
    for key in path[:-1]:
        target = target[key]
    target.pop(path[-1], None)


def _set(record, value, *path):
    target = record
    for key in path[:-1]:
        target = target[key]
    target[path[-1]] = value


def mutate_records(parent_path: Path, root: Path, mutations: dict, raw_literals=None):
    """Mutate records by role and rebind every dependent digest
    (record -> manifest -> bridge receipt -> wrapper -> parent), so the
    schema stage, not a stale digest, decides. raw_literals maps a
    sentinel string value to the exact JSON literal written in its place
    (for Decimal boundary values json.dumps cannot represent)."""
    raw_literals = raw_literals or {}
    parent = json.loads(parent_path.read_text())
    wrapper_ref = telemetry_ref(parent)
    wrapper_path = root / wrapper_ref["path"]
    wrapper = json.loads(wrapper_path.read_text())
    manifest_path = root / wrapper["payload"]["manifest_path"]
    receipt_path = root / wrapper["payload"]["receipt_path"]
    manifest = json.loads(manifest_path.read_text())
    receipt = json.loads(receipt_path.read_text())
    receipt_by_role = {item["record_type"]: item for item in receipt["records"]}
    for ref in manifest["records"]:
        if ref["role"] not in mutations:
            continue
        record_path = root / wrapper["payload"]["evidence_root"] / ref["path"]
        record = json.loads(record_path.read_text())
        mutations[ref["role"]](record)
        if raw_literals:
            raw = json.dumps(record, sort_keys=True, separators=(",", ":")).encode()
            for sentinel, literal in raw_literals.items():
                raw = raw.replace(f'"{sentinel}"'.encode(), literal.encode())
            record_path.write_bytes(raw)
            digest = hashlib.sha256(raw).hexdigest()
        else:
            digest = write_json(record_path, record)
        ref["sha256"] = digest
        receipt_by_role[ref["role"]]["sha256"] = digest
    manifest_digest = write_json(manifest_path, manifest)
    receipt["bundle_manifest_sha256"] = manifest_digest
    receipt_digest = write_json(receipt_path, receipt)
    wrapper["payload"]["manifest_sha256"] = manifest_digest
    wrapper["payload"]["receipt_sha256"] = receipt_digest
    wrapper_ref["sha256"] = write_json(wrapper_path, wrapper)
    write_json(parent_path, parent)


class A11RecordSchemaTests(unittest.TestCase):
    """A11 control inventory (spec section 8): 70 vectors --
    P1-P12 positive, SN-* 50 schema-negative, C1/C2 compound,
    DP1 digest-precedence, R1-R5 residuals (admitted, not controls).
    Pin/interpreter unit tests below are additional and not counted
    in the 70."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)
        self.counter = 0

    def tearDown(self):
        self.tmp.cleanup()

    def run_case(self, evidence_class, mutations=None, raw_literals=None):
        self.counter += 1
        case_root = self.root / f"case-{self.counter}"
        case_root.mkdir()
        path, _ = make_telemetry_case(case_root, evidence_class)
        if mutations:
            mutate_records(path, case_root, mutations, raw_literals)
        return verify_receipt(path, case_root), case_root

    def assert_schema_rejected(self, result, vector_id, expected_path):
        self.assertEqual(result.disposition, "FAILED", vector_id)
        self.assertIn("E_ALGORITHM_TELEMETRY_RECORD_SCHEMA", result.reason_codes, vector_id)
        details = "\n".join(result.details)
        self.assertIn(expected_path, details, f"{vector_id}: {details}")

    def assert_admitted_limited(self, result, vector_id):
        self.assertEqual(result.disposition, "LIMITED", vector_id)
        self.assertFalse(
            any(code.startswith("E_ALGORITHM_TELEMETRY_") for code in result.reason_codes),
            f"{vector_id}: {result.reason_codes}")

    def run_negative_table(self, table):
        for vector_id, evidence_class, role, mutate, expected_path, *rest in table:
            with self.subTest(vector=vector_id):
                raw_literals = rest[0] if rest else None
                result, _ = self.run_case(
                    evidence_class, {role: mutate}, raw_literals)
                self.assert_schema_rejected(result, vector_id, expected_path)

    def test_a11_positive_matrix_p1_p12(self):
        # 4 roles x 3 classes; boundary-valid values folded in:
        # SYNTHETIC feePercent 0, shares 0, temperatureC -50,
        # fractional-second capturedAt with offset; REAL_OBSERVED
        # feePercent 100, temperatureC 200, lowercase t/z capturedAt,
        # integer-valued 5.0 shares (raw literal); DECLARED plain valid.
        bundles = [
            ("SYNTHETIC_FIXTURE", {
                "HARDWARE_SNAPSHOT": lambda r: (
                    _set(r, -50, "payload", "temperatureC"),
                    _set(r, "2026-12-23T18:00:00.123+02:00", "capturedAt")),
                "POOL_SESSION": lambda r: _set(r, 0, "payload", "feePercent"),
                "SHARE_WINDOW": lambda r: _set(r, 0, "payload", "acceptedShares"),
            }, None),
            ("REAL_OBSERVED", {
                "HARDWARE_SNAPSHOT": lambda r: _set(r, 200, "payload", "temperatureC"),
                "MINER_BINARY": lambda r: _set(r, "2026-12-23t18:00:00z", "capturedAt"),
                "POOL_SESSION": lambda r: _set(r, 100, "payload", "feePercent"),
                "SHARE_WINDOW": lambda r: _set(r, "__A11_RAW__", "payload", "acceptedShares"),
            }, {"__A11_RAW__": "5.0"}),
            ("DECLARED", {}, None),
        ]
        vector = 0
        for evidence_class, mutations, raw_literals in bundles:
            result, case_root = self.run_case(evidence_class, mutations, raw_literals)
            expected_origin = ("SYNTHETIC_TEST_ONLY" if evidence_class == "SYNTHETIC_FIXTURE"
                               else "PRODUCER_REPORTED")
            for role in ROLES:
                vector += 1
                with self.subTest(vector=f"P{vector}", role=role, evidence_class=evidence_class):
                    record = json.loads(
                        (case_root / "telemetry/evidence/records"
                         / (role.lower() + ".json")).read_text())
                    self.assertEqual(record["recordType"], role)
                    self.assertEqual(record["evidenceClass"], evidence_class)
                    self.assert_admitted_limited(result, f"P{vector}")
                    wrapper = json.loads(next(
                        (case_root / "evidence").glob("*algorithm_telemetry_bundle*")
                    ).read_text())
                    self.assertEqual(wrapper["origin"], expected_origin)
        self.assertEqual(vector, 12)

    def test_a11_schema_negative_headline_sn_h01_h06(self):
        table = [
            ("SN-H01", "REAL_OBSERVED", "HARDWARE_SNAPSHOT",
             lambda r: _drop(r, "source"), "source (required)"),
            ("SN-H02", "REAL_OBSERVED", "HARDWARE_SNAPSHOT",
             lambda r: _drop(r, "capturedAt"), "capturedAt (required)"),
        ]
        first_payload_field = {
            "HARDWARE_SNAPSHOT": "deviceId", "MINER_BINARY": "version",
            "POOL_SESSION": "endpointId", "SHARE_WINDOW": "windowStart",
        }
        for index, role in enumerate(ROLES):
            table.append((
                f"SN-H{3 + index:02d}", "REAL_OBSERVED", role,
                lambda r: _set(r, {}, "payload"),
                f"payload.{first_payload_field[role]} (required)"))
        self.run_negative_table(table)

    def test_a11_schema_negative_source_sn_s01_s08(self):
        self.run_negative_table([
            ("SN-S01", "REAL_OBSERVED", "HARDWARE_SNAPSHOT",
             lambda r: _drop(r, "source", "collectorId"), "source.collectorId (required)"),
            ("SN-S02", "REAL_OBSERVED", "HARDWARE_SNAPSHOT",
             lambda r: _drop(r, "source", "collectorVersion"),
             "source.collectorVersion (required)"),
            ("SN-S03", "REAL_OBSERVED", "HARDWARE_SNAPSHOT",
             lambda r: _drop(r, "source", "rawArtifactSha256"),
             "source.rawArtifactSha256 (required)"),
            ("SN-S04", "SYNTHETIC_FIXTURE", "HARDWARE_SNAPSHOT",
             lambda r: _drop(r, "source", "fixtureId"), "source.fixtureId (required)"),
            ("SN-S05", "DECLARED", "HARDWARE_SNAPSHOT",
             lambda r: _drop(r, "source", "declarationRef"),
             "source.declarationRef (required)"),
            ("SN-S06", "REAL_OBSERVED", "HARDWARE_SNAPSHOT",
             lambda r: _set(r, "A" * 64, "source", "rawArtifactSha256"),
             "source.rawArtifactSha256 (pattern)"),
            ("SN-S07", "REAL_OBSERVED", "HARDWARE_SNAPSHOT",
             lambda r: _set(r, "abc123", "source", "rawArtifactSha256"),
             "source.rawArtifactSha256 (pattern)"),
            ("SN-S08", "REAL_OBSERVED", "HARDWARE_SNAPSHOT",
             lambda r: _set(r, "", "source", "collectorId"),
             "source.collectorId (minLength)"),
        ])

    def test_a11_schema_negative_top_level_sn_t01_t06(self):
        self.run_negative_table([
            ("SN-T01", "SYNTHETIC_FIXTURE", "HARDWARE_SNAPSHOT",
             lambda r: _drop(r, "schemaVersion"), "schemaVersion (required)"),
            ("SN-T02", "SYNTHETIC_FIXTURE", "HARDWARE_SNAPSHOT",
             lambda r: _set(r, "2.0", "schemaVersion"), "schemaVersion (const)"),
            ("SN-T03", "SYNTHETIC_FIXTURE", "HARDWARE_SNAPSHOT",
             lambda r: _drop(r, "recordId"), "recordId (required)"),
            ("SN-T04", "SYNTHETIC_FIXTURE", "HARDWARE_SNAPSHOT",
             lambda r: _set(r, "BOGUS_ROLE", "recordType"), "recordType (enum)"),
            ("SN-T05", "SYNTHETIC_FIXTURE", "HARDWARE_SNAPSHOT",
             lambda r: _set(r, "OBSERVED", "evidenceClass"), "evidenceClass (enum)"),
            ("SN-T06", "SYNTHETIC_FIXTURE", "HARDWARE_SNAPSHOT",
             lambda r: _set(r, "self", "trustRoot"), "trustRoot (additional)"),
        ])

    def test_a11_schema_negative_additional_sn_a01_a03(self):
        self.run_negative_table([
            ("SN-A01", "SYNTHETIC_FIXTURE", "MINER_BINARY",
             lambda r: _set(r, "self", "subject", "trust_root"),
             "subject.trust_root (additional)"),
            ("SN-A02", "SYNTHETIC_FIXTURE", "HARDWARE_SNAPSHOT",
             lambda r: _set(r, "self", "source", "trustRoot"),
             "source.trustRoot (additional)"),
            ("SN-A03", "SYNTHETIC_FIXTURE", "HARDWARE_SNAPSHOT",
             lambda r: _set(r, True, "payload", "fixture"),
             "payload.fixture (additional)"),
        ])

    def test_a11_schema_negative_types_sn_y01_y12(self):
        self.run_negative_table([
            ("SN-Y01", "SYNTHETIC_FIXTURE", "POOL_SESSION",
             lambda r: _set(r, -1, "payload", "feePercent"), "payload.feePercent (range)"),
            ("SN-Y02", "SYNTHETIC_FIXTURE", "POOL_SESSION",
             lambda r: _set(r, 101, "payload", "feePercent"), "payload.feePercent (range)"),
            ("SN-Y03", "SYNTHETIC_FIXTURE", "POOL_SESSION",
             lambda r: _set(r, True, "payload", "feePercent"), "payload.feePercent (type)"),
            ("SN-Y04", "SYNTHETIC_FIXTURE", "POOL_SESSION",
             lambda r: _set(r, "1", "payload", "feePercent"), "payload.feePercent (type)"),
            ("SN-Y05", "SYNTHETIC_FIXTURE", "SHARE_WINDOW",
             lambda r: _set(r, -1, "payload", "acceptedShares"),
             "payload.acceptedShares (range)"),
            ("SN-Y06", "SYNTHETIC_FIXTURE", "SHARE_WINDOW",
             lambda r: _set(r, "__A11_RAW__", "payload", "acceptedShares"),
             "payload.acceptedShares (type)", {"__A11_RAW__": "1.5"}),
            ("SN-Y07", "SYNTHETIC_FIXTURE", "SHARE_WINDOW",
             lambda r: _set(r, True, "payload", "acceptedShares"),
             "payload.acceptedShares (type)"),
            ("SN-Y08", "SYNTHETIC_FIXTURE", "POOL_SESSION",
             lambda r: _set(r, "yes", "payload", "tls"), "payload.tls (type)"),
            ("SN-Y09", "SYNTHETIC_FIXTURE", "POOL_SESSION",
             lambda r: _set(r, "stratum+udp", "payload", "protocol"),
             "payload.protocol (enum)"),
            ("SN-Y10", "SYNTHETIC_FIXTURE", "POOL_SESSION",
             lambda r: _set(r, "PROP", "payload", "payoutScheme"),
             "payload.payoutScheme (enum)"),
            ("SN-Y11", "SYNTHETIC_FIXTURE", "MINER_BINARY",
             lambda r: _set(r, "SIGNED", "payload", "signatureStatus"),
             "payload.signatureStatus (enum)"),
            ("SN-Y12", "SYNTHETIC_FIXTURE", "MINER_BINARY",
             lambda r: _set(r, "not-a-digest", "payload", "binarySha256"),
             "payload.binarySha256 (pattern)"),
        ])

    def test_a11_schema_negative_format_sn_f01_f05(self):
        self.run_negative_table([
            ("SN-F01", "SYNTHETIC_FIXTURE", "HARDWARE_SNAPSHOT",
             lambda r: _set(r, "whenever", "capturedAt"), "capturedAt (format)"),
            ("SN-F02", "SYNTHETIC_FIXTURE", "HARDWARE_SNAPSHOT",
             lambda r: _set(r, "2026-12-23T18:00:00", "capturedAt"),
             "capturedAt (format)"),
            ("SN-F03", "SYNTHETIC_FIXTURE", "HARDWARE_SNAPSHOT",
             lambda r: _set(r, "2026-13-23T18:00:00Z", "capturedAt"),
             "capturedAt (format)"),
            ("SN-F04", "SYNTHETIC_FIXTURE", "HARDWARE_SNAPSHOT",
             lambda r: _set(r, "2026-12-23 18:00:00Z", "capturedAt"),
             "capturedAt (format)"),
            ("SN-F05", "SYNTHETIC_FIXTURE", "HARDWARE_SNAPSHOT",
             lambda r: _set(r, "2026-12-23T23:59:60Z", "capturedAt"),
             "capturedAt (format)"),
        ])

    def test_a11_schema_negative_boundary_sn_b01_b10(self):
        digest = "c" * 64
        self.run_negative_table([
            ("SN-B01", "SYNTHETIC_FIXTURE", "SHARE_WINDOW",
             lambda r: _set(r, "2026-02-30T17:00:00Z", "payload", "windowStart"),
             "payload.windowStart (format)"),
            ("SN-B02", "SYNTHETIC_FIXTURE", "POOL_SESSION",
             lambda r: _set(r, "__A11_RAW__", "payload", "feePercent"),
             "payload.feePercent (range)",
             {"__A11_RAW__": "100.00000000000000000000000001"}),
            ("SN-B03", "SYNTHETIC_FIXTURE", "POOL_SESSION",
             lambda r: _set(r, "__A11_RAW__", "payload", "feePercent"),
             "payload.feePercent (range)",
             {"__A11_RAW__": "-0.00000000000000000000000001"}),
            ("SN-B04", "SYNTHETIC_FIXTURE", "POOL_SESSION",
             lambda r: _set(r, "__A11_RAW__", "payload", "feePercent"),
             "payload.feePercent (range)", {"__A11_RAW__": "1e400"}),
            ("SN-B05", "REAL_OBSERVED", "HARDWARE_SNAPSHOT",
             lambda r: _set(r, digest + "\n", "source", "rawArtifactSha256"),
             "source.rawArtifactSha256 (pattern)"),
            ("SN-B06", "REAL_OBSERVED", "HARDWARE_SNAPSHOT",
             lambda r: _set(r, digest + "\r", "source", "rawArtifactSha256"),
             "source.rawArtifactSha256 (pattern)"),
            ("SN-B07", "REAL_OBSERVED", "HARDWARE_SNAPSHOT",
             lambda r: _set(r, digest + "\r\n", "source", "rawArtifactSha256"),
             "source.rawArtifactSha256 (pattern)"),
            ("SN-B08", "REAL_OBSERVED", "HARDWARE_SNAPSHOT",
             lambda r: _set(r, digest + "\u2028", "source", "rawArtifactSha256"),
             "source.rawArtifactSha256 (pattern)"),
            ("SN-B09", "REAL_OBSERVED", "HARDWARE_SNAPSHOT",
             lambda r: _set(r, digest + "\u2029", "source", "rawArtifactSha256"),
             "source.rawArtifactSha256 (pattern)"),
            ("SN-B10", "SYNTHETIC_FIXTURE", "HARDWARE_SNAPSHOT",
             lambda r: _set(r, "algo/etchash@1\n", "subject", "canonical"),
             "subject.canonical (pattern)"),
        ])

    def test_a11_compound_c1_c2_and_digest_precedence_dp1(self):
        # C1: schema-invalid + identity-mismatched -> RECORD_SCHEMA only.
        with self.subTest(vector="C1"):
            def mutate(record):
                _drop(record, "source")
                _set(record, "other-host", "subject", "hostId")
            result, _ = self.run_case("REAL_OBSERVED", {"HARDWARE_SNAPSHOT": mutate})
            self.assert_schema_rejected(result, "C1", "source (required)")
            self.assertNotIn("E_ALGORITHM_TELEMETRY_RECORD_MISMATCH", result.reason_codes)
        # C2: two schema-invalid records -> both reported, one code.
        with self.subTest(vector="C2"):
            result, _ = self.run_case("REAL_OBSERVED", {
                "HARDWARE_SNAPSHOT": lambda r: _drop(r, "source"),
                "MINER_BINARY": lambda r: _drop(r, "capturedAt"),
            })
            self.assertEqual(result.disposition, "FAILED")
            self.assertEqual(
                result.reason_codes.count("E_ALGORITHM_TELEMETRY_RECORD_SCHEMA"), 1)
            details = "\n".join(result.details)
            self.assertIn("HARDWARE_SNAPSHOT", details)
            self.assertIn("source (required)", details)
            self.assertIn("MINER_BINARY", details)
            self.assertIn("capturedAt (required)", details)
        # DP1: headline record with stale digest -> DIGEST_MISMATCH,
        # proving digest-before-schema (outside the 50 SN count).
        with self.subTest(vector="DP1"):
            self.counter += 1
            case_root = self.root / f"case-{self.counter}"
            case_root.mkdir()
            path, _ = make_telemetry_case(case_root, "REAL_OBSERVED")
            record_path = (case_root / "telemetry/evidence/records"
                           / "hardware_snapshot.json")
            record = json.loads(record_path.read_text())
            record.pop("source")
            write_json(record_path, record)  # deliberately not rebound
            result = verify_receipt(path, case_root)
            self.assertEqual(result.disposition, "FAILED")
            self.assertIn("E_ALGORITHM_TELEMETRY_DIGEST_MISMATCH", result.reason_codes)
            self.assertNotIn("E_ALGORITHM_TELEMETRY_RECORD_SCHEMA", result.reason_codes)

    def test_a11_residuals_r1_r5_admitted_labelled(self):
        # Schema-as-written gaps; admitted LIMITED, none counts to closure.
        residuals = [
            ("R1", "SYNTHETIC_FIXTURE", "HARDWARE_SNAPSHOT",
             lambda r: _set(r, 1, "payload", "feePercent")),
            ("R2", "REAL_OBSERVED", "HARDWARE_SNAPSHOT",
             lambda r: (r["source"].update(fixtureId="fixture-1",
                                            declarationRef="declaration-fixture"))),
            ("R3", "REAL_OBSERVED", "HARDWARE_SNAPSHOT",
             lambda r: _set(r, "FIXTURE_GENERATOR", "source", "sourceType")),
            ("R4", "REAL_OBSERVED", "HARDWARE_SNAPSHOT",
             lambda r: _set(r, " ", "source", "collectorId")),
            ("R5", "SYNTHETIC_FIXTURE", "SHARE_WINDOW",
             lambda r: _set(r, "2026-12-23T16:00:00Z", "payload", "windowEnd")),
        ]
        for vector_id, evidence_class, role, mutate in residuals:
            with self.subTest(vector=vector_id):
                result, _ = self.run_case(evidence_class, {role: mutate})
                self.assert_admitted_limited(result, vector_id)

    def test_a11_vendored_schema_pin(self):
        raw = TELEMETRY_RECORD_SCHEMA_PATH.read_bytes()
        self.assertEqual(hashlib.sha256(raw).hexdigest(),
                         TELEMETRY_RECORD_SCHEMA_SHA256)
        self.assertEqual(
            TELEMETRY_RECORD_SCHEMA_SHA256,
            "96ad75824a013deb4bfc48b6794fa640d0258b42ab8c1682b592f8956844c3cd")
        _load_telemetry_record_schema()  # pin + subset check pass as vendored

    def test_a11_interpreter_fails_closed_outside_subset(self):
        for schema in (
            {"type": "object", "bogusKeyword": True},
            {"type": "string", "format": "email"},
            {"type": "string", "pattern": "^a(?=b)$"},
            {"type": "string", "pattern": r"^\d+$"},
            {"type": "string", "pattern": "^(a|b)$"},
            {"type": "object", "additionalProperties": "no"},
            {"type": "object", "properties": {"x": {"not": {"type": "string"}}}},
        ):
            with self.subTest(schema=json.dumps(schema)):
                with self.assertRaises(_UnsupportedSchemaError):
                    _parse_telemetry_record_schema(json.dumps(schema).encode())
        # Annotation keywords are recognized and ignored.
        _parse_telemetry_record_schema(json.dumps({
            "$schema": "https://json-schema.org/draft/2020-12/schema",
            "$id": "https://example.invalid/schema.json",
            "title": "t", "description": "d", "type": "object",
        }).encode())

    def test_a11_interpreter_all_violations_and_search_semantics(self):
        schema = _load_telemetry_record_schema()
        record = make_telemetry_record(
            "HARDWARE_SNAPSHOT", "REAL_OBSERVED",
            {"hostId": "host-fixture", "canonical": "algo/etchash@1",
             "adapterId": "miner-fixture", "poolEndpointId": "pool-fixture"})
        record.pop("source")
        record.pop("capturedAt")
        violations = _telemetry_record_schema_violations(record, schema)
        # Both violations collected, deterministic (path, kind) order.
        self.assertEqual(violations, [("capturedAt", "required"),
                                      ("source", "required")])
        # pattern is unanchored ECMA-262 search, not fullmatch.
        search_schema = _parse_telemetry_record_schema(
            b'{"type": "string", "pattern": "b"}')
        self.assertEqual(_telemetry_record_schema_violations("abc", search_schema), [])
        # clocksMHz schema-valued additionalProperties is enforced.
        record = make_telemetry_record(
            "HARDWARE_SNAPSHOT", "SYNTHETIC_FIXTURE",
            {"hostId": "host-fixture", "canonical": "algo/etchash@1",
             "adapterId": "miner-fixture", "poolEndpointId": "pool-fixture"})
        record["payload"]["clocksMHz"] = {"core": -1}
        self.assertIn(("payload.clocksMHz.core", "range"),
                      _telemetry_record_schema_violations(record, schema))


class A11UnreadableRecordTests(unittest.TestCase):
    """Stage-6 I/O edge: an unreadable record fails closed at the record
    boundary (reused E_ALGORITHM_TELEMETRY_SCHEMA, no new code) and does
    not abort accumulation for other eligible records."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)

    def tearDown(self):
        self.tmp.cleanup()

    def _verify_with_read_failure(self, path, filename, exc):
        real_read_bytes = Path.read_bytes
        def flaky(self_path):
            if self_path.name == filename:
                raise exc
            return real_read_bytes(self_path)
        with mock.patch.object(Path, "read_bytes", flaky):
            return verify_receipt(path, self.root)

    def test_unreadable_record_accumulates_and_continues(self):
        path, _ = make_telemetry_case(self.root)
        mutate_records(path, self.root,
                       {"SHARE_WINDOW": lambda r: r.pop("source")})
        result = self._verify_with_read_failure(
            path, "miner_binary.json", PermissionError("denied"))
        self.assertEqual(result.disposition, "FAILED")
        self.assertIn("E_ALGORITHM_TELEMETRY_SCHEMA", result.reason_codes)
        self.assertIn("E_ALGORITHM_TELEMETRY_RECORD_SCHEMA", result.reason_codes)
        details = "\n".join(result.details)
        self.assertIn("MINER_BINARY", details)
        self.assertNotIn(str(self.root), details)

    def test_unreadable_record_alone_fails_closed_no_path(self):
        path, _ = make_telemetry_case(self.root)
        result = self._verify_with_read_failure(
            path, "miner_binary.json", PermissionError("denied"))
        self.assertEqual(result.disposition, "FAILED")
        self.assertIn("E_ALGORITHM_TELEMETRY_SCHEMA", result.reason_codes)
        details = "\n".join(result.details)
        self.assertIn("MINER_BINARY", details)
        self.assertIn("ev-algorithm_telemetry_bundle", details)
        self.assertNotIn(str(self.root), details)

    def test_record_disappearing_after_resolution_fails_closed(self):
        path, _ = make_telemetry_case(self.root)
        result = self._verify_with_read_failure(
            path, "pool_session.json", FileNotFoundError("gone"))
        self.assertEqual(result.disposition, "FAILED")
        self.assertIn("E_ALGORITHM_TELEMETRY_SCHEMA", result.reason_codes)
        details = "\n".join(result.details)
        self.assertIn("POOL_SESSION", details)
        self.assertNotIn(str(self.root), details)


if __name__ == "__main__":
    unittest.main(verbosity=2)
