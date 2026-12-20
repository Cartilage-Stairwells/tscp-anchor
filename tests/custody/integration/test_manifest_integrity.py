import hashlib
import subprocess
import sys
import tomllib
import unittest
from pathlib import Path

REPO = Path(__file__).resolve().parents[3]
ROOT = Path(__file__).resolve().parents[1]
MANIFEST = ROOT / "receipt-fixtures.toml"
sys.path.insert(0, str(ROOT))
from verify_custody_receipts import verify_receipt  # noqa: E402


class ManifestIntegrationTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        with MANIFEST.open("rb") as stream:
            cls.manifest = tomllib.load(stream)
        cls.entries = cls.manifest["fixtures"]
        cls.by_path = {entry["path"]: entry for entry in cls.entries}

    def test_manifest_explicitly_covers_all_historical_json(self):
        actual = {p.name for p in ROOT.glob("*.json")}
        listed = {p for p, entry in self.by_path.items() if entry["kind"] == "historical"}
        self.assertEqual(actual, listed)
        self.assertEqual(len(listed), 12)
        self.assertEqual(self.manifest["historical_fixture_count"], 12)

    def test_historical_fixtures_are_byte_identical_to_baseline_blobs(self):
        for entry in self.entries:
            if entry["kind"] != "historical":
                continue
            path = ROOT / entry["path"]
            self.assertEqual(hashlib.sha256(path.read_bytes()).hexdigest(), entry["sha256"])
            actual_blob = subprocess.check_output(
                ["git", "-C", str(REPO), "hash-object", str(path)], text=True
            ).strip()
            self.assertEqual(actual_blob, entry["baseline_git_blob_sha1"], entry["path"])

    def test_historical_migration_oracle_is_four_hold_eight_failed(self):
        counts = {"HOLD": 0, "FAILED": 0, "VERIFIED": 0, "LIMITED": 0}
        for entry in self.entries:
            if entry["kind"] != "historical":
                continue
            result = verify_receipt(ROOT / entry["path"], ROOT, self.manifest)
            self.assertEqual(result.disposition, entry["expected_disposition"], entry["path"])
            self.assertEqual(set(result.reason_codes), set(entry["expected_reason_codes"]), entry["path"])
            counts[result.disposition] += 1
        self.assertEqual(counts, {"HOLD": 4, "FAILED": 8, "VERIFIED": 0, "LIMITED": 0})

    def test_synthetic_v2_positive_control_is_limited_not_verified(self):
        entry = self.by_path["fixtures/v2/receipts/synthetic_limited.json"]
        result = verify_receipt(ROOT / entry["path"], ROOT, self.manifest)
        self.assertEqual(result.disposition, "LIMITED")
        self.assertEqual(result.reason_codes, ["W_AUTHENTICITY_UNVERIFIED"])
        self.assertTrue(all(value == "PASS" for value in result.invariant_results.values()))

    def test_manifest_cli_returns_zero_only_for_exact_oracle_match(self):
        result = subprocess.run(
            [sys.executable, str(ROOT / "verify_custody_receipts.py"),
             "--fixture-root", str(ROOT)],
            capture_output=True, text=True, check=False,
        )
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("13/13 manifest entries matched", result.stdout)


if __name__ == "__main__":
    unittest.main(verbosity=2)
