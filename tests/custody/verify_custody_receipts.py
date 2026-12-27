#!/usr/bin/env python3
"""Strict custody receipt verifier.

Receipt verification is deliberately split into structure, reference integrity,
consistency, and authenticity. A digest establishes byte consistency only.
Without an independently authenticated trust root this verifier never emits
VERIFIED; complete but unauthenticated records are LIMITED.
"""
from __future__ import annotations

import argparse
import hashlib
from datetime import datetime
import json
import re
import tomllib
from dataclasses import dataclass, field
from decimal import Decimal
from pathlib import Path
from typing import Any

INVARIANTS = {
    "I1": "Authority Neutrality",
    "I2": "Target Binding",
    "I3": "Build Artifact Identity",
    "I4": "Hardware Presence",
    "I5": "Fallback Prohibition",
    "I6": "Claim Scope Integrity",
    "I7": "Observation Independence",
    "I8": "Gate Ordering",
    "I9": "Receipt Lifecycle Integrity",
}
HEX64 = re.compile(r"^[0-9a-f]{64}$")
HEX40 = re.compile(r"^[0-9a-f]{40}$")
CANONICAL_ALGORITHM_ID = re.compile(r"^algo/[a-z0-9-]+@[0-9]+$")
RECEIPT_REQUIRED = {
    "schema_version", "receipt_id", "receipt_class", "subject", "execution",
    "claim", "build", "evidence_refs", "gate_refs", "lifecycle_ref",
}
SUBJECT_REQUIRED = {"subject_id", "repository", "commit_sha"}
EXECUTION_REQUIRED = {
    "execution_id", "run_id", "run_attempt", "target_triple",
    "requested_backend", "executed_backend", "invoked", "fallback_used",
}
CLAIM_REQUIRED = {"claim_id", "scope_id", "description"}
BUILD_REQUIRED = {
    "compiler", "cargo_features", "build_flags",
    "dependency_lock_sha256", "artifact_sha256", "artifact_ref", "dependency_lock_ref",
}
EVIDENCE_TYPES = {
    "BUILD_IDENTITY", "EXECUTION_RECORD", "TARGET_BINDING", "HARDWARE_PROBE",
    "DISASSEMBLY", "HARNESS_ISOLATION", "SCOPE_RESULT", "GATE_RECORD",
    "LIFECYCLE_HISTORY", "ALGORITHM_TELEMETRY_BUNDLE",
}
ORIGINS = {
    "SYNTHETIC_TEST_ONLY", "PRODUCER_REPORTED", "PLATFORM_REPORTED",
    "INDEPENDENTLY_OBSERVED",
}
HARDWARE_TYPES = {"DISASSEMBLY", "HARDWARE_PROBE", "HARNESS_ISOLATION"}
# Match complete ISA-family tokens rather than arbitrary substrings or
# broad prefixes. This recognizes concrete variants (SSE2/SSE3/SSSE3/SSE4,
# AVX2/AVX512F, SVE2) without misclassifying unrelated names such as "svelte".
HARDWARE_ISA_TOKEN = re.compile(
    r"^(?:avx(?:[0-9]+[a-z0-9]*)?|sse(?:[234](?:[12])?)?|ssse3|neon|sve[0-9]*|asimd)$"
)


def _uses_hardware_isa(backend_text: str) -> bool:
    tokens = re.findall(r"[a-z0-9]+", backend_text.lower())
    return any(HARDWARE_ISA_TOKEN.fullmatch(token) for token in tokens)


@dataclass
class VerificationResult:
    receipt_id: str
    disposition: str
    reason_codes: list[str] = field(default_factory=list)
    invariant_results: dict[str, str] = field(default_factory=dict)
    details: list[str] = field(default_factory=list)

    def add(self, code: str, detail: str, disposition: str = "FAILED") -> None:
        if code not in self.reason_codes:
            self.reason_codes.append(code)
        self.details.append(detail)
        if disposition == "FAILED":
            self.disposition = "FAILED"
        elif disposition == "HOLD" and self.disposition not in {"FAILED"}:
            self.disposition = "HOLD"


def _obj(value: Any) -> bool:
    return isinstance(value, dict)


def _nonempty(value: Any) -> bool:
    return isinstance(value, str) and bool(value.strip())


def _required(obj: Any, fields: set[str], prefix: str, result: VerificationResult) -> bool:
    if not _obj(obj):
        result.add("E_SCHEMA_INVALID_TYPE", f"{prefix} must be an object")
        return False
    missing = sorted(fields - obj.keys())
    if missing:
        result.add("E_SCHEMA_MISSING_FIELD", f"{prefix} missing fields: {', '.join(missing)}", "HOLD")
        return False
    return True


def _valid_sha(value: Any) -> bool:
    return isinstance(value, str) and HEX64.fullmatch(value) is not None


def _reject_duplicate_json_keys(pairs: list[tuple[str, Any]]) -> dict[str, Any]:
    result: dict[str, Any] = {}
    for key, value in pairs:
        if key in result:
            raise json.JSONDecodeError(f"duplicate object key: {key!r}", "", 0)
        result[key] = value
    return result


def _reject_nonfinite_json_constant(value: str) -> None:
    raise json.JSONDecodeError(f"non-standard numeric constant: {value}", "", 0)


MAX_JSON_NESTING_DEPTH = 256


def _enforce_json_nesting_limit(raw: bytes, max_depth: int = MAX_JSON_NESTING_DEPTH) -> None:
    """Reject excessive JSON container nesting consistently across Python versions.

    Do not rely on the interpreter's recursion limit: JSON decoder behavior can
    vary by Python release. Brackets inside quoted strings are ignored.

    The budget includes the root container: a document is rejected when total
    container depth exceeds max_depth, i.e. root + max_depth-1 nested
    containers are accepted (root + 255 for the default 256).
    """
    depth = 0
    in_string = False
    escaped = False
    for byte in raw:
        if in_string:
            if escaped:
                escaped = False
            elif byte == 0x5C:
                escaped = True
            elif byte == 0x22:
                in_string = False
        elif byte == 0x22:
            in_string = True
        elif byte in (0x5B, 0x7B):
            depth += 1
            if depth > max_depth:
                raise ValueError(f"JSON nesting exceeds maximum depth of {max_depth}")
        elif byte in (0x5D, 0x7D):
            depth = max(0, depth - 1)


def _load_json(path: Path) -> Any:
    raw = path.read_bytes()
    _enforce_json_nesting_limit(raw)
    return json.loads(
        raw.decode("utf-8"),
        object_pairs_hook=_reject_duplicate_json_keys,
        parse_constant=_reject_nonfinite_json_constant,
    )


# --- A11: pinned telemetry record schema (subset interpreter) -------------
# Contract: the pinned canonical schema plus the A11 validation profile
# (format: date-time asserted under the RFC 3339 profile in
# _valid_rfc3339_datetime). Closure claim is schema conformance of declared
# records only; it does not establish producer authenticity, collector
# identity, measurement truth, or collection during the claimed execution.
# HOLD -- SOUNDNESS OPEN.
#
# Provenance of the vendored bytes (see schemas/*.provenance.md):
#   Cartilage-Stairwells/canonical-algo-spec, schemas/telemetry-evidence.schema.json,
#   PR #10 head 90f2d0af843f5fc4b2573e73d1f284da2e4b2c9b,
#   Git blob b13522aecdd30c947cf7e37a2bd2f3507dd1efe4 (provenance only).
# Runtime pin is the raw-byte SHA-256 below; a mismatch is a hard error.
TELEMETRY_RECORD_SCHEMA_SHA256 = (
    "96ad75824a013deb4bfc48b6794fa640d0258b42ab8c1682b592f8956844c3cd"
)
TELEMETRY_RECORD_SCHEMA_PATH = (
    Path(__file__).resolve().parent / "schemas" / "telemetry-evidence.schema.json"
)
_SCHEMA_ASSERTION_KEYWORDS = {
    "type", "required", "properties", "additionalProperties", "enum",
    "const", "pattern", "minLength", "minimum", "maximum", "format",
    "allOf", "if", "then",
}
_SCHEMA_ANNOTATION_KEYWORDS = {"$schema", "$id", "title", "description"}
_SCHEMA_TYPES = {"object", "array", "string", "number", "integer", "boolean", "null"}
_RFC3339_DATETIME = re.compile(
    r"^([0-9]{4})-([0-9]{2})-([0-9]{2})[Tt]"
    r"([0-9]{2}):([0-9]{2}):([0-9]{2})(\.[0-9]+)?"
    r"([Zz]|[+-][0-9]{2}:[0-9]{2})\Z"
)


class _UnsupportedSchemaError(ValueError):
    """Pinned schema uses a keyword/construct outside the A11 subset."""


