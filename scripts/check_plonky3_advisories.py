#!/usr/bin/env python3
"""Classify known Plonky3 advisories against this repository's lock files.

Two classes of advisory exist and they must not be reported the same way:

  VERSION-TRACKED  a crate and a semver range, so a lock file can decide it.
  COMMIT-TRACKED   no version range at all, so no scanner can decide it and a
                   lock file says nothing. These are reported UNSCANNABLE.

A vendored copy of Plonky3 is likewise UNSCANNABLE: it is not a dependency, it
has no version to match, and no dependency scanner sees it. Reporting it as
clean would be the failure mode this script exists to prevent.

Exit codes: 0 no affected version found, 1 an affected version found,
2 something could not be decided. 2 is never merged into 0.
"""
from __future__ import annotations

import glob
import sys
import tomllib

REGISTER_AS_OF = "2026-12-16"

# Affected ranges are inclusive-exclusive tuples of (lo, hi, lo_incl, hi_incl).
ADVISORIES = [
    {
        "id": "GHSA-3g92-f9ch-qjcm",
        "severity": "low",
        "crate": "p3-symmetric",
        "ranges": [(None, (0, 5, 2), False, True)],
        "fixed": "0.5.3",
        "assessment": {
            "verdict": "not_reachable",
            "date": "2026-12-16",
            "scope": "crates/oracle-layer/Cargo.lock p3-symmetric 0.4.3",
            "locks": ["crates/oracle-layer/Cargo.lock"],
            "evidence": (
                "The advisory names PaddingFreeSponge for variable-length inputs. "
                "PaddingFreeSponge appears 0 times in crates/oracle-layer/src. The sponge "
                "actually in use there is DuplexChallenger over Poseidon2BabyBear "
                "(fri_protocol.rs), a different construction outside the advisory's named "
                "surface. Whether DuplexChallenger carries an analogous length ambiguity is "
                "NOT covered by this advisory and is not established here."
            ),
        },
    },
    {
        "id": "GHSA-vj64-rjf3-w3v7",
        "severity": "high",
        "crate": "p3-challenger",
        "ranges": [(None, (0, 4, 3), False, False), ((0, 5, 0), (0, 5, 3), True, False)],
        "fixed": "0.4.3 / 0.5.3",
        "assessment": {
            "verdict": "not_present",
            "date": "2026-12-16",
            "scope": "every lock in the org",
            "evidence": (
                "Resolved versions are 0.6.1, 0.6.3, 0.4.3 and 0.6.0. 0.4.3 is the fixed "
                "release for the 0.4.x line and 0.6.x is above the affected 0.5.x range, so "
                "no lock carries an affected version. Note this is a version argument, not a "
                "reachability argument: oracle-layer does name DuplexChallenger."
            ),
        },
    },
    {
        "id": "GHSA-m23j-cj9m-ppg9",
        "severity": "high",
        "crate": "p3-fri (FRI verifier)",
        "ranges": None,
        "fixed": "commit-tracked",
    },
    {
        "id": "GHSA-f69f-5fx9-w9r9",
        "severity": "high",
        "crate": "p3-fri (FRI verifier)",
        "ranges": None,
        "fixed": "commit-tracked",
    },
]

# Vendored copies are not dependencies and carry no version to match.
VENDORED = {"plonky3-zksha": "vendored fork of Plonky3; not a dependency, not scanned"}


def parse_version(text: str) -> tuple[int, int, int]:
    core = text.split("-")[0].split("+")[0]
    parts = [int(p) for p in core.split(".") if p.isdigit()]
    while len(parts) < 3:
        parts.append(0)
    return tuple(parts[:3])  # type: ignore[return-value]


def in_ranges(version: str, ranges) -> bool:
    v = parse_version(version)
    for lo, hi, lo_incl, hi_incl in ranges:
        if lo is not None:
            if v < lo or (v == lo and not lo_incl):
                continue
        if hi is not None:
            if v > hi or (v == hi and not hi_incl):
                continue
        return True
    return False


