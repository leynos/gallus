"""Unit tests for loading and validating reference correspondence evidence."""

from __future__ import annotations

import copy
import json
import time
from pathlib import Path

import pytest

from width_correspondence_checks import (
    load_reference,
    reference_rows,
    require_browser,
    require_contract,
    require_fixture_hashes,
    require_fresh,
    require_generated_at,
    require_runs,
)
from width_correspondence_config import MAX_REFERENCE_AGE_SECONDS
from width_correspondence_test_support import valid_evidence


def test_load_reference_accepts_fresh_matching_evidence(tmp_path: Path) -> None:
    path = tmp_path / "reference.json"
    evidence = valid_evidence()
    path.write_text(json.dumps(evidence), encoding="utf-8")
    assert load_reference(path) == evidence, (
        "fresh matching reference evidence must load unchanged"
    )


def test_load_reference_reports_missing_evidence_with_recovery_guidance(
    tmp_path: Path,
) -> None:
    path = tmp_path / "missing.json"
    with pytest.raises(SystemExit) as raised:
        load_reference(path)
    message = str(raised.value)
    assert "make width-reference" in message, (
        f"the missing-evidence error must name the recovery target: {message!r}"
    )
    assert str(path) in message, (
        f"the missing-evidence error must name the unreadable path: {message!r}"
    )


def test_load_reference_reports_truncated_json_with_recovery_guidance(
    tmp_path: Path,
) -> None:
    path = tmp_path / "truncated.json"
    path.write_text('{"generated_at": ', encoding="utf-8")
    with pytest.raises(SystemExit) as raised:
        load_reference(path)
    message = str(raised.value)
    assert "make width-reference" in message, (
        f"the malformed-evidence error must name the recovery target: {message!r}"
    )
    assert str(path) in message, (
        f"the malformed-evidence error must name the malformed path: {message!r}"
    )
    assert "not valid JSON" in message, (
        f"the truncated-evidence error must name the JSON failure: {message!r}"
    )


@pytest.mark.parametrize("payload", ["[]", "null", "42"])
def test_load_reference_rejects_non_object_json_with_recovery_guidance(
    tmp_path: Path, payload: str
) -> None:
    path = tmp_path / "non-object.json"
    path.write_text(payload, encoding="utf-8")
    with pytest.raises(SystemExit) as raised:
        load_reference(path)
    message = str(raised.value)
    assert "make width-reference" in message, (
        f"the non-object error must name the recovery target: {message!r}"
    )
    assert str(path) in message, (
        f"the non-object error must name the evidence path: {message!r}"
    )
    assert "not a JSON object" in message, (
        f"the non-object error must explain the expected shape: {message!r}"
    )


def test_load_reference_reports_invalid_utf8_with_recovery_guidance(
    tmp_path: Path,
) -> None:
    path = tmp_path / "invalid-utf8.json"
    path.write_bytes(b'{"generated_at": "\xff"}')
    with pytest.raises(SystemExit) as raised:
        load_reference(path)
    message = str(raised.value)
    assert "make width-reference" in message, (
        f"the decoding-error message must name the recovery target: {message!r}"
    )
    assert str(path) in message, (
        f"the decoding-error message must name the unreadable path: {message!r}"
    )
    assert "cannot read the reference evidence" in message, (
        f"the invalid-UTF-8 error must name the read failure: {message!r}"
    )


@pytest.mark.parametrize("value", [None, "123", 1.5])
def test_require_generated_at_rejects_non_integers(value: object) -> None:
    evidence = valid_evidence()
    evidence["generated_at"] = value
    with pytest.raises(SystemExit):
        require_generated_at(evidence)


def test_require_generated_at_returns_the_integer() -> None:
    assert require_generated_at({"generated_at": 42}) == 42, (
        "the recorded generation timestamp must be returned"
    )


def test_require_fresh_accepts_now_and_rejects_stale_and_future() -> None:
    now = int(time.time())
    require_fresh(now)
    with pytest.raises(SystemExit):
        require_fresh(now - MAX_REFERENCE_AGE_SECONDS - 1)
    with pytest.raises(SystemExit):
        require_fresh(now + 60)


def test_require_contract_rejects_a_different_source_hash() -> None:
    evidence = valid_evidence()
    require_contract(evidence)
    evidence["contract_sha256"] = "0" * 64
    with pytest.raises(SystemExit):
        require_contract(evidence)


def test_require_fixture_hashes_rejects_changed_fixture_bytes() -> None:
    evidence = valid_evidence()
    require_fixture_hashes(evidence)
    fixtures = evidence["fixtures"]
    assert isinstance(fixtures, list), (
        f"valid evidence must carry a fixture list, got {fixtures!r}"
    )
    fixtures[0]["sha256"] = "0" * 64
    with pytest.raises(SystemExit):
        require_fixture_hashes(evidence)


def test_require_browser_rejects_a_different_release() -> None:
    evidence = valid_evidence()
    require_browser(evidence)
    evidence["chrome_version"] = "0.0.0.0"
    with pytest.raises(SystemExit):
        require_browser(evidence)


def test_require_runs_rejects_an_empty_list() -> None:
    with pytest.raises(SystemExit):
        require_runs({"runs": []})


def test_reference_rows_rejects_missing_and_duplicate_variants() -> None:
    evidence = valid_evidence()
    rows = reference_rows(evidence)
    assert set(rows) == {"control", "seeded"}, (
        f"reference rows must cover both variants, got {sorted(rows)!r}"
    )
    missing = copy.deepcopy(evidence)
    missing["runs"] = [missing["runs"][0]]  # type: ignore[index]
    with pytest.raises(SystemExit):
        reference_rows(missing)
    duplicate = copy.deepcopy(evidence)
    duplicate["runs"].append(copy.deepcopy(duplicate["runs"][0]))  # type: ignore[union-attr,index]
    with pytest.raises(SystemExit):
        reference_rows(duplicate)
    extra = copy.deepcopy(evidence)
    extra["runs"].append({"fixture": "sentinel", "pid": 102})  # type: ignore[union-attr]
    assert set(reference_rows(extra)) == {"control", "seeded"}, (
        "an extra reference fixture must not displace the required variants"
    )
