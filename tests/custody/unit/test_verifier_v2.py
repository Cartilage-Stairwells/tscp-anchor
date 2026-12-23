import hashlib
import json
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
from verify_custody_receipts import verify_receipt  # noqa: E402

COMMIT = "1" * 40
ARTIFACT = "a" * 64
LOCK = "b" * 64


def write_json(path, value):
    path.parent.mkdir(parents=True, exist_ok=True)
    raw = json.dumps(value, sort_keys=True, separators=(",", ":")).encode()
    path.write_bytes(raw)
    return hashlib.sha256(raw).hexdigest()


def make_case(root, receipt_patch=None, evidence_patch=None, kinds=None):
    kinds = kinds or ["BUILD_IDENTITY", "EXECUTION_RECORD", "TARGET_BINDING", "SCOPE_RESULT",
                      "GATE_RECORD", "LIFECYCLE_HISTORY"]
    subject = {"subject_id": "subject-1", "repository": "Cartilage-Stairwells/example",
               "commit_sha": COMMIT}
    execution = {"execution_id": "exec-1", "run_id": "run-1", "run_attempt": 1,
                 "target_triple": "x86_64-unknown-linux-gnu",
                 "requested_backend": "scalar", "executed_backend": "scalar",
                 "invoked": True, "fallback_used": False}
    claim = {"claim_id": "claim-1", "scope_id": "scope-1",
             "description": "Synthetic bounded observation"}
    artifact_bytes = b"synthetic test artifact\x00v2"
    lock_bytes = b"# synthetic Cargo.lock for tests\nversion = 4\n"
    artifact_digest = hashlib.sha256(artifact_bytes).hexdigest()
    lock_digest = hashlib.sha256(lock_bytes).hexdigest()
    (root / "artifacts").mkdir(parents=True, exist_ok=True)
    (root / "locks").mkdir(parents=True, exist_ok=True)
    (root / "artifacts" / "kernel.bin").write_bytes(artifact_bytes)
    (root / "locks" / "Cargo.lock").write_bytes(lock_bytes)
    build = {"compiler": "rustc 1.90.0", "cargo_features": ["default"],
             "build_flags": "--release", "dependency_lock_sha256": lock_digest,
             "artifact_sha256": artifact_digest,
             "artifact_ref": {"path": "artifacts/kernel.bin", "sha256": artifact_digest},
             "dependency_lock_ref": {"path": "locks/Cargo.lock", "sha256": lock_digest}}
    payloads = {
        "BUILD_IDENTITY": {"artifact_sha256": artifact_digest, "dependency_lock_sha256": lock_digest,
                           "compiler": "rustc 1.90.0", "cargo_features": ["default"],
                           "build_flags": "--release"},
        "TARGET_BINDING": {"claimed_symbol": "scalar_kernel", "executed_symbol": "scalar_kernel",
                           "requested_backend": "scalar", "executed_backend": "scalar"},
        "SCOPE_RESULT": {"claim_id": "claim-1", "scope_id": "scope-1",
                         "cases_run": 3, "cases_passed": 3, "result": "PASS"},
        "GATE_RECORD": {"gate_id": "gate-1", "sequence": 1, "predecessor_id": None},
        "LIFECYCLE_HISTORY": {"events": [
            {"event_id": "evt-1", "sequence": 1, "previous_event_id": None,
             "from": "CREATED", "to": "OBSERVED", "actor": "test-harness",
             "timestamp": "2026-12-20T00:00:00Z"}
        ]},
        "EXECUTION_RECORD": {"execution_id": "exec-1", "run_id": "run-1",
                             "run_attempt": 1, "invoked": True, "executed_backend": "scalar"},
        "HARDWARE_PROBE": {"required_features": ["avx512f"], "present_features": ["avx512f"],
                           "probe_passed": True},
        "DISASSEMBLY": {"symbol": "scalar_kernel", "instruction_evidence": "synthetic"},
        "HARNESS_ISOLATION": {"isolated": True, "harness_id": "test-harness"},
        "ALGORITHM_TELEMETRY_BUNDLE": {},
    }
    refs = []
    for index, kind in enumerate(kinds):
        evidence_id = f"ev-{kind.lower()}"
        evidence = {
            "evidence_schema_version": "1.0", "evidence_id": evidence_id,
            "evidence_type": kind, "origin": "SYNTHETIC_TEST_ONLY",
            "subject_id": subject["subject_id"], "commit_sha": COMMIT,
            "execution_id": execution["execution_id"],
            "producer": {"identity": "synthetic-test", "method": "unit-test fixture"},
            "observed_at": "2026-12-20T00:00:00Z", "payload": payloads[kind],
        }
        if evidence_patch and kind in evidence_patch:
            evidence_patch[kind](evidence)
        rel = f"evidence/{index}-{kind.lower()}.json"
        digest = write_json(root / rel, evidence)
        refs.append({"evidence_id": evidence_id, "path": rel, "sha256": digest})
    receipt = {
        "schema_version": "2.1", "receipt_id": "receipt-1",
        "receipt_class": "LIMITED_OBSERVATION", "subject": subject,
        "execution": execution, "claim": claim, "build": build,
        "evidence_refs": refs, "gate_refs": ["ev-gate_record"],
        "lifecycle_ref": "ev-lifecycle_history",
    }
    if receipt_patch:
        receipt_patch(receipt)
    path = root / "receipts" / "receipt.json"
    write_json(path, receipt)
    return path, receipt


class StrictVerifierTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)
        self.path, self.receipt = make_case(self.root)

    def tearDown(self):
        self.tmp.cleanup()

    def verify(self):
        return verify_receipt(self.path, self.root)

    def test_complete_synthetic_record_is_limited_not_verified(self):
        result = self.verify()
        self.assertEqual(result.disposition, "LIMITED")
        self.assertIn("W_AUTHENTICITY_UNVERIFIED", result.reason_codes)
        self.assertNotEqual(result.disposition, "VERIFIED")

    def test_missing_entire_build_identity_is_not_accepted(self):
        self.path, _ = make_case(self.root, lambda r: r.pop("build"))
        result = self.verify()
        self.assertEqual(result.disposition, "HOLD")
        self.assertIn("E_SCHEMA_MISSING_FIELD", result.reason_codes)

    def test_boolean_run_attempt_rejected_as_integer_confusion(self):
        self.path, _ = make_case(self.root, lambda r: r["execution"].update(run_attempt=True))
        result = self.verify()
        self.assertEqual(result.disposition, "FAILED")
        self.assertIn("E_SCHEMA_INVALID_TYPE", result.reason_codes)

    def test_duplicate_receipt_json_keys_rejected(self):
        raw = self.path.read_text(encoding="utf-8")
        needle = '"receipt_id":"receipt-1"'
        self.assertIn(needle, raw)
        self.path.write_text(raw.replace(needle, needle + ',"receipt_id":"shadowed"', 1), encoding="utf-8")
        result = self.verify()
        self.assertEqual(result.disposition, "FAILED")
        self.assertIn("E_RECEIPT_UNREADABLE", result.reason_codes)

    def test_nonfinite_receipt_json_constant_rejected(self):
        raw = self.path.read_text(encoding="utf-8")
        self.path.write_text(raw[:-1] + ',"nonfinite":NaN}', encoding="utf-8")
        result = self.verify()
        self.assertEqual(result.disposition, "FAILED")
        self.assertIn("E_RECEIPT_UNREADABLE", result.reason_codes)

    def test_nonfinite_evidence_json_constant_rejected(self):
        ref = self.receipt["evidence_refs"][0]
        evidence_path = self.root / ref["path"]
        raw = evidence_path.read_text(encoding="utf-8")
        raw = raw[:-1] + ',"nonfinite":Infinity}'
        evidence_path.write_text(raw, encoding="utf-8")
        ref["sha256"] = hashlib.sha256(raw.encode("utf-8")).hexdigest()
        write_json(self.path, self.receipt)
        result = self.verify()
        self.assertEqual(result.disposition, "FAILED")
        self.assertIn("E_EVIDENCE_INVALID_JSON", result.reason_codes)

    def test_duplicate_evidence_json_keys_rejected(self):
        ref = self.receipt["evidence_refs"][0]
        evidence_path = self.root / ref["path"]
        raw = evidence_path.read_text(encoding="utf-8")
        evidence_id = ref["evidence_id"]
        needle = f'"evidence_id":"{evidence_id}"'
        self.assertIn(needle, raw)
        raw = raw.replace(needle, needle + ',"evidence_id":"shadowed"', 1)
        evidence_path.write_text(raw, encoding="utf-8")
        ref["sha256"] = hashlib.sha256(raw.encode("utf-8")).hexdigest()
        write_json(self.path, self.receipt)
        result = self.verify()
        self.assertEqual(result.disposition, "FAILED")
        self.assertIn("E_EVIDENCE_INVALID_JSON", result.reason_codes)

    def test_evidence_byte_substitution_detected(self):
        target = self.root / self.receipt["evidence_refs"][0]["path"]
        target.write_bytes(target.read_bytes() + b" ")
        result = self.verify()
        self.assertEqual(result.disposition, "FAILED")
        self.assertIn("E_EVIDENCE_DIGEST_MISMATCH", result.reason_codes)

    def test_path_traversal_rejected(self):
        self.path, _ = make_case(self.root, lambda r: r["evidence_refs"][0].update(path="../outside.json"))
        result = self.verify()
        self.assertEqual(result.disposition, "FAILED")
        self.assertIn("E_EVIDENCE_PATH_ESCAPE", result.reason_codes)

    def test_symlink_escape_rejected(self):
        outside = self.root.parent / (self.root.name + "-outside.json")
        outside.write_text("{}")
        link = self.root / "evidence" / "escape.json"
        link.symlink_to(outside)
        self.path, _ = make_case(self.root, lambda r: r["evidence_refs"][0].update(path="evidence/escape.json", sha256=hashlib.sha256(b"{}").hexdigest()))
        result = self.verify()
        self.assertEqual(result.disposition, "FAILED")
        self.assertIn("E_EVIDENCE_PATH_ESCAPE", result.reason_codes)
        outside.unlink()

    def test_commit_substitution_rejected(self):
        def patch(evidence):
            evidence["commit_sha"] = "2" * 40
        self.path, _ = make_case(self.root, evidence_patch={"TARGET_BINDING": patch})
        result = self.verify()
        self.assertEqual(result.disposition, "FAILED")
        self.assertIn("E_IDENTITY_MISMATCH", result.reason_codes)

    def test_backend_fallback_rejected(self):
        self.path, _ = make_case(self.root, lambda r: r["execution"].update(
            requested_backend="avx512", executed_backend="scalar", fallback_used=True))
        result = self.verify()
        self.assertEqual(result.disposition, "FAILED")
        self.assertIn("E_FALLBACK_USED", result.reason_codes)
        self.assertEqual(result.invariant_results["I5"], "FAIL")

    def test_missing_gate_predecessor_is_hold(self):
        self.path, _ = make_case(self.root, lambda r: r.update(gate_refs=["gate-missing"]))
        result = self.verify()
        self.assertEqual(result.disposition, "HOLD")
        self.assertIn("E_GATE_PREDECESSOR_MISSING", result.reason_codes)
        self.assertEqual(result.invariant_results["I8"], "HOLD")

    def test_invalid_gate_sequence_is_failed(self):
        def patch(evidence):
            evidence["payload"]["sequence"] = 2
        self.path, _ = make_case(self.root, evidence_patch={"GATE_RECORD": patch})
        result = self.verify()
        self.assertEqual(result.disposition, "FAILED")
        self.assertIn("E_GATE_ORDER_INVALID", result.reason_codes)
        self.assertEqual(result.invariant_results["I8"], "FAIL")

    def test_discontinuous_lifecycle_is_failed(self):
        def patch(evidence):
            evidence["payload"]["events"].append({
                "event_id": "evt-2", "from": "CREATED", "to": "CLOSED",
                "actor": "test-harness", "timestamp": "2026-12-20T00:01:00Z"})
        self.path, _ = make_case(self.root, evidence_patch={"LIFECYCLE_HISTORY": patch})
        result = self.verify()
        self.assertEqual(result.disposition, "FAILED")
        self.assertIn("E_LIFECYCLE_INVALID", result.reason_codes)
        self.assertEqual(result.invariant_results["I9"], "FAIL")

    def test_zero_case_pass_rejected(self):
        def patch(evidence):
            evidence["payload"]["cases_run"] = 0
        self.path, _ = make_case(self.root, evidence_patch={"SCOPE_RESULT": patch})
        result = self.verify()
        self.assertEqual(result.disposition, "FAILED")
        self.assertIn("E_SCOPE_CONTRADICTION", result.reason_codes)
        self.assertEqual(result.invariant_results["I6"], "FAIL")

    def test_hardware_specific_receipt_without_probe_is_hold(self):
        def patch(receipt):
            receipt["receipt_class"] = "HARDWARE_SPECIFIC_EXECUTION"
            receipt["execution"].update(requested_backend="avx512", executed_backend="avx512")
        def bind_avx(evidence):
            evidence["payload"].update(requested_backend="avx512", executed_backend="avx512", claimed_symbol="avx512_kernel", executed_symbol="avx512_kernel")
        def bind_execution(evidence):
            evidence["payload"]["executed_backend"] = "avx512"
        self.path, _ = make_case(self.root, patch, {"TARGET_BINDING": bind_avx, "EXECUTION_RECORD": bind_execution})
        result = self.verify()
        self.assertEqual(result.disposition, "HOLD")
        self.assertIn("E_EVIDENCE_NOT_FOUND", result.reason_codes)
        self.assertEqual(result.invariant_results["I4"], "HOLD")
        self.assertEqual(result.invariant_results["I7"], "HOLD")

    def test_hardware_probe_must_match_declared_features(self):
        kinds = ["BUILD_IDENTITY", "TARGET_BINDING", "SCOPE_RESULT",
                 "GATE_RECORD", "LIFECYCLE_HISTORY", "HARDWARE_PROBE",
                 "DISASSEMBLY", "HARNESS_ISOLATION"]
        def patch(receipt):
            receipt["receipt_class"] = "HARDWARE_SPECIFIC_EXECUTION"
            receipt["execution"].update(requested_backend="avx512", executed_backend="avx512")
        def bad_probe(evidence):
            evidence["payload"]["present_features"] = []
        def bind_avx(evidence):
            evidence["payload"].update(requested_backend="avx512", executed_backend="avx512", claimed_symbol="avx512_kernel", executed_symbol="avx512_kernel")
        def bind_execution(evidence):
            evidence["payload"]["executed_backend"] = "avx512"
        self.path, _ = make_case(self.root, patch, {"HARDWARE_PROBE": bad_probe, "TARGET_BINDING": bind_avx, "EXECUTION_RECORD": bind_execution}, kinds)
        result = self.verify()
        self.assertEqual(result.disposition, "FAILED")
        self.assertIn("E_HARDWARE_CONTRADICTION", result.reason_codes)
        self.assertEqual(result.invariant_results["I4"], "FAIL")

    def test_mutated_scope_identity_rejected(self):
        def patch(evidence):
            evidence["payload"]["scope_id"] = "different-scope"
        self.path, _ = make_case(self.root, evidence_patch={"SCOPE_RESULT": patch})
        result = self.verify()
        self.assertEqual(result.disposition, "FAILED")
        self.assertIn("E_SCOPE_CONTRADICTION", result.reason_codes)


    def test_receipt_cannot_assert_authority(self):
        self.path, _ = make_case(self.root, lambda r: r.update(authority_granted=True))
        result = self.verify()
        self.assertEqual(result.disposition, "FAILED")
        self.assertIn("E_AUTHORITY_CLAIMED", result.reason_codes)
        self.assertEqual(result.invariant_results["I1"], "FAIL")

    def test_target_symbol_substitution_rejected(self):
        def patch(evidence):
            evidence["payload"]["executed_symbol"] = "different_symbol"
        self.path, _ = make_case(self.root, evidence_patch={"TARGET_BINDING": patch})
        result = self.verify()
        self.assertEqual(result.disposition, "FAILED")
        self.assertIn("E_TARGET_MISMATCH", result.reason_codes)
        self.assertEqual(result.invariant_results["I2"], "FAIL")

    def test_build_identity_evidence_mismatch_rejected(self):
        def patch(evidence):
            evidence["payload"]["artifact_sha256"] = "c" * 64
        self.path, _ = make_case(self.root, evidence_patch={"BUILD_IDENTITY": patch})
        result = self.verify()
        self.assertEqual(result.disposition, "FAILED")
        self.assertIn("E_BUILD_IDENTITY_MISMATCH", result.reason_codes)
        self.assertEqual(result.invariant_results["I3"], "FAIL")

    def test_artifact_bytes_are_rehashed_not_merely_declared(self):
        self.path, receipt = make_case(self.root)
        artifact_path = self.root / receipt["build"]["artifact_ref"]["path"]
        artifact_path.write_bytes(artifact_path.read_bytes() + b"tampered")
        result = self.verify()
        self.assertEqual(result.disposition, "FAILED")
        self.assertIn("E_EVIDENCE_DIGEST_MISMATCH", result.reason_codes)

    def test_dependency_lock_bytes_are_rehashed(self):
        self.path, receipt = make_case(self.root)
        lock_path = self.root / receipt["build"]["dependency_lock_ref"]["path"]
        lock_path.write_bytes(lock_path.read_bytes() + b"tampered")
        result = self.verify()
        self.assertEqual(result.disposition, "FAILED")
        self.assertIn("E_EVIDENCE_DIGEST_MISMATCH", result.reason_codes)

    def test_hardware_observation_origin_is_not_self_authenticated(self):
        kinds = ["BUILD_IDENTITY", "EXECUTION_RECORD", "TARGET_BINDING", "SCOPE_RESULT",
                 "GATE_RECORD", "LIFECYCLE_HISTORY", "HARDWARE_PROBE", "DISASSEMBLY",
                 "HARNESS_ISOLATION"]
        def receipt_patch(receipt):
            receipt["receipt_class"] = "HARDWARE_SPECIFIC_EXECUTION"
            receipt["execution"].update(requested_backend="avx512", executed_backend="avx512")
        def bind_target(evidence):
            evidence["payload"].update(requested_backend="avx512", executed_backend="avx512",
                                       claimed_symbol="avx512_kernel", executed_symbol="avx512_kernel")
        def bind_execution(evidence):
            evidence["payload"]["executed_backend"] = "avx512"
        def bind_disassembly(evidence):
            evidence["payload"]["symbol"] = "avx512_kernel"
        self.path, _ = make_case(self.root, receipt_patch,
            {"TARGET_BINDING": bind_target, "EXECUTION_RECORD": bind_execution,
             "DISASSEMBLY": bind_disassembly}, kinds)
        result = self.verify()
        self.assertEqual(result.disposition, "HOLD")
        self.assertIn("E_OBSERVATION_INCOMPLETE", result.reason_codes)
        self.assertEqual(result.invariant_results["I7"], "HOLD")

    def test_unknown_schema_version_rejected(self):
        self.path, _ = make_case(self.root, lambda r: r.update(schema_version="9.9"))
        result = self.verify()
        self.assertEqual(result.disposition, "FAILED")
        self.assertIn("E_SCHEMA_UNSUPPORTED_VERSION", result.reason_codes)

    def test_malformed_utf8_receipt_fails_clean(self):
        raw = self.path.read_bytes()
        self.assertIn(b"receipt-1", raw)
        self.path.write_bytes(raw.replace(b"receipt-1", b"\xff\xfe\xfa", 1))
        result = self.verify()
        self.assertEqual(result.disposition, "FAILED")
        self.assertIn("E_RECEIPT_UNREADABLE", result.reason_codes)

    def test_deeply_nested_receipt_fails_clean(self):
        deep = b'{"schema_version":"2.1","receipt_id":"receipt-1","x":' + b"[" * 100000 + b"]" * 100000 + b"}"
        self.path.write_bytes(deep)
        result = self.verify()
        self.assertEqual(result.disposition, "FAILED")
        self.assertIn("E_RECEIPT_UNREADABLE", result.reason_codes)

    def test_brackets_inside_json_strings_do_not_count_as_nesting(self):
        self.path, _ = make_case(
            self.root,
            lambda receipt: receipt["claim"].update(description="[" * 300 + "]" * 300),
        )
        result = self.verify()
        self.assertEqual(result.disposition, "LIMITED")
        self.assertIn("W_AUTHENTICITY_UNVERIFIED", result.reason_codes)

    def test_hardware_backend_cannot_route_through_weak_class(self):
        def patch(receipt):
            receipt["execution"].update(requested_backend="avx512", executed_backend="avx512")
        def bind_avx(evidence):
            evidence["payload"].update(requested_backend="avx512", executed_backend="avx512", claimed_symbol="avx512_kernel", executed_symbol="avx512_kernel")
        def bind_execution(evidence):
            evidence["payload"]["executed_backend"] = "avx512"
        self.path, _ = make_case(self.root, patch, {"TARGET_BINDING": bind_avx, "EXECUTION_RECORD": bind_execution})
        result = self.verify()
        self.assertIn("E_RECEIPT_CLASS_MISMATCH", result.reason_codes)
        self.assertEqual(result.invariant_results["I4"], "HOLD")
        self.assertEqual(result.invariant_results["I7"], "HOLD")
        self.assertNotEqual(result.disposition, "LIMITED")

    def test_sse_isa_family_requires_hardware_specific_class(self):
        for backend in ("sse", "sse2", "sse3", "ssse3", "sse4", "sse4.1", "sse4.2"):
            with self.subTest(backend=backend):
                def patch(receipt):
                    receipt["execution"].update(
                        requested_backend=backend, executed_backend=backend
                    )

                def bind_target(evidence):
                    evidence["payload"].update(
                        requested_backend=backend,
                        executed_backend=backend,
                        claimed_symbol="sse_kernel",
                        executed_symbol="sse_kernel",
                    )

                def bind_execution(evidence):
                    evidence["payload"]["executed_backend"] = backend

                self.path, _ = make_case(
                    self.root,
                    patch,
                    {"TARGET_BINDING": bind_target, "EXECUTION_RECORD": bind_execution},
                )
                result = self.verify()
                self.assertIn("E_RECEIPT_CLASS_MISMATCH", result.reason_codes)
                self.assertEqual(result.invariant_results["I4"], "HOLD")
                self.assertEqual(result.invariant_results["I7"], "HOLD")
                self.assertNotEqual(result.disposition, "LIMITED")

    def test_hardware_isa_detection_avoids_unrelated_substrings(self):
        for backend in ("passenger", "message-queue", "svelte", "scalar", "baseline"):
            with self.subTest(backend=backend):
                def patch_receipt(receipt):
                    receipt["execution"].update(
                        requested_backend=backend, executed_backend=backend
                    )

                def bind_target(evidence):
                    evidence["payload"].update(
                        requested_backend=backend,
                        executed_backend=backend,
                        claimed_symbol="scalar_kernel",
                        executed_symbol="scalar_kernel",
                    )

                def bind_execution(evidence):
                    evidence["payload"]["executed_backend"] = backend

                self.path, _ = make_case(
                    self.root,
                    patch_receipt,
                    {"TARGET_BINDING": bind_target, "EXECUTION_RECORD": bind_execution},
                )
                result = self.verify()
                self.assertNotIn("E_RECEIPT_CLASS_MISMATCH", result.reason_codes)
                self.assertEqual(result.disposition, "LIMITED")

    def test_first_gate_must_not_claim_predecessor(self):
        def patch(evidence):
            evidence["payload"]["predecessor_id"] = "unbound-predecessor"
        self.path, _ = make_case(self.root, evidence_patch={"GATE_RECORD": patch})
        result = self.verify()
        self.assertEqual(result.disposition, "FAILED")
        self.assertIn("E_GATE_ORDER_INVALID", result.reason_codes)


if __name__ == "__main__":
    unittest.main(verbosity=2)