def _valid_rfc3339_datetime(value: str) -> bool:
    """A11 RFC 3339 profile: T/t separator, mandatory offset, optional
    fractional seconds, real calendar validity, offset hour <= 23 and
    minute <= 59. Space separator, missing offset, and leap second
    23:59:60 are rejected (profile restriction, not full RFC 3339)."""
    match = _RFC3339_DATETIME.match(value)
    if match is None:
        return False
    year, month, day, hour, minute, second = (int(match.group(i)) for i in range(1, 7))
    if not 1 <= month <= 12 or hour > 23 or minute > 59 or second > 59:
        return False
    leap = year % 4 == 0 and (year % 100 != 0 or year % 400 == 0)
    days_in_month = (31, 29 if leap else 28, 31, 30, 31, 30,
                     31, 31, 30, 31, 30, 31)[month - 1]
    if not 1 <= day <= days_in_month:
        return False
    offset = match.group(8)
    if offset not in ("Z", "z"):
        offset_hour, offset_minute = int(offset[1:3]), int(offset[4:6])
        if offset_hour > 23 or offset_minute > 59:
            return False
    return True


def _translate_schema_pattern(pattern: str) -> str:
    """Validate the supported pattern subset and translate to Python re.

    Supported: literals, character classes, quantifiers + {n} {n,m},
    anchors ^ $, and punctuation escapes. Anything else (groups,
    alternation, lookahead, backreferences, \\d-style class escapes,
    flags, bare . * ?) fails closed.

    JSON Schema pattern semantics are ECMA-262 search. ECMA-262 $ without
    the m flag matches only at end of input, while Python $ also matches
    before a final newline; a trailing $ is therefore translated to \\Z.
    This preserves the pinned schema's meaning (verified cross-engine);
    omitting it would admit e.g. 64-hex plus a trailing newline.
    """
    if not isinstance(pattern, str) or not pattern:
        raise _UnsupportedSchemaError(f"unsupported pattern: {pattern!r}")
    out: list[str] = []
    i = 0
    n = len(pattern)
    while i < n:
        ch = pattern[i]
        if ch == "^":
            if i != 0:
                raise _UnsupportedSchemaError(f"unsupported anchor position: {pattern!r}")
            out.append(ch)
            i += 1
        elif ch == "$":
            if i != n - 1:
                raise _UnsupportedSchemaError(f"unsupported anchor position: {pattern!r}")
            out.append(r"\Z")
            i += 1
        elif ch == "[":
            end = i + 1
            if end < n and pattern[end] == "^":
                end += 1
            if end < n and pattern[end] == "]":
                end += 1
            while end < n and pattern[end] != "]":
                if pattern[end] == "\\":
                    if end + 1 >= n or pattern[end + 1].isalnum():
                        raise _UnsupportedSchemaError(
                            f"unsupported character-class escape: {pattern!r}")
                    end += 2
                else:
                    end += 1
            if end >= n:
                raise _UnsupportedSchemaError(f"unterminated character class: {pattern!r}")
            body = pattern[i + 1:end]
            # Reject POSIX classes and nested-set constructs; plain ranges,
            # literals, and a trailing/leading hyphen are the subset.
            if "[:" in body or "&&" in body:
                raise _UnsupportedSchemaError(f"unsupported character class: {pattern!r}")
            out.append(pattern[i:end + 1])
            i = end + 1
        elif ch == "\\":
            if i + 1 >= n or pattern[i + 1].isalnum():
                raise _UnsupportedSchemaError(f"unsupported escape: {pattern!r}")
            out.append(pattern[i:i + 2])
            i += 2
        elif ch == "+":
            out.append(ch)
            i += 1
        elif ch == "{":
            match = re.match(r"\{([0-9]+)(?:,([0-9]+))?\}", pattern[i:])
            if match is None:
                raise _UnsupportedSchemaError(f"unsupported quantifier: {pattern!r}")
            if match.group(2) is not None and int(match.group(2)) < int(match.group(1)):
                raise _UnsupportedSchemaError(f"unsupported quantifier range: {pattern!r}")
            out.append(match.group(0))
            i += len(match.group(0))
        elif ch in "().*?|":
            raise _UnsupportedSchemaError(f"unsupported pattern construct {ch!r}: {pattern!r}")
        else:
            out.append(ch)
            i += 1
    translated = "".join(out)
    try:
        re.compile(translated)
    except re.error as exc:
        raise _UnsupportedSchemaError(f"uncompilable pattern {pattern!r}: {exc}") from exc
    return translated


def _check_schema_node(schema: Any, where: str = "$") -> None:
    """Fail closed on any keyword outside the A11 allowlists or on a
    malformed keyword value. Annotation keywords are recognized and
    ignored; property names inside properties/required are data."""
    if not _obj(schema):
        raise _UnsupportedSchemaError(f"schema at {where} is not an object")
    for keyword, value in schema.items():
        if keyword in _SCHEMA_ANNOTATION_KEYWORDS:
            if not isinstance(value, str):
                raise _UnsupportedSchemaError(f"{where}.{keyword} must be a string")
            continue
        if keyword not in _SCHEMA_ASSERTION_KEYWORDS:
            raise _UnsupportedSchemaError(f"unsupported schema keyword {keyword!r} at {where}")
        if keyword == "type":
            if not isinstance(value, str) or value not in _SCHEMA_TYPES:
                raise _UnsupportedSchemaError(f"unsupported type value at {where}: {value!r}")
        elif keyword == "required":
            if (not isinstance(value, list)
                    or any(not isinstance(item, str) or not item for item in value)
                    or len(set(value)) != len(value)):
                raise _UnsupportedSchemaError(f"malformed required at {where}")
        elif keyword == "properties":
            if not _obj(value):
                raise _UnsupportedSchemaError(f"malformed properties at {where}")
            for name, subschema in value.items():
                _check_schema_node(subschema, f"{where}.properties.{name}")
        elif keyword == "additionalProperties":
            if isinstance(value, bool):
                pass
            elif _obj(value):
                _check_schema_node(value, f"{where}.additionalProperties")
            else:
                raise _UnsupportedSchemaError(f"malformed additionalProperties at {where}")
        elif keyword == "enum":
            if not isinstance(value, list) or not value:
                raise _UnsupportedSchemaError(f"malformed enum at {where}")
        elif keyword == "pattern":
            _translate_schema_pattern(value)
        elif keyword == "minLength":
            if isinstance(value, bool) or not isinstance(value, int) or value < 0:
                raise _UnsupportedSchemaError(f"malformed minLength at {where}")
        elif keyword in ("minimum", "maximum"):
            if isinstance(value, bool) or not isinstance(value, (int, Decimal)):
                raise _UnsupportedSchemaError(f"malformed {keyword} at {where}")
            if isinstance(value, Decimal) and not value.is_finite():
                raise _UnsupportedSchemaError(f"non-finite {keyword} at {where}")
        elif keyword == "format":
            if value != "date-time":
                raise _UnsupportedSchemaError(f"unsupported format at {where}: {value!r}")
        elif keyword == "allOf":
            if not isinstance(value, list) or not value:
                raise _UnsupportedSchemaError(f"malformed allOf at {where}")
            for index, subschema in enumerate(value):
                _check_schema_node(subschema, f"{where}.allOf[{index}]")
        elif keyword in ("if", "then"):
            _check_schema_node(value, f"{where}.{keyword}")
        # const: any JSON value is well-formed.


def _parse_telemetry_record_schema(raw: bytes) -> dict[str, Any]:
    """Parse schema bytes strictly and fail closed outside the subset."""
    _enforce_json_nesting_limit(raw)
    schema = json.loads(
        raw.decode("utf-8"),
        object_pairs_hook=_reject_duplicate_json_keys,
        parse_constant=_reject_nonfinite_json_constant,
        parse_float=Decimal,
        parse_int=_strict_parse_int,
    )
    _check_schema_node(schema)
    return schema


def _load_telemetry_record_schema() -> dict[str, Any]:
    """Read the vendored schema, assert the raw-byte SHA-256 pin, and
    validate the keyword subset. Offline; no runtime fetching."""
    raw = TELEMETRY_RECORD_SCHEMA_PATH.read_bytes()
    actual = hashlib.sha256(raw).hexdigest()
    if actual != TELEMETRY_RECORD_SCHEMA_SHA256:
        raise _UnsupportedSchemaError(
            "vendored telemetry record schema SHA-256 mismatch: "
            f"expected {TELEMETRY_RECORD_SCHEMA_SHA256}, got {actual}")
    return _parse_telemetry_record_schema(raw)


def _strict_parse_int(text: str) -> int:
    # JSON grammar has already rejected leading zeros / bare signs before
    # parse_int is called; int() additionally enforces the interpreter's
    # digit limit, surfacing absurd integers as a parse failure.
    return int(text)


def _is_json_number(value: Any) -> bool:
    return not isinstance(value, bool) and isinstance(value, (int, Decimal))


def _json_equal(left: Any, right: Any) -> bool:
    """JSON Schema equality: 1 equals 1.0; true never equals 1."""
    if isinstance(left, bool) or isinstance(right, bool):
        return isinstance(left, bool) and isinstance(right, bool) and left == right
    if _is_json_number(left) and _is_json_number(right):
        return Decimal(left) == Decimal(right)
    if type(left) is not type(right):
        return False
    if isinstance(left, dict):
        return left.keys() == right.keys() and all(
            _json_equal(left[key], right[key]) for key in left)
    if isinstance(left, list):
        return len(left) == len(right) and all(
            _json_equal(a, b) for a, b in zip(left, right))
    return left == right


