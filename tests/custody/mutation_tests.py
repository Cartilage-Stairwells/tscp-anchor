#!/usr/bin/env python3
"""Run custody verifier unit and integration mutation/regression tests."""
import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent
loader = unittest.TestLoader()
suite = unittest.TestSuite()
for directory in (ROOT / "unit", ROOT / "integration"):
    suite.addTests(loader.discover(str(directory), pattern="test_*.py"))
runner = unittest.TextTestRunner(verbosity=2)
result = runner.run(suite)
sys.exit(0 if result.wasSuccessful() else 1)
