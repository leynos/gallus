#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.14"
# dependencies = ["cyclopts>=4.3,<5"]
# ///
"""Compare the Python width result with the Selenium reference evidence.

Both paths read the same committed fixture bytes, request the same viewport,
and drive the same pinned Chrome for Testing release. The comparison treats
selection, readiness, presence, displayed state, geometry, and verdict as
separate assertions. ``--perturb-width`` deliberately corrupts the Gallus
reading so the negative control proves that a same-verdict measurement
mismatch cannot pass.

Integration exception: this script imports the locally built ``gallus``
extension, so it runs inside the project's development environment created by
``make width-correspondence`` rather than in an isolated ``uv run --script``
environment. The fixture server is imported and run in-process, so the script
launches no external commands.
"""

from __future__ import annotations

import json
import os
import threading
import time
from collections.abc import Iterator
from contextlib import contextmanager
from pathlib import Path

from cyclopts import App
from gallus import BrowserViewPool, Contract, Scenario, Viewport
from serve_width_fixtures import create_server, fixture_urls
from width_correspondence_checks import compare, load_reference
from width_correspondence_config import (
    FIXTURES,
    SOURCE,
    VARIANTS,
    fixture_hashes,
    sha256,
)

app = App(name="width-correspondence", help=__doc__)

# The readiness marker both paths wait for; recorded so the correspondence check
# can confirm the reference observed the same selector the Python path used.
READY_SELECTOR = "[data-test-ready]"


@contextmanager
def running_server() -> Iterator[dict[str, str]]:
    """Serves the committed fixtures for the duration of the block.

    Yields
    ------
    dict[str, str]
        One absolute loopback URL per fixture variant. The server is shut down
        and its socket closed when the block exits.
    """
    server = create_server(FIXTURES)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    try:
        yield fixture_urls(server)
    finally:
        server.shutdown()
        server.server_close()
        thread.join(timeout=5)


def required_env(name: str) -> str:
    """Returns a required development-lane environment value.

    Parameters
    ----------
    name : str
        Environment variable the lane requires.

    Returns
    -------
    str
        The variable's non-empty value.

    Raises
    ------
    SystemExit
        When the variable is unset or empty, naming the Makefile target that
        supplies it.
    """
    value = os_environ(name)
    if not value:
        raise SystemExit(
            f"{name} is required; run this lane through `make width-correspondence`"
        )
    return value


def os_environ(name: str) -> str:
    """Reads one environment value for the development lane.

    Parameters
    ----------
    name : str
        Environment variable to read.

    Returns
    -------
    str
        The variable's value, or the empty string when it is unset.
    """
    return os.environ.get(name, "")


def python_rows(urls: dict[str, str]) -> list[dict[str, object]]:
    """Runs the Python checks and returns one record per variant.

    Parameters
    ----------
    urls : dict[str, str]
        One served fixture URL per variant.

    Returns
    -------
    list[dict[str, object]]
        One comparable record per variant, holding the session, reader pid,
        viewports, geometry, verdict, and rule line.
    """
    contract = Contract.from_galen(SOURCE, profile="galen-core-v1")
    executable = required_env("GALLUS_AGENT_BROWSER")
    chrome = required_env("GALLUS_CHROME")
    scratch = required_env("GALLUS_SCRATCH")
    hashes = fixture_hashes()
    # The interpreter's own pid is a comparable, cross-path identity: it proves
    # the Python reader process is distinct from the reference Java probe pids.
    reader_pid = os.getpid()
    rows = []
    with BrowserViewPool(
        engine="chromium",
        workers=1,
        executable_path=executable,
        chrome_path=chrome,
        scratch_root=scratch,
    ) as pool:
        for variant in VARIANTS:
            result = pool.check(
                scenario=Scenario(
                    url=urls[variant],
                    ready_selector=READY_SELECTOR,
                    fixture_id=variant,
                    app_revision="width-v1",
                ),
                contract=contract,
                viewport=Viewport(width=1280, height=800, dpr=1.0),
            )
            rows.append(
                {
                    "variant": variant,
                    "fixture_sha256": hashes[variant],
                    "session": result.evidence["session"],
                    "reader_pid": reader_pid,
                    "requested_viewport": result.requested_viewport,
                    "observed_viewport": result.observed_viewport,
                    "selection_count": result.selection_count,
                    "ready_selector": READY_SELECTOR,
                    "present": result.present,
                    "displayed": result.displayed,
                    "rect": result.observed_rect,
                    "raw_width": result.raw_width,
                    "status": result.status,
                    "reason": result.reason,
                    "distance": result.distance,
                    "measured_pixels": result.measured_pixels,
                    "rule_line": result.rule_line,
                }
            )
    return rows