def _schema_type_matches(value: Any, type_name: str) -> bool:
    if type_name == "object":
        return _obj(value)
    if type_name == "array":
        return isinstance(value, list)
    if type_name == "string":
        return isinstance(value, str)
    if type_name == "boolean":
        return isinstance(value, bool)
    if type_name == "null":
        return value is None
    if type_name == "number":
        return _is_json_number(value) and (
            not isinstance(value, Decimal) or value.is_finite())
    if type_name == "integer":
        if isinstance(value, bool):
            return False
        if isinstance(value, int):
            return True
        # JSON Schema semantics: 5.0 and 5e0 are integer-valued.
        return isinstance(value, Decimal) and value.is_finite() and value == value.to_integral_value()
    return False


def _validate_against_schema(
    value: Any, schema: dict[str, Any], path: str,
    violations: list[tuple[str, str]],
) -> None:
    """Collect every violation as (json_path, constraint_kind).

    Keywords apply only to instance types they govern, per JSON Schema.
    Assumes _check_schema_node has already accepted the schema.
    """
    def here() -> str:
        return path if path else "$"

    if "const" in schema and not _json_equal(value, schema["const"]):
        violations.append((here(), "const"))
    if "enum" in schema and not any(_json_equal(value, item) for item in schema["enum"]):
        violations.append((here(), "enum"))
    if "type" in schema and not _schema_type_matches(value, schema["type"]):
        violations.append((here(), "type"))
    if isinstance(value, str):
        if "minLength" in schema and len(value) < schema["minLength"]:
            violations.append((here(), "minLength"))
        if "pattern" in schema:
            translated = _translate_schema_pattern(schema["pattern"])
            if re.search(translated, value) is None:
                violations.append((here(), "pattern"))
        if schema.get("format") == "date-time" and not _valid_rfc3339_datetime(value):
            violations.append((here(), "format"))
    if _is_json_number(value):
        number = Decimal(value)
        if "minimum" in schema and number < Decimal(schema["minimum"]):
            violations.append((here(), "range"))
        if "maximum" in schema and number > Decimal(schema["maximum"]):
            violations.append((here(), "range"))
    if _obj(value):
        for field_name in schema.get("required", []):
            if field_name not in value:
                child = f"{path}.{field_name}" if path else field_name
                violations.append((child, "required"))
        properties = schema.get("properties", {})
        for name, subschema in properties.items():
            if name in value:
                child = f"{path}.{name}" if path else name
                _validate_against_schema(value[name], subschema, child, violations)
        if "additionalProperties" in schema:
            additional = schema["additionalProperties"]
            for name in value:
                if name in properties:
                    continue
                child = f"{path}.{name}" if path else name
                if additional is False:
                    violations.append((child, "additional"))
                elif _obj(additional):
                    _validate_against_schema(value[name], additional, child, violations)
    for subschema in schema.get("allOf", []):
        _validate_against_schema(value, subschema, path, violations)
    if "if" in schema and "then" in schema:
        probe: list[tuple[str, str]] = []
        _validate_against_schema(value, schema["if"], path, probe)
        if not probe:
            _validate_against_schema(value, schema["then"], path, violations)


def _telemetry_record_schema_violations(
    record: Any, schema: dict[str, Any],
) -> list[tuple[str, str]]:
    """All violations in deterministic order (path, then constraint kind)."""
    violations: list[tuple[str, str]] = []
    _validate_against_schema(record, schema, "", violations)
    return sorted(set(violations))


def _safe_evidence_path(root: Path, relative: Any) -> Path:
    if not _nonempty(relative):
        raise ValueError("E_EVIDENCE_NOT_FOUND")
    candidate = Path(relative)
    if candidate.is_absolute() or any(part == ".." for part in candidate.parts):
        raise ValueError("E_EVIDENCE_PATH_ESCAPE")
    resolved_root = root.resolve(strict=True)
    resolved = (resolved_root / candidate).resolve(strict=True)
    if resolved != resolved_root and resolved_root not in resolved.parents:
        raise ValueError("E_EVIDENCE_PATH_ESCAPE")
    if not resolved.is_file():
        raise ValueError("E_EVIDENCE_NOT_FOUND")
    return resolved


def _verify_content_ref(ref: Any, root: Path, expected_digest: str, label: str, result: VerificationResult) -> None:
    if not _obj(ref) or not _nonempty(ref.get("path")) or not _valid_sha(ref.get("sha256")):
        result.add("E_SCHEMA_MISSING_FIELD", f"{label} requires a relative path and SHA-256", "HOLD")
        return
    if ref["sha256"] != expected_digest:
        result.add("E_BUILD_IDENTITY_MISMATCH", f"{label} digest does not match declared build digest")
        return
    try:
        path = _safe_evidence_path(root, ref["path"])
    except FileNotFoundError:
        result.add("E_EVIDENCE_NOT_FOUND", f"{label} file not found: {ref['path']}", "HOLD")
        return
    except ValueError as exc:
        result.add(str(exc), f"{label} path rejected: {ref['path']}")
        return
    try:
        actual = hashlib.sha256(path.read_bytes()).hexdigest()
    except OSError as exc:
        result.add("E_EVIDENCE_NOT_FOUND",
                   f"{label} file unreadable: {type(exc).__name__}", "HOLD")
        return
    if actual != expected_digest:
        result.add("E_EVIDENCE_DIGEST_MISMATCH", f"{label} bytes do not match declared SHA-256")


def _manifest_entries(manifest: dict[str, Any]) -> dict[str, dict[str, Any]]:
    entries = manifest.get("fixtures")
    if manifest.get("manifest_version") != 1:
        raise ValueError("unsupported fixture manifest version")
    if not isinstance(entries, list):
        raise ValueError("manifest must contain [[fixtures]] entries")
    result: dict[str, dict[str, Any]] = {}
    for entry in entries:
        if not _obj(entry) or not _nonempty(entry.get("path")):
            raise ValueError("manifest fixture entry requires path")
        path = entry["path"]
        relpath = Path(path)
        if relpath.is_absolute() or ".." in relpath.parts:
            raise ValueError(f"manifest path escapes fixture root: {path}")
        if path in result:
            raise ValueError(f"duplicate manifest path: {path}")
        result[path] = entry
    return result


