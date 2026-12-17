"""Reference-evidence loading and comparison checks.

This module holds the pure checks used by ``width_correspondence.py``: loading
and freshness-validating the Selenium evidence, indexing runs, and comparing the
Python result with the reference. It performs no browser or process work.
"""

from __future__ import annotations

import json
import time
from pathlib import Path

from width_correspondence_config import (
    CHROME_VERSION,
    MAX_REFERENCE_AGE_SECONDS,
    SOURCE,
    VARIANTS,
    fixture_hashes,
    sha256,
)


def load_reference(path: Path) -> dict[str, object]:
    """Loads and freshness-checks the Selenium reference evidence.

    Parameters
    ----------
    path : Path
        The evidence document written by ``make width-reference``.

    Returns
    -------
    dict[str, object]
        The loaded evidence, after every freshness and identity check passed.

    Raises
    ------
    SystemExit
        When the evidence is missing, stale, or recorded for different inputs.
    """
    evidence = json.loads(path.read_text(encoding="utf-8"))
    generated = require_generated_at(evidence)
    require_fresh(generated)
    require_contract(evidence)
    require_fixture_hashes(evidence)
    require_browser(evidence)
    require_runs(evidence)
    return evidence


def require_generated_at(evidence: dict[str, object]) -> int:
    """Requires an integer generation timestamp.

    Parameters
    ----------
    evidence : dict[str, object]
        The loaded reference evidence.

    Returns
    -------
    int
        The recorded generation timestamp in Unix seconds.

    Raises
    ------
    SystemExit
        When the timestamp is absent or not an integer.
    """
    generated = evidence.get("generated_at")
    if not isinstance(generated, int):
        raise SystemExit(
            "the reference evidence has no generated_at; rerun make width-reference"
        )
    return generated


def require_fresh(generated: int) -> None:
    """Requires the reference evidence to be recorded within the window.

    Parameters
    ----------
    generated : int
        The recorded generation timestamp in Unix seconds.

    Raises
    ------
    SystemExit
        When the evidence is dated in the future or older than the window.
    """
    age = int(time.time()) - generated
    if age < 0:
        raise SystemExit(
            f"the reference evidence is dated in the future ({age}s);"
            " rerun make width-reference"
        )
    if age > MAX_REFERENCE_AGE_SECONDS:
        raise SystemExit(
            f"the reference evidence is stale ({age}s old); rerun make width-reference"
        )


def require_contract(evidence: dict[str, object]) -> None:
    """Requires the evidence to describe the current contract source.

    Parameters
    ----------
    evidence : dict[str, object]
        The loaded reference evidence.

    Raises
    ------
    SystemExit
        When the recorded contract digest differs from the current source.
    """
    if evidence.get("contract_sha256") != sha256(SOURCE):
        raise SystemExit(
            "the reference evidence was recorded for a different contract source"
        )


def require_fixture_hashes(evidence: dict[str, object]) -> None:
    """Requires the evidence to describe the current fixture bytes.

    Parameters
    ----------
    evidence : dict[str, object]
        The loaded reference evidence.

    Raises
    ------
    SystemExit
        When a compared variant's recorded digest differs from the bytes on
        disk.
    """
    recorded = {
        fixture["name"]: fixture["sha256"] for fixture in evidence.get("fixtures", [])
    }
    for variant, digest in fixture_hashes().items():
        if recorded.get(variant) != digest:
            raise SystemExit(f"the reference evidence used different {variant} bytes")


def require_browser(evidence: dict[str, object]) -> None:
    """Requires the evidence to come from the pinned browser release.

    Parameters
    ----------
    evidence : dict[str, object]
        The loaded reference evidence.

    Raises
    ------
    SystemExit
        When the recorded browser release differs from the pin.
    """
    if evidence.get("chrome_version") != CHROME_VERSION:
        raise SystemExit(
            f"the reference browser is {evidence.get('chrome_version')!r};"
            f" expected {CHROME_VERSION!r}"
        )


def require_runs(evidence: dict[str, object]) -> None:
    """Requires at least one recorded reference run.

    Parameters
    ----------
    evidence : dict[str, object]
        The loaded reference evidence.

    Raises
    ------
    SystemExit
        When the evidence records no runs.
    """
    if not evidence.get("runs"):
        raise SystemExit("the reference evidence has no runs")


