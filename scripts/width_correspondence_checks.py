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