def _legacy_verify(receipt: dict[str, Any], result: VerificationResult) -> VerificationResult:
    """Conservative migration reader for the immutable v2.0 historical corpus."""
    execution = receipt.get("execution") if _obj(receipt.get("execution")) else {}
    hardware = receipt.get("hardware") if _obj(receipt.get("hardware")) else {}
    test = receipt.get("test") if _obj(receipt.get("test")) else {}
    scope = receipt.get("claim_scope") if _obj(receipt.get("claim_scope")) else {}
    authority = receipt.get("authority") if _obj(receipt.get("authority")) else {}
    observation = receipt.get("observation") if _obj(receipt.get("observation")) else {}
    build = receipt.get("build_identity") if _obj(receipt.get("build_identity")) else {}

    claimed = str(scope.get("claimed_scope", "")).lower()
    avx_claim = "avx512" in claimed or "avx-512" in claimed
    backend = str(execution.get("backend_selected", "")).lower()
    if authority.get("granted") is True or authority.get("jurisdiction_crossed") is True:
        result.add("E_AUTHORITY_CLAIMED", "Legacy receipt asserts authority or crosses jurisdiction")
    if execution.get("fallback_used") is True or (avx_claim and backend == "scalar"):
        result.add("E_FALLBACK_USED", "AVX-512 claim is paired with fallback or scalar execution")
    if avx_claim and hardware.get("cpu_feature_verified") is False:
        result.add("E_HARDWARE_CONTRADICTION", "AVX-512 claim contradicts a failed feature probe")
    if test.get("test_result") == "PASS" and (
        isinstance(test.get("cases_run"), bool)
        or not isinstance(test.get("cases_run"), int)
        or test.get("cases_run", 0) <= 0
    ):
        result.add("E_ZERO_CASE_PASS", "PASS result records zero or invalid executed cases")
    if scope.get("scope_valid") is False:
        result.add("E_SCOPE_CONTRADICTION", "Legacy scope record explicitly marks claim invalid")
    if (observation.get("independent") is False or observation.get("observer_is_subject") is True
            or str(observation.get("method", "")).lower() in {"self_reported", "self-reported"}
            or "code under test" in str(observation.get("observer", "")).lower()):
        result.add("E_OBSERVER_COUPLED", "Observation is explicitly coupled to the subject")
    if observation and isinstance(observation.get("observer"), str):
        observer = observation["observer"].lower()
        if any(token in observer for token in ("implementation itself", "self-report", "producer self")):
            result.add("E_OBSERVER_COUPLED", "Observation is producer self-report")

    # Malformed or conflicting artifact identity is a contradiction; absent
    # compiler/lock/artifact binding is unresolved evidence, not a pass.
    artifact = build.get("artifact_hash")
    observed = receipt.get("observed_artifact_hash")
    if artifact is not None and not (isinstance(artifact, str) and artifact.strip().lower().startswith(("not recorded", "none", "null"))) and not _valid_sha(artifact):
        result.add("E_BUILD_HASH_INVALID", "Legacy artifact hash is not a 64-character SHA-256")
    if isinstance(observed, str) and isinstance(artifact, str) and observed and artifact and artifact != observed:
        result.add("E_BUILD_HASH_MISMATCH", "Declared and observed artifact hashes differ")
    if not receipt.get("evidence_refs"):
        result.add("E_EVIDENCE_NOT_FOUND", "Legacy receipt has no resolvable evidence references", "HOLD")
    if result.disposition != "FAILED":
        missing = []
        for key in ("compiler", "dependency_lock", "artifact_hash"):
            value = build.get(key)
            if not _nonempty(value) or value.strip().lower() in {"not recorded", "none", "null"}:
                missing.append(key)
        if missing:
            result.add("E_BUILD_IDENTITY_INCOMPLETE",
                       "Legacy build identity unresolved: " + ", ".join(missing), "HOLD")
        if not observation or not observation.get("observer") or not observation.get("method"):
            result.add("E_OBSERVATION_INCOMPLETE", "Legacy observation evidence is incomplete", "HOLD")
        if not execution.get("invoked") or not backend:
            result.add("E_EXECUTION_UNRESOLVED", "Legacy execution binding is incomplete", "HOLD")
    legacy_status = {
        "I1": "FAIL" if "E_AUTHORITY_CLAIMED" in result.reason_codes else "NOT_ESTABLISHED",
        "I2": "FAIL" if "E_FALLBACK_USED" in result.reason_codes else "NOT_ESTABLISHED",
        "I3": "FAIL" if any(code in result.reason_codes for code in ("E_BUILD_HASH_INVALID", "E_BUILD_HASH_MISMATCH")) else ("HOLD" if "E_BUILD_IDENTITY_INCOMPLETE" in result.reason_codes else "NOT_ESTABLISHED"),
        "I4": "FAIL" if "E_HARDWARE_CONTRADICTION" in result.reason_codes else "NOT_ESTABLISHED",
        "I5": "FAIL" if "E_FALLBACK_USED" in result.reason_codes else "NOT_ESTABLISHED",
        "I6": "FAIL" if "E_SCOPE_CONTRADICTION" in result.reason_codes else "NOT_ESTABLISHED",
        "I7": "FAIL" if "E_OBSERVER_COUPLED" in result.reason_codes else "NOT_ESTABLISHED",
        "I8": "NOT_ESTABLISHED",
        "I9": "NOT_ESTABLISHED",
    }
    result.invariant_results.update(legacy_status)
    return result



