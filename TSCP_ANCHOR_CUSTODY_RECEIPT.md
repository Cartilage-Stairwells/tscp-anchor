# TSCP Anchor Custody Receipt

## Canonical State

Repository:
Triune-Oracle/tscp-anchor

Canonical branch:
master

History cleanup boundary:
00a2ab87

Archive policy:
Historical branches preserved under archive/* namespace.

## Guarantees

- Canonical branch does not include scrubbed historical material.
- Historical branches preserve engineering provenance.
- Archive branches are non-authoritative.
- Canonical commits require signed history.

## Verification

- git fsck --full: passed
- working tree: clean
- GPG signing: enabled
- remote alignment: verified

Date:
2026-07-16


---

## Status Addendum (2026-12-18)

The original 2026-07-16 receipt above is preserved verbatim as a historical record. Current status:

- **Canonical repository migration:** The canonical repository migrated from `Triune-Oracle/tscp-anchor` (now legacy, billing-locked, CI non-functional) to `Cartilage-Stairwells/tscp-anchor`.
- **Commit signature verification:** Although the historical receipt states that canonical commits require signed history, several recent `master` commits (including `3fee345`, `dc1fd00`, `c214e1c`, `b14d9c2`, `5880d12`, `e17439e`, and `53ff601`) do not carry a GitHub Verified GPG signature badge.