def reference_rows(evidence: dict[str, object]) -> dict[str, dict[str, object]]:
    """Indexes the Selenium reference runs by variant.

    Parameters
    ----------
    evidence : dict[str, object]
        The loaded reference evidence.

    Returns
    -------
    dict[str, dict[str, object]]
        One reference run per compared variant.

    Raises
    ------
    SystemExit
        When a variant has no run or more than one.
    """
    rows = index_reference_runs(evidence["runs"])
    require_variants(rows)
    return rows


def index_reference_runs(runs: list[dict[str, object]]) -> dict[str, dict[str, object]]:
    """Indexes runs that name one of the compared variants, rejecting repeats.

    Parameters
    ----------
    runs : list[dict[str, object]]
        The recorded reference runs.

    Returns
    -------
    dict[str, dict[str, object]]
        One run per compared variant found; runs for other fixtures are skipped.

    Raises
    ------
    SystemExit
        When one variant appears more than once.
    """
    rows: dict[str, dict[str, object]] = {}
    for run in runs:
        variant = run.get("fixture")
        if variant not in VARIANTS:
            continue
        if variant in rows:
            raise SystemExit(f"the reference evidence has more than one {variant} run")
        rows[variant] = run
    return rows


def require_variants(rows: dict[str, dict[str, object]]) -> None:
    """Requires one reference run for every compared variant.

    Parameters
    ----------
    rows : dict[str, dict[str, object]]
        The indexed reference runs.

    Raises
    ------
    SystemExit
        When a compared variant has no run.
    """
    missing = [variant for variant in VARIANTS if variant not in rows]
    if missing:
        raise SystemExit(f"the reference evidence has no {' or '.join(missing)} run")


def check_identities(
    evidence: dict[str, object], python: list[dict[str, object]]
) -> tuple[list[str], list[object], list[object]]:
    """Checks that each path's identities are unique and the paths are distinct.

    Parameters
    ----------
    evidence : dict[str, object]
        The loaded reference evidence.
    python : list[dict[str, object]]
        The Python measurement records.

    Returns
    -------
    tuple[list[str], list[object], list[object]]
        The mismatches, the Python sessions, and the reference pids.
    """
    sessions = [row["session"] for row in python]
    pids = [run["pid"] for run in evidence["runs"]]
    reader_pids = [row["reader_pid"] for row in python]
    mismatches = []
    if len(set(sessions)) != len(sessions):
        mismatches.append(f"sessions: Python sessions repeat: {sessions}")
    if len(set(pids)) != len(pids):
        mismatches.append(f"processes: reference pids repeat: {pids}")
    if len(set(reader_pids)) > 1:
        mismatches.append(f"processes: Python rows came from more than one process: {reader_pids}")
    # Cross-path distinctness: the Python reader process must not be any of the
    # reference probe processes, so the two readings came from separate trees.
    if set(reader_pids) & set(pids):
        mismatches.append(
            f"processes: a reader pid is also a reference probe pid: {sorted(set(reader_pids) & set(pids))}"
        )
    return mismatches, sessions, pids


def check_readiness(
    row: dict[str, object], response: dict[str, object], variant: str
) -> list[str]:
    """Compares readiness evidence: both paths must observe a ready page.

    The reference records an explicit `readiness` object naming the selector it
    waited for. Both paths must report an observed ready page, and the reference
    must have waited on the same selector the Python path used.

    Parameters
    ----------
    row : dict[str, object]
        The Python measurement record.
    response : dict[str, object]
        The reference response for the same variant.
    variant : str
        The variant name, used in diagnostics.

    Returns
    -------
    list[str]
        One message per readiness mismatch.
    """
    mismatches = []
    if row["status"] not in ("passed", "failed"):
        mismatches.append(
            f"{variant} readiness: Python status {row['status']} is not measured"
        )
    if not row["present"]:
        mismatches.append(f"{variant} readiness: Python observed no present object")
    readiness = response.get("readiness") or {}
    if readiness.get("observed") is not True:
        mismatches.append(
            f"{variant} readiness: reference did not observe a ready page"
        )
    if readiness.get("selector") != row["ready_selector"]:
        mismatches.append(
            f"{variant} readiness selector: Python {row['ready_selector']!r}"
            f" != reference {readiness.get('selector')!r}"
        )
    if response["object"].get("present") is not True:
        mismatches.append(f"{variant} readiness: reference observed no present object")
    return mismatches