@app.default
def main(
    *,
    reference: Path,
    output: Path,
    perturb_width: int | None = None,
    expect_failure: bool = False,
) -> None:
    """Run the comparison and write a fresh report.

    Parameters
    ----------
    reference : Path
        Selenium evidence produced by ``make width-reference``.
    output : Path
        Destination JSON report.
    perturb_width : int | None
        When set, corrupt the seeded Gallus rectangle width.
    expect_failure : bool
        Require the perturbation to produce a seeded-row geometry mismatch.
    """
    if expect_failure and perturb_width is None:
        raise SystemExit(
            "--expect-failure requires --perturb-width; the negative control "
            "needs an injected mismatch to detect"
        )
    evidence = load_reference(reference)
    rows = measured_rows()
    # The negative control is self-contained: the unperturbed readings must
    # agree first, so a genuine disagreement cannot masquerade as the
    # perturbation's effect.
    if expect_failure:
        baseline, _ = compare(evidence, rows)
        if baseline:
            fail_with(baseline)
    apply_perturbation(rows, perturb_width)
    mismatches, summary = compare(evidence, rows)
    write_report(output, build_report(reference, perturb_width, rows, summary))
    report_outcome(mismatches, expect_failure)


def measured_rows() -> list[dict[str, object]]:
    """Serves the fixtures and returns one Python measurement per variant.

    Returns
    -------
    list[dict[str, object]]
        One comparable record per variant, measured while the fixture server is
        running.
    """
    with running_server() as urls:
        return python_rows(urls)


def apply_perturbation(rows: list[dict[str, object]], width: int | None) -> None:
    """Corrupts the seeded Gallus reading when a perturbation is requested.

    Parameters
    ----------
    rows : list[dict[str, object]]
        The measured records, mutated in place.
    width : int | None
        Replacement integer width for the seeded rectangle, or ``None`` to leave
        the reading unchanged.
    """
    if width is None:
        return
    for row in rows:
        if row["variant"] != "seeded":
            continue
        rect = row["rect"]
        if rect is None:
            continue
        rect["width"] = width
        row["raw_width"] = float(width)


def build_report(
    reference: Path,
    perturb_width: int | None,
    rows: list[dict[str, object]],
    summary: dict[str, object],
) -> dict[str, object]:
    """Builds the comparison report.

    Parameters
    ----------
    reference : Path
        Selenium evidence the run compared against.
    perturb_width : int | None
        The requested perturbation, or ``None``.
    rows : list[dict[str, object]]
        The Python measurement records.
    summary : dict[str, object]
        The sessions, pids, and mismatches from the comparison.

    Returns
    -------
    dict[str, object]
        The JSON-ready report document.
    """
    return {
        "run_id": time.time_ns(),
        "source_sha256": sha256(SOURCE),
        "reference": reference.as_posix(),
        "perturb_width": perturb_width,
        "python": rows,
        "summary": summary,
    }


def write_report(output: Path, report: dict[str, object]) -> None:
    """Writes the comparison report.

    Parameters
    ----------
    output : Path
        Destination JSON path; missing parent directories are created.
    report : dict[str, object]
        The report document to encode.
    """
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")


def report_outcome(mismatches: list[str], expect_failure: bool) -> None:
    """Prints the outcome and applies the lane's exit contract.

    Parameters
    ----------
    mismatches : list[str]
        The mismatches the comparison found.
    expect_failure : bool
        When set, require the perturbation to have produced a geometry mismatch
        rather than requiring agreement.

    Raises
    ------
    SystemExit
        When the run should fail the lane.
    """
    if expect_failure:
        require_geometry_mismatch(mismatches)
        return
    if mismatches:
        fail_with(mismatches)
    print("Python and Selenium readings agree")


def require_geometry_mismatch(mismatches: list[str]) -> None:
    """Requires the perturbation to produce a geometry mismatch.

    Parameters
    ----------
    mismatches : list[str]
        The mismatches the comparison found.

    Raises
    ------
    SystemExit
        When no mismatch, or no geometry mismatch, was found.
    """
    # The perturbation corrupts the seeded row, so the mismatch must name that
    # row. An unrelated geometry disagreement in another row does not prove the
    # perturbation was detected.
    geometry = [item for item in mismatches if "geometry" in item and "seeded" in item]
    if not geometry:
        raise SystemExit(
            "the perturbation did not produce a seeded-row geometry mismatch: "
            f"{mismatches}"
        )
    print(f"perturbation rejected with {len(mismatches)} mismatches")


def fail_with(mismatches: list[str]) -> None:
    """Prints each mismatch and exits non-zero.

    Parameters
    ----------
    mismatches : list[str]
        The mismatches to print.

    Raises
    ------
    SystemExit
        Always, with status 1.
    """
    for item in mismatches:
        print(item)
    raise SystemExit(1)


if __name__ == "__main__":
    app()