def _verify_algorithm_telemetry_bundle(
    payload: Any,
    fixture_root: Path,
    evidence_origin: Any,
    result: VerificationResult,
    evidence_id: str,
    parent_binding: dict[str, Any] | None,
) -> None:
    """Independently validate a canonical-algo-spec custody bridge reference.

    A14 parent binding: the bridge receipt must declare, in
    subject.parent_binding, the admitting parent receipt's subject_id,
    repository, commit_sha, and execution_id, exactly matching the parent
    identity supplied by the caller. This establishes declared, digest-bound
    consistency between the bundle and its admitting parent receipt only.
    It is NOT producer authenticity and NOT proof that collection actually
    occurred during the claimed execution: an actor who edits the bridge
    receipt and recomputes the digest chain can still create a newly
    matching declaration (residual N13).

    A11 record-schema enforcement: every digest-verified, parsed record is
    validated against the pinned canonical telemetry record schema plus
    the A11 validation profile (see the subset interpreter above) before
    identity joins; a schema-invalid record is a hard FAILED rejection
    (E_ALGORITHM_TELEMETRY_RECORD_SCHEMA), never LIMITED. This establishes
    declared-record schema conformance only. This evidence never satisfies
    hardware probe, disassembly, isolation, authenticity, measurement-truth,
    trust-root, or promotion requirements. HOLD — SOUNDNESS OPEN.
    """
    required = {
        "receipt_path", "receipt_sha256", "manifest_path",
        "manifest_sha256", "evidence_root",
    }
    if not _obj(payload) or set(payload) != required:
        result.add("E_ALGORITHM_TELEMETRY_SCHEMA",
                   f"Telemetry bundle payload fields are invalid: {evidence_id}")
        return
    if not _valid_sha(payload.get("receipt_sha256")) or not _valid_sha(payload.get("manifest_sha256")):
        result.add("E_ALGORITHM_TELEMETRY_SCHEMA",
                   f"Telemetry receipt/manifest digest is invalid: {evidence_id}")
        return
    try:
        receipt_path = _safe_evidence_path(fixture_root, payload["receipt_path"])
        manifest_path = _safe_evidence_path(fixture_root, payload["manifest_path"])
        rel_root = Path(payload["evidence_root"])
        if rel_root.is_absolute() or ".." in rel_root.parts:
            raise ValueError("E_EVIDENCE_PATH_ESCAPE")
        resolved_root = fixture_root.resolve(strict=True)
        evidence_root = (resolved_root / rel_root).resolve(strict=True)
        if (evidence_root != resolved_root and resolved_root not in evidence_root.parents) or not evidence_root.is_dir():
            raise ValueError("E_EVIDENCE_PATH_ESCAPE")
    except FileNotFoundError:
        result.add("E_EVIDENCE_NOT_FOUND",
                   f"Telemetry receipt, manifest, or evidence root is missing: {evidence_id}", "HOLD")
        return
    except ValueError as exc:
        result.add("E_ALGORITHM_TELEMETRY_PATH_ESCAPE",
                   f"Telemetry path rejected for {evidence_id}: {exc}")
        return

    try:
        receipt_raw = receipt_path.read_bytes()
        manifest_raw = manifest_path.read_bytes()
        if hashlib.sha256(receipt_raw).hexdigest() != payload["receipt_sha256"]:
            result.add("E_ALGORITHM_TELEMETRY_DIGEST_MISMATCH",
                       f"Canonical custody receipt digest mismatch: {evidence_id}")
            return
        manifest_digest = hashlib.sha256(manifest_raw).hexdigest()
        if manifest_digest != payload["manifest_sha256"]:
            result.add("E_ALGORITHM_TELEMETRY_DIGEST_MISMATCH",
                       f"Canonical bundle manifest digest mismatch: {evidence_id}")
            return

        def parse(raw: bytes) -> Any:
            _enforce_json_nesting_limit(raw)
            return json.loads(
                raw.decode("utf-8"),
                object_pairs_hook=_reject_duplicate_json_keys,
                parse_constant=_reject_nonfinite_json_constant,
            )

        bridge = parse(receipt_raw)
        manifest = parse(manifest_raw)
    except (OSError, ValueError, RecursionError) as exc:
        result.add("E_ALGORITHM_TELEMETRY_SCHEMA",
                   f"Canonical receipt or manifest is unreadable: {evidence_id}: {exc}")
        return

    receipt_fields = {
        "schema_version", "receipt_id", "receipt_class", "subject",
        "bundle_manifest_sha256", "verifier", "records", "disposition",
        "reason_codes", "origin", "emitted_at", "limitations",
    }
    if not _obj(bridge) or set(bridge) != receipt_fields:
        result.add("E_ALGORITHM_TELEMETRY_SCHEMA",
                   f"Canonical receipt has an unsupported shape: {evidence_id}")
        return
    verifier = bridge.get("verifier")
    implementation = verifier.get("implementation") if _obj(verifier) else None
    if (bridge.get("schema_version") != "1.0"
            or bridge.get("receipt_class") != "EVIDENCE_BUNDLE_CUSTODY"
            or bridge.get("disposition") != "VERIFIED"
            or not _obj(verifier)
            or verifier.get("tool") != "canonical-algo-spec/tools/evidence_bundle.py"
            or verifier.get("result") != "VERIFIED"
            or not _obj(implementation)
            or not _valid_sha(implementation.get("bridge_sha256"))
            or not _valid_sha(implementation.get("bundle_verifier_sha256"))
            or bridge.get("reason_codes") != []
            or bridge.get("bundle_manifest_sha256") != manifest_digest):
        result.add("E_ALGORITHM_TELEMETRY_RECEIPT_INVALID",
                   f"Canonical receipt is not a consistent VERIFIED receipt: {evidence_id}")
        return
    if not _nonempty(bridge.get("receipt_id")) or not _nonempty(bridge.get("emitted_at")):
        result.add("E_ALGORITHM_TELEMETRY_SCHEMA",
                   f"Canonical receipt identity/timestamp is missing: {evidence_id}")
        return

    if (not _obj(manifest)
            or manifest.get("schemaVersion") != "1.0"
            or not _nonempty(manifest.get("bundleId"))
            or not isinstance(manifest.get("evidenceClass"), str)
            or manifest.get("evidenceClass") not in {"REAL_OBSERVED", "SYNTHETIC_FIXTURE", "DECLARED"}
            or not _obj(manifest.get("identity"))
            or not isinstance(manifest.get("records"), list)):
        result.add("E_ALGORITHM_TELEMETRY_SCHEMA",
                   f"Canonical bundle manifest shape is invalid: {evidence_id}")
        return

    subject = bridge.get("subject")
    identity = manifest["identity"]
    required_identity_fields = ("hostId", "canonical", "adapterId", "poolEndpointId")
    if (not all(_nonempty(identity.get(key)) for key in required_identity_fields)
            or not CANONICAL_ALGORITHM_ID.fullmatch(identity.get("canonical", ""))):
        result.add("E_ALGORITHM_TELEMETRY_SCHEMA",
                   f"Canonical bundle identity fields are missing, malformed, or non-string: {evidence_id}")
        return
    expected_origin = (
        "SYNTHETIC_TEST_ONLY"
        if manifest["evidenceClass"] == "SYNTHETIC_FIXTURE"
        else "PRODUCER_REPORTED"
    )
    origin_mismatch = (
        not _obj(subject)
        or subject.get("bundle_id") != manifest["bundleId"]
        or subject.get("evidence_class") != manifest["evidenceClass"]
        or subject.get("host_id") != identity.get("hostId")
        or subject.get("canonical") != identity.get("canonical")
        or subject.get("adapter_id") != identity.get("adapterId")
        or subject.get("pool_endpoint_id") != identity.get("poolEndpointId")
        or bridge.get("origin") != expected_origin
        or evidence_origin != expected_origin
    )
    if origin_mismatch:
        result.add("E_ALGORITHM_TELEMETRY_ORIGIN_ESCALATION",
                   f"Canonical bundle identity/origin mapping is inconsistent: {evidence_id}")

    # Parent binding is an admission invariant, separate from bundle-origin joins.
    # Evaluate both checks before returning so compound attacks expose both codes.
    binding_code = None
    if parent_binding is not None:
        binding = subject.get("parent_binding") if _obj(subject) else None
        if not _obj(subject):
            binding_code = None  # A non-object subject has no location in which binding can be absent.
        elif "parent_binding" not in subject or binding is None:
            binding_code = "E_ALGORITHM_TELEMETRY_PARENT_BINDING_MISSING"
        elif (not _obj(binding)
              or set(binding) != {"subject_id", "repository", "commit_sha", "execution_id"}
              or any(not isinstance(binding.get(key), str) or binding.get(key) == ""
                     for key in ("subject_id", "repository", "commit_sha", "execution_id"))
              or HEX40.fullmatch(binding.get("commit_sha", "")) is None):
            binding_code = "E_ALGORITHM_TELEMETRY_SCHEMA"
        elif any(binding[key] != parent_binding.get(key)
                 for key in ("subject_id", "repository", "commit_sha", "execution_id")):
            binding_code = "E_ALGORITHM_TELEMETRY_PARENT_BINDING_MISMATCH"
    if binding_code:
        result.add(binding_code, f"Canonical receipt parent binding rejected for {evidence_id}")
    if origin_mismatch or binding_code:
        return

    expected_roles = {"HARDWARE_SNAPSHOT", "MINER_BINARY", "POOL_SESSION", "SHARE_WINDOW"}
    manifest_records = manifest["records"]
    bridge_records = bridge.get("records")
    if not isinstance(bridge_records, list) or len(manifest_records) != 4 or len(bridge_records) != 4:
        result.add("E_ALGORITHM_TELEMETRY_ROLES_INVALID",
                   f"Canonical bundle must contain exactly four records: {evidence_id}")
        return
    manifest_by_role: dict[str, dict[str, Any]] = {}
    bridge_by_role: dict[str, dict[str, Any]] = {}
    for item in manifest_records:
        if (not _obj(item) or not isinstance(item.get("role"), str)
                or item.get("role") not in expected_roles or item["role"] in manifest_by_role):
            result.add("E_ALGORITHM_TELEMETRY_ROLES_INVALID",
                       f"Manifest has missing, duplicate, or invalid record roles: {evidence_id}")
            return
        manifest_by_role[item["role"]] = item
    for item in bridge_records:
        if (not _obj(item) or not isinstance(item.get("record_type"), str)
                or item.get("record_type") not in expected_roles or item["record_type"] in bridge_by_role):
            result.add("E_ALGORITHM_TELEMETRY_ROLES_INVALID",
                       f"Receipt has missing, duplicate, or invalid record roles: {evidence_id}")
            return
        bridge_by_role[item["record_type"]] = item
    if set(manifest_by_role) != expected_roles or set(bridge_by_role) != expected_roles:
        result.add("E_ALGORITHM_TELEMETRY_ROLES_INVALID",
                   f"Canonical bundle role set is incomplete: {evidence_id}")
        return

    # Stage 5 (A11 spec section 6): role set / record-binding prerequisites.
    seen_ids: set[str] = set()
    seen_paths: set[str] = set()
    for role in sorted(expected_roles):
        manifest_ref = manifest_by_role[role]
        receipt_ref = bridge_by_role[role]
        record_id = manifest_ref.get("recordId")
        record_path = manifest_ref.get("path")
        digest = manifest_ref.get("sha256")
        if (not _nonempty(record_id) or not _nonempty(record_path) or not _valid_sha(digest)
                or record_id in seen_ids or record_path in seen_paths
                or receipt_ref.get("evidence_id") != record_id
                or receipt_ref.get("path") != record_path
                or receipt_ref.get("sha256") != digest
                or receipt_ref.get("evidence_class") != manifest["evidenceClass"]):
            result.add("E_ALGORITHM_TELEMETRY_RECORD_MISMATCH",
                       f"Manifest/receipt record binding mismatch for {role}: {evidence_id}")
            return
        seen_ids.add(record_id)
        seen_paths.add(record_path)

    # The pinned schema is asserted (raw-byte SHA-256 pin, keyword subset)
    # before any record verdict; a pin/subset failure is a hard error,
    # never a fallback to unchecked admission.
    try:
        record_schema = _load_telemetry_record_schema()
    except (OSError, ValueError, RecursionError) as exc:
        result.add("E_ALGORITHM_TELEMETRY_SCHEMA",
                   f"Pinned telemetry record schema unavailable for {evidence_id}: {exc}")
        return

    # Stage 6: per record, path containment, exact bytes read once, record
    # digest vs manifest, strict decimal-preserving parse of those bytes.
    # A record failing here keeps its existing code, is not a schema
    # failure, and does not reach stage 7; other records still proceed.
    eligible: dict[str, Any] = {}
    for role in sorted(expected_roles):
        manifest_ref = manifest_by_role[role]
        record_path = manifest_ref["path"]
        digest = manifest_ref["sha256"]
        try:
            record_path_resolved = _safe_evidence_path(evidence_root, record_path)
        except (FileNotFoundError, ValueError) as exc:
            result.add("E_ALGORITHM_TELEMETRY_PATH_ESCAPE",
                       f"Telemetry record path rejected for {role}: {exc}")
            continue
        try:
            raw_record = record_path_resolved.read_bytes()
        except OSError as exc:
            result.add("E_ALGORITHM_TELEMETRY_SCHEMA",
                       f"Telemetry record unreadable for {role} in bundle "
                       f"{evidence_id}: {type(exc).__name__}")
            continue
        if hashlib.sha256(raw_record).hexdigest() != digest:
            result.add("E_ALGORITHM_TELEMETRY_DIGEST_MISMATCH",
                       f"Telemetry record bytes mismatch for {role}: {evidence_id}")
            continue
        try:
            _enforce_json_nesting_limit(raw_record)
            record = json.loads(
                raw_record.decode("utf-8"),
                object_pairs_hook=_reject_duplicate_json_keys,
                parse_constant=_reject_nonfinite_json_constant,
                parse_float=Decimal,
                parse_int=_strict_parse_int,
            )
        except (ValueError, RecursionError):
            result.add("E_ALGORITHM_TELEMETRY_SCHEMA",
                       f"Telemetry record JSON is invalid for {role}: {evidence_id}")
            continue
        eligible[role] = record

    # Stage 7: schema validation for every eligible record. All violations
    # in a record are collected in deterministic order, and failures
    # accumulate across records; one reason-code instance per record.
    schema_valid: dict[str, Any] = {}
    for role in sorted(eligible):
        record = eligible[role]
        violations = _telemetry_record_schema_violations(record, record_schema)
        if violations:
            declared_id = record.get("recordId") if _obj(record) else None
            rendered = ", ".join(f"{path} ({kind})" for path, kind in violations)
            result.add(
                "E_ALGORITHM_TELEMETRY_RECORD_SCHEMA",
                f"Telemetry record schema violations for {role} "
                f"recordId={declared_id!r} in bundle {evidence_id}: {rendered}",
            )
        else:
            schema_valid[role] = record

    # Stage 8: record identity joins only for schema-valid records, so a
    # schema-invalid record reports RECORD_SCHEMA and is never compared
    # against malformed fields. Join failures retain RECORD_MISMATCH.
    for role in sorted(schema_valid):
        record = schema_valid[role]
        record_id = manifest_by_role[role]["recordId"]
        record_subject = record.get("subject") if _obj(record) else None
        if (not _obj(record)
                or record.get("recordId") != record_id
                or record.get("recordType") != role
                or record.get("evidenceClass") != manifest["evidenceClass"]
                or not _obj(record_subject)
                or record_subject.get("hostId") != identity.get("hostId")
                or record_subject.get("canonical") != identity.get("canonical")
                or (role != "HARDWARE_SNAPSHOT" and record_subject.get("adapterId") != identity.get("adapterId"))
                or (role in {"POOL_SESSION", "SHARE_WINDOW"}
                    and record_subject.get("poolEndpointId") != identity.get("poolEndpointId"))):
            result.add("E_ALGORITHM_TELEMETRY_RECORD_MISMATCH",
                       f"Telemetry record identity mismatch for {role}: {evidence_id}")
            return

