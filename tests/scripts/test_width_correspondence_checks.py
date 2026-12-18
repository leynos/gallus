"""Unit tests for the width correspondence loading and comparison checks."""

from __future__ import annotations

import copy
import json
import time
from pathlib import Path

import pytest

from width_correspondence_checks import (
    apply_perturbation,
    check_geometry,
    check_identities,
    check_object,
    check_readiness,
    check_verdict,
    check_viewports,
    compare,
    load_reference,
    reference_rows,
    require_baseline_agreement,
    require_browser,
    require_contract,
    require_fixture_hashes,
    require_fresh,
    require_generated_at,
    require_geometry_mismatch,
    require_negative_control,
    require_runs,
)
from width_correspondence_config import (
    CHROME_VERSION,
    MAX_REFERENCE_AGE_SECONDS,
    SOURCE,
    fixture_hashes,
    sha256,
)

READY_SELECTOR = "[data-test-ready]"


def response_for(variant: str) -> dict[str, object]:
    """Builds a reference response matching the Python row for a variant."""
    passed = variant == "control"
    rect = {"left": 0, "top": 0, "width": 720, "height": 100}
    return {
        "verdict": {"kind": "passed" if passed else "failed"},
        "readiness": {"observed": True, "selector": READY_SELECTOR},
        "object": {
            "selection_count": 1,
            "present": True,
            "displayed": True,
            "galen_rect": rect,
            "raw_rect": {"width": 720.0},
        },
        "requested_viewport": {"width": 1280, "height": 800, "dpr": 1.0},
        "observed_viewport": {"width": 1280, "height": 800, "dpr": 1.0},
    }


def python_row(variant: str) -> dict[str, object]:
    """Builds a Python measurement row for a variant."""
    passed = variant == "control"
    return {
        "variant": variant,
        "session": f"session-{variant}",
        "reader_pid": 200,
        "status": "passed" if passed else "failed",
        "present": True,
        "displayed": True,
        "ready_selector": READY_SELECTOR,
        "selection_count": 1,
        "rect": {"left": 0, "top": 0, "width": 720, "height": 100},
        "raw_width": 720.0,
        "measured_pixels": 720,
        "requested_viewport": {"width": 1280, "height": 800, "dpr": 1.0},
        "observed_viewport": {"width": 1280, "height": 800, "dpr": 1.0},
    }


def valid_evidence() -> dict[str, object]:
    """Builds reference evidence that passes every loader check."""
    return {
        "generated_at": int(time.time()),
        "contract_sha256": sha256(SOURCE),
        "fixtures": [
            {"name": name, "sha256": digest}
            for name, digest in fixture_hashes().items()
        ],
        "chrome_version": CHROME_VERSION,
        "runs": [
            {"fixture": "control", "pid": 100, "response": response_for("control")},
            {"fixture": "seeded", "pid": 101, "response": response_for("seeded")},
        ],
    }


def valid_rows() -> list[dict[str, object]]:
    """Builds Python rows matching :func:`valid_evidence`."""
    return [python_row("control"), python_row("seeded")]


def test_load_reference_accepts_fresh_matching_evidence(tmp_path: Path) -> None:
    path = tmp_path / "reference.json"
    evidence = valid_evidence()
    path.write_text(json.dumps(evidence), encoding="utf-8")
    assert load_reference(path) == evidence


@pytest.mark.parametrize("value", [None, "123", 1.5])
def test_require_generated_at_rejects_non_integers(value: object) -> None:
    evidence = valid_evidence()
    evidence["generated_at"] = value
    with pytest.raises(SystemExit):
        require_generated_at(evidence)


def test_require_generated_at_returns_the_integer() -> None:
    assert require_generated_at({"generated_at": 42}) == 42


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
    assert isinstance(fixtures, list)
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
    assert set(rows) == {"control", "seeded"}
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
    assert set(reference_rows(extra)) == {"control", "seeded"}


def test_check_identities_accepts_unique_distinct_identities() -> None:
    mismatches, sessions, pids = check_identities(valid_evidence(), valid_rows())
    assert mismatches == []
    assert sessions == ["session-control", "session-seeded"]
    assert pids == [100, 101]


def test_check_identities_reports_duplicates_and_overlap() -> None:
    evidence = valid_evidence()
    rows = valid_rows()
    rows[1]["session"] = rows[0]["session"]
    rows[1]["reader_pid"] = 300
    evidence["runs"][1]["pid"] = 100  # type: ignore[index]
    mismatches, _, _ = check_identities(evidence, rows)
    joined = "\n".join(mismatches)
    assert "Python sessions repeat" in joined
    assert "reference pids repeat" in joined
    assert "more than one process" in joined


def test_check_identities_reports_reader_pid_overlap() -> None:
    evidence = valid_evidence()
    rows = valid_rows()
    rows[0]["reader_pid"] = 100
    mismatches, _, _ = check_identities(evidence, rows)
    assert any("reader pid is also a reference probe pid" in item for item in mismatches)