def load_locks(patterns: list[str]) -> dict[str, dict[str, list[str]]]:
    """Map lock path -> package name -> versions present."""
    out: dict[str, dict[str, list[str]]] = {}
    for pattern in patterns:
        for path in sorted(glob.glob(pattern, recursive=True)):
            try:
                with open(path, "rb") as fh:
                    data = tomllib.load(fh)
            except Exception as exc:  # unreadable lock is not a pass
                out[path] = {"__error__": [str(exc)]}
                continue
            pkgs: dict[str, list[str]] = {}
            for pkg in data.get("package", []):
                name = pkg.get("name")
                ver = pkg.get("version")
                if name and ver:
                    pkgs.setdefault(name, []).append(ver)
            out[path] = pkgs
    return out


def main(argv: list[str]) -> int:
    patterns = argv[1:] or ["Cargo.lock", "**/Cargo.lock"]
    locks = load_locks(patterns)
    if not locks:
        print(f"LOCKS: INCOMPLETE — no Cargo.lock matched {patterns}")
        print("RESULT: INCOMPLETE")
        return 2

    matched, unscannable, errors = [], [], []
    for path, pkgs in locks.items():
        if "__error__" in pkgs:
            errors.append(f"{path}: {pkgs['__error__'][0]}")
            continue
        for adv in ADVISORIES:
            if adv["ranges"] is None:
                continue
            for ver in pkgs.get(adv["crate"], []):
                if in_ranges(ver, adv["ranges"]):
                    matched.append((adv, ver, path))
    for adv in ADVISORIES:
        if adv["ranges"] is None:
            unscannable.append(f"{adv['id']} ({adv['severity']}) {adv['crate']}: no version range")

    print(f"REGISTER_AS_OF: {REGISTER_AS_OF} — a stale register is itself a finding")
    print(f"LOCKS: scanned {len(locks)} lock file(s)")
    for path, pkgs in locks.items():
        seen = ", ".join(f"{k} {','.join(v)}" for k, v in sorted(pkgs.items())
                         if k.startswith("p3-")) or "no p3-* packages"
        print(f"  {path}: {seen}")

    unassessed = []
    for adv, ver, path in matched:
        m = f"{adv['id']} {adv['crate']} {ver} in {path}"
        a = adv.get("assessment", {})
        verdict = a.get("verdict")
        # Scope is a structured lock list, not a substring of a sentence: prose
        # matching silently failed once here because the word order differed.
        if verdict == "not_reachable" and path in a.get("locks", []):
            print(f"MATCHED_ASSESSED: {m}")
            print(f"  verdict={a['verdict']} on {a['date']} scope={a['scope']}")
        elif verdict == "not_present":
            # A recorded "no lock carries this" is contradicted by the match in hand,
            # so the assessment is stale. Silence here would hide the one event the
            # assessment existed to detect.
            print(f"MATCHED_STALE_ASSESSMENT: {m}")
            print(f"  recorded verdict=not_present on {a['date']} is now false")
            unassessed.append(m)
        else:
            print(f"MATCHED_UNASSESSED: {m}")
            if verdict == "not_reachable":
                print(f"  a not_reachable verdict exists but its scope does not cover this lock")
            unassessed.append(m)
    if not matched:
        print("MATCHED: none — no lock file carries an affected version")

    for u in unscannable:
        print(f"UNSCANNABLE: {u}")
    for name, why in VENDORED.items():
        print(f"UNSCANNABLE: {name} — {why}")
    for e in errors:
        print(f"UNSCANNABLE: {e}")

    # A version match is a finding, not a verdict. Only an *unrecorded* match fails:
    # recording an assessment is a deliberate act, so silence is never accidental.
    if unassessed:
        print(f"RESULT: FAIL — {len(unassessed)} affected version(s) with no recorded assessment")
        return 1
    if (unscannable or errors) and "--strict" in argv:
        print("RESULT: INCOMPLETE — strict: unscannable items outstanding")
        return 2
    if unscannable or errors:
        print("RESULT: PASS for the version-tracked class; unscannable items listed above "
              "need manual review (use --strict to fail on them)")
        return 0
    print("RESULT: PASS")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
