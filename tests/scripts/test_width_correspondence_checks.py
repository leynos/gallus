"""Unit tests for the width correspondence comparison checks."""

from __future__ import annotations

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
    require_baseline_agreement,
    require_geometry_mismatch,
    require_negative_control,
)
from width_correspondence_test_support import (
    python_row,
    response_for,
    valid_evidence,
    valid_rows,
)


def test_check_identities_accepts_unique_distinct_identities() -> None:
    mismatches, sessions, pids = check_identities(valid_evidence(), valid_rows())
    assert mismatches == [], f"unique distinct identities must agree, got {mismatches!r}"
    assert sessions == ["session-control", "session-seeded"], (
        f"the session identities must be retained in row order, got {sessions!r}"
    )
    assert pids == [100, 101], (
        f"the reference pids must be retained in run order, got {pids!r}"
    )


def test_check_identities_reports_duplicates_and_overlap() -> None:
    evidence = valid_evidence()
    rows = valid_rows()
    rows[1]["session"] = rows[0]["session"]
    rows[1]["reader_pid"] = 300
    evidence["runs"][1]["pid"] = 100  # type: ignore[index]
    mismatches, _, _ = check_identities(evidence, rows)
    joined = "\n".join(mismatches)
    assert "Python sessions repeat" in joined, (
        f"duplicate Python sessions must be reported: {joined!r}"
    )
    assert "reference pids repeat" in joined, (
        f"duplicate reference pids must be reported: {joined!r}"
    )
    assert "more than one process" in joined, (
        f"one process owning several identities must be reported: {joined!r}"
    )


def test_check_identities_reports_reader_pid_overlap() -> None:
    evidence = valid_evidence()
    rows = valid_rows()
    rows[0]["reader_pid"] = 100
    mismatches, _, _ = check_identities(evidence, rows)
    assert any("reader pid is also a reference probe pid" in item for item in mismatches), (
        f"the reader/reference pid overlap must be reported, got {mismatches!r}"
    )


def test_check_readiness_accepts_matching_evidence() -> None:
    row = python_row("control")
    mismatches = check_readiness(row, response_for("control"), "control")
    assert mismatches == [], (
        f"matching readiness evidence must produce no mismatch, got {mismatches!r}"
    )


def test_check_readiness_reports_each_mismatch() -> None:
    row = python_row("control")
    response = response_for("control")
    row["status"] = "error"
    row["present"] = False
    row["ready_selector"] = "#other"
    response["readiness"] = {"observed": False, "selector": "[data-test-ready]"}
    response["object"]["present"] = False
    mismatches = check_readiness(row, response, "control")
    assert len(mismatches) == 5, (
        f"every readiness discrepancy must be reported, got {mismatches!r}"
    )
    assert all("control" in item for item in mismatches), (
        f"each readiness mismatch must name the variant, got {mismatches!r}"
    )


def test_check_verdict_detects_a_disagreement() -> None:
    row = python_row("seeded")
    response = response_for("seeded")
    mismatches = check_verdict(row, response, "seeded")
    assert mismatches == [], (
        f"matching seeded verdicts must agree, got {mismatches!r}"
    )
    row["status"] = "passed"
    assert check_verdict(row, response, "seeded"), (
        "a passed Python verdict must disagree with a failed reference verdict"
    )


def test_check_object_reports_each_differing_field() -> None:
    row = python_row("control")
    obj = response_for("control")["object"]
    mismatches = check_object(row, obj, "control")
    assert mismatches == [], (
        f"matching object fields must produce no mismatch, got {mismatches!r}"
    )
    row["selection_count"] = 2
    row["present"] = False
    row["displayed"] = False
    mismatches = check_object(row, obj, "control")
    assert len(mismatches) == 3, (
        f"each differing object field must be reported, got {mismatches!r}"
    )