def verify_receipt(
    receipt_path: Path,
    fixture_root: Path,
    manifest: dict[str, Any] | None = None,
) -> VerificationResult:
    result = VerificationResult(receipt_id=receipt_path.stem, disposition="VERIFIED")
    try:
        receipt = _load_json(receipt_path)
    except (OSError, ValueError, RecursionError) as exc:
        # ValueError covers json.JSONDecodeError and UnicodeDecodeError;
        # RecursionError covers adversarially deep JSON. Both must yield a
        # clean FAILED disposition, never an unhandled crash.
        result.add("E_RECEIPT_UNREADABLE", f"Cannot read receipt: {type(exc).__name__}: {exc}")
        return result
    if not _obj(receipt):
        result.add("E_SCHEMA_INVALID_TYPE", "Receipt root must be an object")
        return result

    version = receipt.get("schema_version")
    if version is None:
        result.add("E_SCHEMA_MISSING_FIELD", "receipt.schema_version is required", "HOLD")
        return result
    if version != "2.1":
        if version in {"1.0_legacy_markdown", "1.0_legacy", "2.0", "2.0_aligned", "2.0_closed"}:
            return _legacy_verify(receipt, result)
        result.add("E_SCHEMA_UNSUPPORTED_VERSION", f"Unsupported receipt schema_version: {version!r}")
        return result

    result.receipt_id = str(receipt.get("receipt_id", receipt_path.stem))
    if not _required(receipt, RECEIPT_REQUIRED, "receipt", result):
        return result
    if "authority" in receipt or "authority_granted" in receipt:
        result.add("E_AUTHORITY_CLAIMED", "A custody receipt cannot carry or assert authorization")
        result.invariant_results["I1"] = "FAIL"
    unexpected_receipt_fields = set(receipt) - RECEIPT_REQUIRED
    if unexpected_receipt_fields:
        result.add("E_SCHEMA_INVALID_TYPE", "Unsupported receipt fields: " + ", ".join(sorted(unexpected_receipt_fields)))
    if receipt.get("receipt_class") not in {"GENERAL_EXECUTION", "HARDWARE_SPECIFIC_EXECUTION", "LIMITED_OBSERVATION"}:
        result.add("E_SCHEMA_INVALID_TYPE", "Unsupported receipt_class")
    subject = receipt.get("subject")
    execution = receipt.get("execution")
    claim = receipt.get("claim")
    build = receipt.get("build")
    ok_subject = _required(subject, SUBJECT_REQUIRED, "subject", result)
    ok_exec = _required(execution, EXECUTION_REQUIRED, "execution", result)
    ok_claim = _required(claim, CLAIM_REQUIRED, "claim", result)
    ok_build = _required(build, BUILD_REQUIRED, "build", result)
    if not (ok_subject and ok_exec and ok_claim and ok_build):
        return result

    if not _nonempty(receipt.get("receipt_id")):
        result.add("E_SCHEMA_INVALID_TYPE", "receipt_id must be a non-empty string")
    if not _nonempty(subject.get("subject_id")) or not _nonempty(subject.get("repository")):
        result.add("E_SCHEMA_INVALID_TYPE", "subject_id and repository must be non-empty strings")
    if not isinstance(subject.get("commit_sha"), str) or not HEX40.fullmatch(subject["commit_sha"]):
        result.add("E_SCHEMA_INVALID_TYPE", "subject.commit_sha must be a 40-character lowercase commit SHA")
    if not _nonempty(claim.get("claim_id")) or not _nonempty(claim.get("scope_id")) or not _nonempty(claim.get("description")):
        result.add("E_SCHEMA_INVALID_TYPE", "claim identifiers and description must be non-empty strings")
    if not isinstance(receipt.get("gate_refs"), list) or not receipt.get("gate_refs") or any(not _nonempty(x) for x in receipt.get("gate_refs", [])):
        result.add("E_SCHEMA_MISSING_FIELD", "gate_refs must be a non-empty array of IDs", "HOLD")
    if not _nonempty(receipt.get("lifecycle_ref")):
        result.add("E_SCHEMA_MISSING_FIELD", "lifecycle_ref must be a non-empty evidence ID", "HOLD")
    if not _nonempty(execution.get("execution_id")) or not _nonempty(execution.get("run_id")):
        result.add("E_SCHEMA_INVALID_TYPE", "execution identifiers must be non-empty strings")
    attempt = execution.get("run_attempt")
    if isinstance(attempt, bool) or not isinstance(attempt, int) or attempt < 1:
        result.add("E_SCHEMA_INVALID_TYPE", "run_attempt must be a positive integer, not Boolean")
    for key in ("invoked", "fallback_used"):
        if not isinstance(execution.get(key), bool):
            result.add("E_SCHEMA_INVALID_TYPE", f"execution.{key} must be Boolean")
    for key in ("target_triple", "requested_backend", "executed_backend"):
        if not _nonempty(execution.get(key)):
            result.add("E_SCHEMA_MISSING_FIELD", f"execution.{key} must be non-empty", "HOLD")
    for key in ("compiler", "build_flags"):
        if not _nonempty(build.get(key)):
            result.add("E_SCHEMA_MISSING_FIELD", f"build.{key} must be non-empty", "HOLD")
    features = build.get("cargo_features")
    if not isinstance(features, list) or not features or any(not _nonempty(item) for item in features):
        result.add("E_SCHEMA_INVALID_TYPE", "build.cargo_features must be a non-empty array of strings")
    for key in ("dependency_lock_sha256", "artifact_sha256"):
        if not _valid_sha(build.get(key)):
            result.add("E_SCHEMA_INVALID_TYPE", f"build.{key} must be lowercase SHA-256")
    if result.disposition != "FAILED":
        _verify_content_ref(build.get("artifact_ref"), fixture_root, build.get("artifact_sha256", ""), "build artifact", result)
        _verify_content_ref(build.get("dependency_lock_ref"), fixture_root, build.get("dependency_lock_sha256", ""), "dependency lock", result)
    if result.disposition == "FAILED":
        return result

    if execution.get("invoked") is not True:
        result.add("E_EXECUTION_NOT_INVOKED", "Receipt does not establish invocation")
    if execution.get("fallback_used") is not False:
        result.add("E_FALLBACK_USED", "Fallback is prohibited for the declared execution")
    if execution.get("requested_backend") != execution.get("executed_backend"):
        result.add("E_BACKEND_MISMATCH", "Requested and executed backends differ")
    # A backend that names a hardware ISA implies hardware-specific custody:
    # the producer cannot route a hardware claim through a weaker receipt
    # class to skip probe/disassembly/isolation evidence.
    backend_text = " ".join(
        str(execution.get(key, "")).lower()
        for key in ("requested_backend", "executed_backend")
    )
    if (_uses_hardware_isa(backend_text)
            and receipt.get("receipt_class") != "HARDWARE_SPECIFIC_EXECUTION"):
        result.add("E_RECEIPT_CLASS_MISMATCH",
                   "Hardware ISA backend requires receipt_class HARDWARE_SPECIFIC_EXECUTION", "HOLD")

    refs = receipt.get("evidence_refs")
    if not isinstance(refs, list) or not refs:
        result.add("E_EVIDENCE_NOT_FOUND", "evidence_refs must be a non-empty array", "HOLD")
        refs = []
    resolved: dict[str, dict[str, Any]] = {}
    resolved_paths: set[Path] = set()
    for ref in refs:
        if not _obj(ref) or not _nonempty(ref.get("evidence_id")):
            result.add("E_SCHEMA_INVALID_TYPE", "Each evidence ref needs evidence_id")
            continue
        evidence_id = ref["evidence_id"]
        if evidence_id in resolved:
            result.add("E_SCHEMA_INVALID_TYPE", f"Duplicate evidence_id: {evidence_id}")
            continue
        try:
            evidence_path = _safe_evidence_path(fixture_root, ref.get("path"))
        except FileNotFoundError:
            result.add("E_EVIDENCE_NOT_FOUND", f"Evidence file not found: {ref.get('path')}", "HOLD")
            continue
        except ValueError as exc:
            result.add(str(exc), f"Evidence path rejected: {ref.get('path')}")
            continue
        if evidence_path in resolved_paths:
            result.add("E_IDENTITY_MISMATCH", f"Evidence path is reused by multiple references: {evidence_id}")
            continue
        resolved_paths.add(evidence_path)
        try:
            raw = evidence_path.read_bytes()
        except OSError as exc:
            result.add("E_EVIDENCE_NOT_FOUND",
                       f"Evidence file unreadable: {evidence_id}: {type(exc).__name__}", "HOLD")
            continue
        actual_digest = hashlib.sha256(raw).hexdigest()
        if not _valid_sha(ref.get("sha256")):
            result.add("E_SCHEMA_INVALID_TYPE", f"Evidence ref {evidence_id} has invalid SHA-256")
            continue
        if actual_digest != ref["sha256"]:
            result.add("E_EVIDENCE_DIGEST_MISMATCH", f"Evidence digest mismatch: {evidence_id}")
            continue
        try:
            _enforce_json_nesting_limit(raw)
            evidence = json.loads(
                raw.decode("utf-8"),
                object_pairs_hook=_reject_duplicate_json_keys,
                parse_constant=_reject_nonfinite_json_constant,
            )
        except (ValueError, RecursionError):
            result.add("E_EVIDENCE_INVALID_JSON", f"Evidence is not valid UTF-8 JSON: {evidence_id}")
            continue
        if not _obj(evidence):
            result.add("E_SCHEMA_INVALID_TYPE", f"Evidence root must be an object: {evidence_id}")
            continue
        header = {"evidence_schema_version", "evidence_id", "evidence_type", "origin",
                  "subject_id", "commit_sha", "execution_id", "producer", "observed_at", "payload"}
        if not _required(evidence, header, f"evidence {evidence_id}", result):
            continue
        if evidence.get("evidence_schema_version") != "1.0":
            result.add("E_SCHEMA_UNSUPPORTED_VERSION", f"Unsupported evidence schema version: {evidence_id}")
        if not _nonempty(evidence.get("observed_at")):
            result.add("E_SCHEMA_MISSING_FIELD", f"Evidence observed_at is missing: {evidence_id}", "HOLD")
        else:
            try:
                observed = evidence["observed_at"]
                if observed.endswith("Z"):
                    observed = observed[:-1] + "+00:00"
                observed_time = datetime.fromisoformat(observed)
                if observed_time.tzinfo is None:
                    raise ValueError("timezone required")
            except ValueError:
                result.add("E_SCHEMA_INVALID_TYPE", f"Evidence observed_at must be timezone-aware ISO-8601: {evidence_id}")
        if evidence.get("evidence_id") != evidence_id:
            result.add("E_IDENTITY_MISMATCH", f"Evidence ID mismatch: {evidence_id}")
        if evidence.get("evidence_type") not in EVIDENCE_TYPES:
            result.add("E_EVIDENCE_TYPE_MISMATCH", f"Unsupported evidence type: {evidence_id}")
        if evidence.get("origin") not in ORIGINS:
            result.add("E_SCHEMA_INVALID_TYPE", f"Invalid evidence origin: {evidence_id}")
        if evidence.get("subject_id") != subject.get("subject_id") or evidence.get("commit_sha") != subject.get("commit_sha") or evidence.get("execution_id") != execution.get("execution_id"):
            result.add("E_IDENTITY_MISMATCH", f"Evidence identity is not bound to this receipt: {evidence_id}")
        if not _obj(evidence.get("producer")) or not _nonempty(evidence["producer"].get("identity")) or not _nonempty(evidence["producer"].get("method")):
            result.add("E_SCHEMA_INVALID_TYPE", f"Evidence producer identity/method missing: {evidence_id}")
        if not _obj(evidence.get("payload")):
            result.add("E_SCHEMA_INVALID_TYPE", f"Evidence payload must be an object: {evidence_id}")
        resolved[evidence_id] = evidence

    by_type: dict[str, list[dict[str, Any]]] = {}
    for evidence in resolved.values():
        by_type.setdefault(evidence.get("evidence_type", ""), []).append(evidence)

    # Canonical algorithm telemetry is validated as a bounded bundle reference.
    # It is not a hardware probe, disassembly, independent observation, or authority.
    for telemetry_evidence in by_type.get("ALGORITHM_TELEMETRY_BUNDLE", []):
        try:
            _verify_algorithm_telemetry_bundle(
                telemetry_evidence.get("payload"),
                fixture_root,
                telemetry_evidence.get("origin"),
                result,
                telemetry_evidence.get("evidence_id", "unknown"),
                ({
                    "subject_id": subject.get("subject_id"),
                    "repository": subject.get("repository"),
                    "commit_sha": subject.get("commit_sha"),
                    "execution_id": execution.get("execution_id"),
                } if (_nonempty(subject.get("subject_id"))
                      and _nonempty(subject.get("repository"))
                      and isinstance(subject.get("commit_sha"), str)
                      and HEX40.fullmatch(subject.get("commit_sha", ""))
                      and _nonempty(execution.get("execution_id")))
                   else None),
            )
        except (OSError, ValueError, TypeError, KeyError, RecursionError) as exc:
            result.add("E_ALGORITHM_TELEMETRY_SCHEMA",
                       f"Malformed telemetry bundle reference: {type(exc).__name__}: {exc}")

    def one(kind: str) -> dict[str, Any] | None:
        found = by_type.get(kind, [])
        if not found:
            result.add("E_EVIDENCE_NOT_FOUND", f"Required evidence type missing: {kind}", "HOLD")
            return None
        if len(found) != 1:
            result.add("E_SCHEMA_INVALID_TYPE", f"Expected exactly one {kind} evidence record")
            return None
        return found[0]

    # I1: evidence records cannot grant authority.
    result.invariant_results["I1"] = "FAIL" if "E_AUTHORITY_CLAIMED" in result.reason_codes else "PASS"
    # I2: exact subject and backend binding.
    execution_ev = one("EXECUTION_RECORD")
    if execution_ev:
        ep = execution_ev["payload"]
        for key in ("execution_id", "run_id", "run_attempt", "invoked", "executed_backend"):
            expected_value = execution.get(key)
            actual_value = ep.get(key)
            if key == "run_attempt" and (isinstance(actual_value, bool) or not isinstance(actual_value, int)):
                result.add("E_EXECUTION_MISMATCH", "Execution evidence run_attempt must be an integer, not Boolean")
            elif key == "invoked" and not isinstance(actual_value, bool):
                result.add("E_EXECUTION_MISMATCH", "Execution evidence invoked must be Boolean")
            elif actual_value != expected_value:
                result.add("E_EXECUTION_MISMATCH", f"Execution evidence does not match execution.{key}")
    target = one("TARGET_BINDING")
    if target:
        p = target["payload"]
        if (not _nonempty(p.get("claimed_symbol")) or not _nonempty(p.get("executed_symbol"))
                or p.get("claimed_symbol") != p.get("executed_symbol")
                or p.get("requested_backend") != execution.get("requested_backend")
                or p.get("executed_backend") != execution.get("executed_backend")):
            result.add("E_TARGET_MISMATCH", "Target binding symbol/backend mismatch")
    result.invariant_results["I2"] = "FAIL" if any(code in result.reason_codes for code in ("E_TARGET_MISMATCH", "E_EXECUTION_MISMATCH")) else ("HOLD" if target is None or execution_ev is None else "PASS")
    # I3: build identity evidence must bind exact digest and build inputs.
    build_ev = one("BUILD_IDENTITY")
    if build_ev:
        p = build_ev["payload"]
        if (p.get("artifact_sha256") != build.get("artifact_sha256")
                or p.get("dependency_lock_sha256") != build.get("dependency_lock_sha256")
                or p.get("compiler") != build.get("compiler")
                or p.get("cargo_features") != build.get("cargo_features")
                or p.get("build_flags") != build.get("build_flags")):
            result.add("E_BUILD_IDENTITY_MISMATCH", "Build evidence does not match receipt build identity")
    result.invariant_results["I3"] = "FAIL" if "E_BUILD_IDENTITY_MISMATCH" in result.reason_codes else ("HOLD" if build_ev is None else "PASS")
    # I4: hardware feature probe must be explicit and successful.
    hw = one("HARDWARE_PROBE") if receipt.get("receipt_class") == "HARDWARE_SPECIFIC_EXECUTION" else None
    if hw:
        p = hw["payload"]
        required = p.get("required_features")
        present = p.get("present_features")
        if (not isinstance(required, list) or not required or any(not _nonempty(x) for x in required)
                or not isinstance(present, list) or any(not _nonempty(x) for x in present)):
            result.add("E_HARDWARE_UNPROVEN", "Required hardware feature evidence is incomplete", "HOLD")
        elif p.get("probe_passed") is False or not set(required).issubset(set(present)):
            result.add("E_HARDWARE_CONTRADICTION", "Hardware probe contradicts the required feature claim")
        elif p.get("probe_passed") is not True:
            result.add("E_HARDWARE_UNPROVEN", "Hardware probe result is not an explicit Boolean true", "HOLD")
        elif "avx512" in str(execution.get("requested_backend", "")).lower() and "avx512f" not in set(required):
            result.add("E_HARDWARE_UNPROVEN", "AVX-512 execution does not declare the AVX512F feature requirement", "HOLD")
    result.invariant_results["I4"] = ("FAIL" if "E_HARDWARE_CONTRADICTION" in result.reason_codes else "HOLD" if ("E_RECEIPT_CLASS_MISMATCH" in result.reason_codes or (receipt.get("receipt_class") == "HARDWARE_SPECIFIC_EXECUTION" and (hw is None or "E_HARDWARE_UNPROVEN" in result.reason_codes))) else "PASS")
    # I5: explicit fallback prohibition.
    result.invariant_results["I5"] = "FAIL" if execution.get("fallback_used") is not False or execution.get("requested_backend") != execution.get("executed_backend") else "PASS"
    # I6: scope evidence must bind the claim and scope identifiers.
    scope_ev = one("SCOPE_RESULT")
    if scope_ev:
        p = scope_ev["payload"]
        cases = p.get("cases_run")
        if (p.get("claim_id") != claim.get("claim_id") or p.get("scope_id") != claim.get("scope_id")
                or isinstance(cases, bool) or not isinstance(cases, int) or cases <= 0
                or isinstance(p.get("cases_passed"), bool) or not isinstance(p.get("cases_passed"), int)
                or p.get("cases_passed") != cases or p.get("result") != "PASS"):
            result.add("E_SCOPE_CONTRADICTION", "Scope result does not establish the declared non-empty claim")
    result.invariant_results["I6"] = "FAIL" if "E_SCOPE_CONTRADICTION" in result.reason_codes else ("HOLD" if scope_ev is None else "PASS")
    # I7: all three independent observations are mandatory for hardware-specific claims.
    if receipt.get("receipt_class") == "HARDWARE_SPECIFIC_EXECUTION":
        for kind in sorted(HARDWARE_TYPES):
            ev = one(kind)
            if ev and ev.get("origin") != "INDEPENDENTLY_OBSERVED":
                result.add("E_OBSERVATION_INCOMPLETE", f"{kind} is not independently observed", "HOLD")
            if ev and kind == "DISASSEMBLY":
                target_payload = target["payload"] if target else {}
                if (ev["payload"].get("symbol") != target_payload.get("executed_symbol")
                        or not _nonempty(ev["payload"].get("instruction_evidence"))):
                    result.add("E_TARGET_MISMATCH", "Disassembly does not identify the bound executed symbol and instruction evidence")
            if ev and kind == "HARNESS_ISOLATION" and (ev["payload"].get("isolated") is not True or not _nonempty(ev["payload"].get("harness_id"))):
                result.add("E_OBSERVATION_INCOMPLETE", "Harness isolation is not established", "HOLD")
    result.invariant_results["I7"] = "HOLD" if ("E_RECEIPT_CLASS_MISMATCH" in result.reason_codes or (receipt.get("receipt_class") == "HARDWARE_SPECIFIC_EXECUTION" and (any(not by_type.get(k) for k in HARDWARE_TYPES) or "E_OBSERVATION_INCOMPLETE" in result.reason_codes))) else "PASS"
    # I8: gate chain must be complete and strictly ordered.
    gates = receipt.get("gate_refs")
    if not isinstance(gates, list) or not gates:
        result.add("E_GATE_PREDECESSOR_MISSING", "gate_refs must provide an ordered gate chain", "HOLD")
    else:
        records = []
        for gate_id in gates:
            matches = [e for e in by_type.get("GATE_RECORD", []) if e.get("evidence_id") == gate_id]
            if len(matches) != 1:
                result.add("E_GATE_PREDECESSOR_MISSING", f"Gate record unresolved: {gate_id}", "HOLD")
                continue
            records.append(matches[0]["payload"])
        for index, record in enumerate(records):
            if (isinstance(record.get("sequence"), bool) or record.get("sequence") != index + 1
                    or (index == 0 and record.get("predecessor_id") is not None)
                    or (index and record.get("predecessor_id") != records[index - 1].get("gate_id"))):
                result.add("E_GATE_ORDER_INVALID", "Gate predecessor chain is not contiguous")
    result.invariant_results["I8"] = "FAIL" if "E_GATE_ORDER_INVALID" in result.reason_codes else ("HOLD" if "E_GATE_PREDECESSOR_MISSING" in result.reason_codes else "PASS")
    # I9: lifecycle must contain attributable, append-only transitions.
    lifecycle = one("LIFECYCLE_HISTORY")
    if lifecycle and receipt.get("lifecycle_ref") != lifecycle.get("evidence_id"):
        result.add("E_LIFECYCLE_INVALID", "lifecycle_ref does not identify the supplied lifecycle history")
    if lifecycle:
        events = lifecycle["payload"].get("events")
        if not isinstance(events, list) or not events:
            result.add("E_LIFECYCLE_INVALID", "Lifecycle history has no events")
        else:
            previous = None
            previous_event_id = None
            previous_time = None
            seen_event_ids = set()
            for index, event in enumerate(events):
                required_event = ("from", "to", "actor", "timestamp", "event_id")
                if not _obj(event) or not all(_nonempty(event.get(k)) for k in required_event):
                    result.add("E_LIFECYCLE_INVALID", "Lifecycle event missing attributable transition fields")
                    break
                sequence = event.get("sequence")
                if isinstance(sequence, bool) or sequence != index + 1 or event.get("previous_event_id") != previous_event_id:
                    result.add("E_LIFECYCLE_INVALID", "Lifecycle sequence or predecessor chain is invalid")
                    break
                try:
                    stamp = event["timestamp"]
                    if stamp.endswith("Z"):
                        stamp = stamp[:-1] + "+00:00"
                    event_time = datetime.fromisoformat(stamp)
                    if event_time.tzinfo is None or (previous_time is not None and event_time < previous_time):
                        raise ValueError("invalid lifecycle timestamp ordering")
                except ValueError:
                    result.add("E_LIFECYCLE_INVALID", "Lifecycle timestamps must be timezone-aware and nondecreasing")
                    break
                if previous is not None and event.get("from") != previous:
                    result.add("E_LIFECYCLE_INVALID", "Lifecycle transition chain is discontinuous")
                    break
                if event["event_id"] in seen_event_ids:
                    result.add("E_LIFECYCLE_INVALID", "Lifecycle event IDs are not unique")
                    break
                seen_event_ids.add(event["event_id"])
                previous = event["to"]
                previous_event_id = event["event_id"]
                previous_time = event_time
    result.invariant_results["I9"] = "FAIL" if "E_LIFECYCLE_INVALID" in result.reason_codes else ("HOLD" if lifecycle is None else "PASS")

    # A digest is not authenticity. The present schema has no verifiable
    # signature/trust-root contract, so complete records remain LIMITED.
    if result.disposition not in {"FAILED", "HOLD"}:
        result.disposition = "LIMITED"
        result.add("W_AUTHENTICITY_UNVERIFIED",
                   "Byte integrity and internal consistency do not authenticate evidence origin",
                   "LIMITED")
    return result