def check_verdict(
    row: dict[str, object], response: dict[str, object], variant: str
) -> list[str]:
    """Compares the Gallus status with the Selenium verdict.

    Parameters
    ----------
    row : dict[str, object]
        The Python measurement record.
    response : dict[str, object]
        The reference response for the same variant.
    variant : str
        The variant name, used in diagnostics.

    Returns
    -------
    list[str]
        One message when the verdicts disagree, otherwise empty.
    """
    verdict = response["verdict"]
    expected_status = "passed" if verdict["kind"] == "passed" else "failed"
    if row["status"] != expected_status:
        return [
            f"{variant} verdict: Python {row['status']} != reference {expected_status}"
        ]
    return []


def check_object(
    row: dict[str, object], obj: dict[str, object], variant: str
) -> list[str]:
    """Compares selection, presence, and displayed state.

    Parameters
    ----------
    row : dict[str, object]
        The Python measurement record.
    obj : dict[str, object]
        The reference object record for the same variant.
    variant : str
        The variant name, used in diagnostics.

    Returns
    -------
    list[str]
        One message per differing field.
    """
    mismatches = []
    for field in ("selection_count", "present", "displayed"):
        if row[field] != obj[field]:
            mismatches.append(
                f"{variant} {field}: Python {row[field]} != reference {obj[field]}"
            )
    return mismatches


def check_geometry(
    row: dict[str, object], obj: dict[str, object], variant: str
) -> list[str]:
    """Compares the integer rectangle, raw width, and measured pixels.

    Parameters
    ----------
    row : dict[str, object]
        The Python measurement record.
    obj : dict[str, object]
        The reference object record for the same variant.
    variant : str
        The variant name, used in diagnostics.

    Returns
    -------
    list[str]
        One message per differing geometry field.
    """
    mismatches = []
    rect = row["rect"]
    galen = obj["galen_rect"]
    for field in ("left", "top", "width", "height"):
        if rect is None or rect[field] != galen[field]:
            mismatches.append(
                f"{variant} geometry {field}: Python {rect} != reference {galen[field]}"
            )
    raw = obj["raw_rect"]["width"]
    if row["raw_width"] is None or abs(row["raw_width"] - raw) > 1.0e-9:
        mismatches.append(
            f"{variant} geometry raw width: Python {row['raw_width']} != reference {raw}"
        )
    if row["measured_pixels"] != galen["width"]:
        mismatches.append(
            f"{variant} measured pixels: Python {row['measured_pixels']}"
            f" != reference {galen['width']}"
        )
    return mismatches


def check_viewports(
    row: dict[str, object], response: dict[str, object], variant: str
) -> list[str]:
    """Compares the requested and observed viewport fields.

    Parameters
    ----------
    row : dict[str, object]
        The Python measurement record.
    response : dict[str, object]
        The reference response for the same variant.
    variant : str
        The variant name, used in diagnostics.

    Returns
    -------
    list[str]
        One message per differing viewport field.
    """
    mismatches = []
    if row["requested_viewport"] != response["requested_viewport"]:
        mismatches.append(f"{variant} requested viewport differs")
    observed = row["observed_viewport"] or {}
    for field in ("width", "height", "dpr"):
        if observed.get(field) != response["observed_viewport"][field]:
            mismatches.append(
                f"{variant} observed viewport {field}: Python {observed.get(field)}"
                f" != reference {response['observed_viewport'][field]}"
            )
    return mismatches


def compare(
    evidence: dict[str, object], python: list[dict[str, object]]
) -> tuple[list[str], dict[str, object]]:
    """Compares every promised field and returns mismatches and a summary.

    Parameters
    ----------
    evidence : dict[str, object]
        The loaded reference evidence.
    python : list[dict[str, object]]
        The Python measurement records.

    Returns
    -------
    tuple[list[str], dict[str, object]]
        The mismatches, and a summary holding the sessions, pids, and the same
        mismatches for the report.
    """
    reference = reference_rows(evidence)
    mismatches, sessions, pids = check_identities(evidence, python)
    for row in python:
        variant = row["variant"]
        response = reference[variant]["response"]
        mismatches.extend(check_verdict(row, response, variant))
        mismatches.extend(check_object(row, response["object"], variant))
        mismatches.extend(check_geometry(row, response["object"], variant))
        mismatches.extend(check_viewports(row, response, variant))
        mismatches.extend(check_readiness(row, response, variant))
    summary = {"sessions": sessions, "pids": pids, "mismatches": mismatches}
    return mismatches, summary