def test_check_readiness_accepts_matching_evidence() -> None:
    row = python_row("control")
    assert check_readiness(row, response_for("control"), "control") == []


def test_check_readiness_reports_each_mismatch() -> None:
    row = python_row("control")
    response = response_for("control")
    row["status"] = "error"
    row["present"] = False
    row["ready_selector"] = "#other"
    response["readiness"] = {"observed": False, "selector": READY_SELECTOR}
    response["object"]["present"] = False
    mismatches = check_readiness(row, response, "control")
    assert len(mismatches) == 5
    assert all("control" in item for item in mismatches)


def test_check_verdict_detects_a_disagreement() -> None:
    row = python_row("seeded")
    response = response_for("seeded")
    assert check_verdict(row, response, "seeded") == []
    row["status"] = "passed"
    assert check_verdict(row, response, "seeded")


def test_check_object_reports_each_differing_field() -> None:
    row = python_row("control")
    obj = response_for("control")["object"]
    assert check_object(row, obj, "control") == []
    row["selection_count"] = 2
    row["present"] = False
    row["displayed"] = False
    mismatches = check_object(row, obj, "control")
    assert len(mismatches) == 3


def test_check_geometry_accepts_matching_and_reports_mismatches() -> None:
    row = python_row("control")
    obj = response_for("control")["object"]
    assert check_geometry(row, obj, "control") == []
    row["rect"] = None
    row["raw_width"] = 721.0
    row["measured_pixels"] = 0
    mismatches = check_geometry(row, obj, "control")
    assert len(mismatches) == 6
    assert any("raw width" in item for item in mismatches)
    assert any("measured pixels" in item for item in mismatches)


def test_check_viewports_accepts_matching_and_reports_mismatches() -> None:
    row = python_row("control")
    response = response_for("control")
    assert check_viewports(row, response, "control") == []
    row["requested_viewport"] = {"width": 1, "height": 1, "dpr": 1.0}
    row["observed_viewport"] = {"width": 1, "height": 1, "dpr": 2.0}
    mismatches = check_viewports(row, response, "control")
    assert len(mismatches) == 4


def test_compare_returns_a_clean_summary_when_rows_agree() -> None:
    mismatches, summary = compare(valid_evidence(), valid_rows())
    assert mismatches == []
    assert summary["sessions"] == ["session-control", "session-seeded"]
    assert summary["pids"] == [100, 101]
    assert summary["mismatches"] == []


def test_compare_reports_a_perturbed_geometry_difference() -> None:
    rows = valid_rows()
    rows[1]["raw_width"] = 721.0
    mismatches, summary = compare(valid_evidence(), rows)
    assert any("seeded" in item and "raw width" in item for item in mismatches)
    assert summary["mismatches"] == mismatches


def test_require_negative_control_requires_a_perturbation_width() -> None:
    require_negative_control(True, 721)
    require_negative_control(False, None)
    with pytest.raises(SystemExit):
        require_negative_control(True, None)


def test_require_baseline_agreement_rejects_unperturbed_differences() -> None:
    require_baseline_agreement(valid_evidence(), valid_rows())
    rows = valid_rows()
    rows[0]["displayed"] = False
    with pytest.raises(SystemExit):
        require_baseline_agreement(valid_evidence(), rows)


def test_apply_perturbation_changes_only_the_seeded_width() -> None:
    rows = valid_rows()
    assert apply_perturbation(rows, None) is None
    assert apply_perturbation(rows, 721) == 720
    rect = rows[1]["rect"]
    assert isinstance(rect, dict)
    assert rect["width"] == 721
    assert rows[1]["raw_width"] == 721.0
    assert rows[0] == python_row("control")
    with pytest.raises(SystemExit):
        apply_perturbation(valid_rows(), 720)


def test_require_geometry_mismatch_accepts_only_the_expected_mismatches() -> None:
    rows = valid_rows()
    reference_width = apply_perturbation(rows, 721)
    assert isinstance(reference_width, (int, float))
    mismatches, _ = compare(valid_evidence(), rows)
    require_geometry_mismatch(mismatches, 721, reference_width)


def test_require_geometry_mismatch_rejects_extra_or_missing_mismatches() -> None:
    rows = valid_rows()
    reference_width = apply_perturbation(rows, 721)
    assert isinstance(reference_width, (int, float))
    mismatches, _ = compare(valid_evidence(), rows)
    with pytest.raises(SystemExit):
        require_geometry_mismatch(
            [*mismatches, "control verdict differs"], 721, reference_width
        )
    with pytest.raises(SystemExit):
        require_geometry_mismatch(mismatches[:1], 721, reference_width)
    with pytest.raises(SystemExit):
        require_geometry_mismatch([], 720, 720)
