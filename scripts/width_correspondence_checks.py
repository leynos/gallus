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
        When the evidence is unreadable, malformed, missing, stale, or
        recorded for different inputs.
    """
    try:
        encoded = path.read_text(encoding="utf-8")
        evidence = json.loads(encoded)
    except (OSError, UnicodeError) as error:
        raise SystemExit(
            f"cannot read the reference evidence at {path}: {error};"
            " regenerate it with make width-reference"
        ) from error
    except json.JSONDecodeError as error:
        raise SystemExit(
            f"the reference evidence at {path} is not valid JSON: {error};"
            " regenerate it with make width-reference"
        ) from error
    if not isinstance(evidence, dict):
        raise SystemExit(
            f"the reference evidence at {path} is not a JSON object;"
            " regenerate it with make width-reference"
        )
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
    fixtures = evidence.get("fixtures")
    if not isinstance(fixtures, list):
        fixtures = []
    recorded = {
        fixture["name"]: fixture["sha256"]
        for fixture in fixtures
        if isinstance(fixture, dict)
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

# The comparison checks live in a separate module to keep each script within
# the repository's file-size limit; re-export them here so callers keep one
# import surface for the checks.
from width_correspondence_compare import (  # noqa: E402
    check_geometry,
    check_identities,
    check_object,
    check_readiness,
    check_verdict,
    check_viewports,
    compare,
    index_reference_runs,
    reference_rows,
    require_variants,
)


def require_negative_control(
    expect_failure: bool, perturb_width: int | None
) -> None:
    """Requires the negative control to request an explicit perturbation.

    Parameters
    ----------
    expect_failure : bool
        Whether the run is acting as the negative control.
    perturb_width : int | None
        The requested seeded-width replacement, or ``None``.

    Raises
    ------
    SystemExit
        When ``expect_failure`` is set without a perturbation width.
    """
    if expect_failure and perturb_width is None:
        raise SystemExit(
            "--expect-failure requires --perturb-width; the negative control "
            "needs an injected mismatch to detect"
        )


def require_baseline_agreement(
    evidence: dict[str, object], rows: list[dict[str, object]]
) -> None:
    """Requires the unperturbed rows to agree before the negative control.

    Parameters
    ----------
    evidence : dict[str, object]
        The loaded reference evidence.
    rows : list[dict[str, object]]
        The Python measurement records before perturbation.

    Raises
    ------
    SystemExit
        When any unperturbed comparison mismatch is present.
    """
    baseline, _ = compare(evidence, rows)
    if baseline:
        raise SystemExit(
            "the unperturbed rows disagree before perturbation:\n"
            + "\n".join(baseline)
        )


def apply_perturbation(
    rows: list[dict[str, object]], width: int | None
) -> int | float | None:
    """Replaces the seeded rectangle width and returns its previous width.

    Parameters
    ----------
    rows : list[dict[str, object]]
        The measured records, mutated in place when ``width`` is set.
    width : int | None
        Replacement integer width for the seeded rectangle, or ``None`` to leave
        the reading unchanged.

    Returns
    -------
    int | float | None
        The seeded width before replacement, or ``None`` when no perturbation
        was requested.

    Raises
    ------
    SystemExit
        When the perturbation does not change the seeded width or no seeded
        rectangle exists.
    """
    if width is None:
        return None
    for row in rows:
        if row["variant"] != "seeded":
            continue
        rect = row["rect"]
        if not isinstance(rect, dict):
            continue
        previous = rect.get("width")
        if not isinstance(previous, (int, float)) or isinstance(previous, bool):
            raise SystemExit("the seeded measurement has no numeric width to perturb")
        if previous == width:
            raise SystemExit("--perturb-width must change the seeded reference width")
        rect["width"] = width
        row["raw_width"] = float(width)
        return previous
    raise SystemExit("the seeded measurement has no rectangle to perturb")


def require_geometry_mismatch(
    mismatches: list[str], perturb_width: int, reference_width: int | float
) -> None:
    """Requires exactly the seeded width geometry mismatches.

    Parameters
    ----------
    mismatches : list[str]
        The mismatches the comparison found after perturbation.
    perturb_width : int
        The injected width.
    reference_width : int | float
        The seeded width before perturbation.

    Raises
    ------
    SystemExit
        When the width was unchanged, a mismatch is missing, or any unrelated
        mismatch is present.
    """
    if perturb_width == reference_width:
        raise SystemExit("--perturb-width must change the seeded reference width")
    width_mismatches = [
        item
        for item in mismatches
        if item.startswith("seeded geometry width:")
        and f"'width': {perturb_width}" in item
    ]
    raw_mismatches = [
        item
        for item in mismatches
        if item.startswith("seeded geometry raw width:")
        and f"Python {float(perturb_width)}" in item
    ]
    is_exact = (
        len(mismatches) == 2
        and len(width_mismatches) == 1
        and len(raw_mismatches) == 1
    )
    if not is_exact:
        raise SystemExit(
            "the perturbation must produce only the seeded width and raw-width "
            f"geometry mismatches: {mismatches}"
        )
    print(f"perturbation rejected with {len(mismatches)} mismatches")