def test_check_geometry_accepts_matching_and_reports_mismatches() -> None:
    row = python_row("control")
    obj = response_for("control")["object"]
    mismatches = check_geometry(row, obj, "control")
    assert mismatches == [], (
        f"matching geometry must produce no mismatch, got {mismatches!r}"
    )
    row["rect"] = None
    row["raw_width"] = 721.0
    row["measured_pixels"] = 0
    mismatches = check_geometry(row, obj, "control")
    assert len(mismatches) == 6, (
        f"every geometry discrepancy must be reported, got {mismatches!r}"
    )
    assert any("raw width" in item for item in mismatches), (
        f"the raw width mismatch must be reported, got {mismatches!r}"
    )
    assert any("measured pixels" in item for item in mismatches), (
        f"the measured-pixel mismatch must be reported, got {mismatches!r}"
    )


def test_check_viewports_accepts_matching_and_reports_mismatches() -> None:
    row = python_row("control")
    response = response_for("control")
    mismatches = check_viewports(row, response, "control")
    assert mismatches == [], (
        f"matching viewports must produce no mismatch, got {mismatches!r}"
    )
    row["requested_viewport"] = {"width": 1, "height": 1, "dpr": 1.0}
    row["observed_viewport"] = {"width": 1, "height": 1, "dpr": 2.0}
    mismatches = check_viewports(row, response, "control")
    assert len(mismatches) == 4, (
        f"every viewport discrepancy must be reported, got {mismatches!r}"
    )


def test_compare_returns_a_clean_summary_when_rows_agree() -> None:
    mismatches, summary = compare(valid_evidence(), valid_rows())
    assert mismatches == [], f"agreeing rows must report no mismatch: {mismatches!r}"
    assert summary["sessions"] == ["session-control", "session-seeded"], (
        f"the summary must retain sessions, got {summary['sessions']!r}"
    )
    assert summary["pids"] == [100, 101], (
        f"the summary must retain reference pids, got {summary['pids']!r}"
    )
    assert summary["mismatches"] == [], (
        f"the clean summary must contain no mismatches, got {summary['mismatches']!r}"
    )


def test_compare_reports_a_perturbed_geometry_difference() -> None:
    rows = valid_rows()
    rows[1]["raw_width"] = 721.0
    mismatches, summary = compare(valid_evidence(), rows)
    assert any("seeded" in item and "raw width" in item for item in mismatches), (
        f"the seeded raw-width perturbation must be reported, got {mismatches!r}"
    )
    assert summary["mismatches"] == mismatches, (
        f"the summary must reproduce the reported mismatches, got {summary['mismatches']!r}"
    )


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
    assert apply_perturbation(rows, None) is None, (
        "no perturbation width must leave the rows unchanged"
    )
    assert apply_perturbation(rows, 721) == 720, (
        "the perturbation must return the previous seeded width"
    )
    rect = rows[1]["rect"]
    assert isinstance(rect, dict), (
        f"the seeded row must retain a rectangle mapping, got {rect!r}"
    )
    assert rect["width"] == 721, (
        f"the seeded rectangle width must be perturbed, got {rect['width']!r}"
    )
    assert rows[1]["raw_width"] == 721.0, (
        f"the seeded raw width must follow the perturbation, got {rows[1]['raw_width']!r}"
    )
    assert rows[0] == python_row("control"), (
        f"the control row must remain unchanged, got {rows[0]!r}"
    )
    with pytest.raises(SystemExit):
        apply_perturbation(valid_rows(), 720)


def test_require_geometry_mismatch_accepts_only_the_expected_mismatches() -> None:
    rows = valid_rows()
    reference_width = apply_perturbation(rows, 721)
    assert isinstance(reference_width, (int, float)), (
        f"the previous seeded width must be numeric, got {reference_width!r}"
    )
    mismatches, _ = compare(valid_evidence(), rows)
    require_geometry_mismatch(mismatches, 721, reference_width)


def test_require_geometry_mismatch_rejects_extra_or_missing_mismatches() -> None:
    rows = valid_rows()
    reference_width = apply_perturbation(rows, 721)
    assert isinstance(reference_width, (int, float)), (
        f"the previous seeded width must be numeric, got {reference_width!r}"
    )
    mismatches, _ = compare(valid_evidence(), rows)
    with pytest.raises(SystemExit):
        require_geometry_mismatch(
            [*mismatches, "control verdict differs"], 721, reference_width
        )
    with pytest.raises(SystemExit):
        require_geometry_mismatch(mismatches[:1], 721, reference_width)
    with pytest.raises(SystemExit):
        require_geometry_mismatch([], 720, 720)