def load_manifest(path: Path) -> dict[str, Any]:
    with path.open("rb") as stream:
        return tomllib.load(stream)


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--manifest", type=Path, default=Path(__file__).with_name("receipt-fixtures.toml"))
    parser.add_argument("--fixture-root", type=Path, default=Path(__file__).parent)
    args = parser.parse_args()
    try:
        manifest = load_manifest(args.manifest)
        entries = _manifest_entries(manifest)
    except (OSError, tomllib.TOMLDecodeError, ValueError) as exc:
        print(f"MANIFEST ERROR: {exc}")
        return 2
    failed = 0
    print("Custody receipt verification (manifest-driven)")
    for rel, entry in sorted(entries.items()):
        path = args.fixture_root / rel
        if not path.is_file():
            print(f"[ERROR] {rel}: manifest file missing")
            failed += 1
            continue
        try:
            actual_file_sha = hashlib.sha256(path.read_bytes()).hexdigest()
        except OSError as exc:
            print(f"[ERROR] {rel}: manifest file unreadable: {type(exc).__name__}")
            failed += 1
            continue
        if actual_file_sha != entry.get("sha256"):
            print(f"[ERR] {rel}: manifest SHA-256 mismatch")
            failed += 1
            continue
        result = verify_receipt(path, args.fixture_root, manifest)
        expected = entry.get("expected_disposition")
        expected_codes = set(entry.get("expected_reason_codes", []))
        actual_codes = set(result.reason_codes)
        ok = result.disposition == expected and expected_codes == actual_codes
        print(f"[{'OK' if ok else 'ERR'}] {rel}: {result.disposition}; reasons={','.join(result.reason_codes) or 'none'}")
        if not ok:
            failed += 1
            print(f"       expected {expected} with {sorted(expected_codes)}")
    print(f"Summary: {len(entries)-failed}/{len(entries)} manifest entries matched; {failed} failed")
    return 0 if failed == 0 else 1


if __name__ == "__main__":
    raise SystemExit(main())
