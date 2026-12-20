"""Pure comparison checks for the Python and Selenium width readings.

This module holds the run-indexing and per-field comparison helpers used by
``width_correspondence.py``. It performs no browser or process work.
"""

from __future__ import annotations

from width_correspondence_config import VARIANTS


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
