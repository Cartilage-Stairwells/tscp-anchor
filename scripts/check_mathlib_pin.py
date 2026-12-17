#!/usr/bin/env python3
"""Gate: the pinned Mathlib revision must agree with the repository toolchain.

A Mathlib revision carries its own `lean-toolchain`. Pinning a revision whose
toolchain differs from this repository's leaves the build non-reproducible in a
way that looks pinned: the require line is a full SHA, a reviewer sees a pin, and
the mismatch only surfaces as a build failure or a silent Lake override.

This checks three things and reports them separately:

  PIN_FORM          the require line names a full 40-character SHA, not a branch
  TOOLCHAIN_MATCH   the pinned revision's lean-toolchain equals ours
  RESULT            PASS, FAIL, or INCOMPLETE (network unavailable)

Exit 0 PASS, 1 FAIL, 2 INCOMPLETE.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import sys
import urllib.request

MATHLIB = "leanprover-community/mathlib4"
REQUIRE_RE = re.compile(
    r'require\s+mathlib\s+from\s+git\s+"([^"]+)"(?:\s*@\s*"([^"]+)")?'
)


def read_text(path: str) -> str:
    with open(path, encoding="utf-8") as fh:
        return fh.read()


def fetch_toolchain(rev: str, timeout: float = 30.0) -> str | None:
    """Return Mathlib's lean-toolchain at `rev`, or None if it cannot be read."""
    url = f"https://api.github.com/repos/{MATHLIB}/contents/lean-toolchain?ref={rev}"
    headers = {"Accept": "application/vnd.github.raw", "User-Agent": "mathlib-pin-gate"}
    # Unauthenticated API calls are capped at 60/hour per IP; a CI runner pool
    # shares addresses and trips that cap, which read as INCOMPLETE and failed
    # the gate without anything being wrong with the pin.
    token = os.environ.get("GITHUB_TOKEN") or os.environ.get("GH_TOKEN")
    if token:
        headers["Authorization"] = f"Bearer {token}"
    req = urllib.request.Request(url, headers=headers)
    try:
        with urllib.request.urlopen(req, timeout=timeout) as resp:
            return resp.read().decode("utf-8").strip()
    except Exception:
        return None


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--lakefile", default="lakefile.lean")
    ap.add_argument("--toolchain", default="lean-toolchain")
    ap.add_argument("--json-out", default=None)
    args = ap.parse_args()

    try:
        lakefile = read_text(args.lakefile)
        ours = read_text(args.toolchain).strip()
    except OSError as exc:
        print(f"INCOMPLETE: cannot read inputs: {exc}")
        return 2

    m = REQUIRE_RE.search(lakefile)
    if not m:
        print("PIN_FORM: FAIL — no `require mathlib from git` line found")
        print("RESULT: FAIL")
        return 1

    url, rev = m.group(1), m.group(2)
    pin_form_ok = rev is not None and re.fullmatch(r"[0-9a-f]{40}", rev) is not None
    print(
        f"PIN_FORM: {'PASS' if pin_form_ok else 'FAIL'} — "
        f"rev={rev or '(none: branch or floating)'} from {url}"
    )
    if not pin_form_ok:
        print("RESULT: FAIL — the require line does not name a full commit SHA")
        return 1

    theirs = fetch_toolchain(rev)
    if theirs is None:
        print("TOOLCHAIN_MATCH: INCOMPLETE — could not read the pinned revision's lean-toolchain")
        print("RESULT: INCOMPLETE (network or revision unavailable)")
        return 2

    match = theirs == ours
    print(
        f"TOOLCHAIN_MATCH: {'PASS' if match else 'FAIL'} — "
        f"pinned={theirs} ours={ours}"
    )

    if args.json_out:
        with open(args.json_out, "w", encoding="utf-8") as fh:
            json.dump(
                {"url": url, "rev": rev, "pinned_toolchain": theirs, "our_toolchain": ours,
                 "match": match},
                fh, indent=2,
            )

    print(f"RESULT: {'PASS' if match else 'FAIL'}")
    return 0 if match else 1


if __name__ == "__main__":
    sys.exit(main())
