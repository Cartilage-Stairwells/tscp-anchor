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
            self.assertIn("for " + second_id, result.details[0])
            self.assertNotIn("for " + first_id, result.details[0])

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


if __name__ == "__main__":
    unittest.main(verbosity=2)
