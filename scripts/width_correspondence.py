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

import hashlib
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

ROOT = Path(__file__).resolve().parent.parent
SOURCE = """@objects
    checkout css #checkout

= Checkout =
    checkout:
        width 240 to 720 px
"""
FIXTURES = ROOT / "tests/fixtures/width"
CHROME_VERSION = "159.0.8154.6"
MAX_REFERENCE_AGE_SECONDS = 3600
VARIANTS = ("control", "seeded")

app = App(name="width-correspondence", help=__doc__)


def sha256(text: str) -> str:
    """Returns the SHA-256 of a text."""
    return hashlib.sha256(text.encode()).hexdigest()


def file_sha256(path: Path) -> str:
    """Returns the SHA-256 of a file."""
    return hashlib.sha256(path.read_bytes()).hexdigest()


def fixture_hashes() -> dict[str, str]:
    """Returns the committed fixture hashes by variant."""
    manifest = json.loads((FIXTURES / "manifest.json").read_text(encoding="utf-8"))
    return {
        name: file_sha256(FIXTURES / entry["path"])
        for name, entry in manifest["fixtures"].items()
        if name in VARIANTS
    }


@contextmanager
def running_server() -> Iterator[dict[str, str]]:
    """Serves the committed fixtures for the duration of the block."""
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
    """Returns a required development-lane environment value."""
    value = os_environ(name)
    if not value:
        raise SystemExit(
            f"{name} is required; run this lane through `make width-correspondence`"
        )
    return value


def os_environ(name: str) -> str:
    """Reads one environment value for the development lane."""
    return os.environ.get(name, "")


def python_rows(urls: dict[str, str]) -> list[dict[str, object]]:
    """Runs the Python checks and returns one record per variant."""
    contract = Contract.from_galen(SOURCE, profile="galen-core-v1")
    executable = required_env("GALLUS_AGENT_BROWSER")
    chrome = required_env("GALLUS_CHROME")
    scratch = required_env("GALLUS_SCRATCH")
    hashes = fixture_hashes()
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
                    ready_selector="[data-test-ready]",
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
                    "requested_viewport": result.requested_viewport,
                    "observed_viewport": result.observed_viewport,
                    "selection_count": result.selection_count,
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


def load_reference(path: Path) -> dict[str, object]:
    """Loads and freshness-checks the Selenium reference evidence."""
    evidence = json.loads(path.read_text(encoding="utf-8"))
    generated = require_generated_at(evidence)
    require_fresh(generated)
    require_contract(evidence)
    require_fixture_hashes(evidence)
    require_browser(evidence)
    require_runs(evidence)
    return evidence


def require_generated_at(evidence: dict[str, object]) -> int:
    """Requires an integer generation timestamp."""
    generated = evidence.get("generated_at")
    if not isinstance(generated, int):
        raise SystemExit(
            "the reference evidence has no generated_at; rerun make width-reference"
        )
    return generated


def require_fresh(generated: int) -> None:
    """Requires the reference evidence to be recorded within the window."""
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
    """Requires the evidence to describe the current contract source."""
    if evidence.get("contract_sha256") != sha256(SOURCE):
        raise SystemExit(
            "the reference evidence was recorded for a different contract source"
        )


def require_fixture_hashes(evidence: dict[str, object]) -> None:
    """Requires the evidence to describe the current fixture bytes."""
    recorded = {
        fixture["name"]: fixture["sha256"] for fixture in evidence.get("fixtures", [])
    }
    for variant, digest in fixture_hashes().items():
        if recorded.get(variant) != digest:
            raise SystemExit(f"the reference evidence used different {variant} bytes")


def require_browser(evidence: dict[str, object]) -> None:
    """Requires the evidence to come from the pinned browser release."""
    if evidence.get("chrome_version") != CHROME_VERSION:
        raise SystemExit(
            f"the reference browser is {evidence.get('chrome_version')!r};"
            f" expected {CHROME_VERSION!r}"
        )


def require_runs(evidence: dict[str, object]) -> None:
    """Requires at least one recorded reference run."""
    if not evidence.get("runs"):
        raise SystemExit("the reference evidence has no runs")


def reference_rows(evidence: dict[str, object]) -> dict[str, dict[str, object]]:
    """Indexes the Selenium reference runs by variant."""
    rows = index_reference_runs(evidence["runs"])
    require_variants(rows)
    return rows


def index_reference_runs(runs: list[dict[str, object]]) -> dict[str, dict[str, object]]:
    """Indexes runs that name one of the compared variants."""
    return {run["fixture"]: run for run in runs if run.get("fixture") in VARIANTS}


def require_variants(rows: dict[str, dict[str, object]]) -> None:
    """Requires one reference run for every compared variant."""
    missing = [variant for variant in VARIANTS if variant not in rows]
    if missing:
        raise SystemExit(f"the reference evidence has no {' or '.join(missing)} run")


def check_identities(
    evidence: dict[str, object], python: list[dict[str, object]]
) -> tuple[list[str], list[object], list[object]]:
    """Checks that each measurement and reference run has a unique identity."""
    sessions = [row["session"] for row in python]
    pids = [run["pid"] for run in evidence["runs"]]
    mismatches = []
    if len(set(sessions)) != len(sessions):
        mismatches.append(f"sessions: Python sessions repeat: {sessions}")
    if len(set(pids)) != len(pids):
        mismatches.append(f"processes: reference pids repeat: {pids}")
    return mismatches, sessions, pids


def check_verdict(
    row: dict[str, object], response: dict[str, object], variant: str
) -> list[str]:
    """Compares the Gallus status with the Selenium verdict."""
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
    """Compares selection, presence, and displayed state."""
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
    """Compares the integer rectangle, raw width, and measured pixels."""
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
    """Compares the requested and observed viewport fields."""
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
    """Compares every promised field and returns mismatches and a summary."""
    reference = reference_rows(evidence)
    mismatches, sessions, pids = check_identities(evidence, python)
    for row in python:
        variant = row["variant"]
        response = reference[variant]["response"]
        mismatches.extend(check_verdict(row, response, variant))
        mismatches.extend(check_object(row, response["object"], variant))
        mismatches.extend(check_geometry(row, response["object"], variant))
        mismatches.extend(check_viewports(row, response, variant))
    summary = {"sessions": sessions, "pids": pids, "mismatches": mismatches}
    return mismatches, summary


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
        Require the perturbation to produce a geometry mismatch.
    """
    evidence = load_reference(reference)
    rows = measured_rows()
    apply_perturbation(rows, perturb_width)
    mismatches, summary = compare(evidence, rows)
    write_report(output, build_report(reference, perturb_width, rows, summary))
    report_outcome(mismatches, expect_failure)


def measured_rows() -> list[dict[str, object]]:
    """Serves the fixtures and returns one Python measurement per variant."""
    with running_server() as urls:
        return python_rows(urls)


def apply_perturbation(rows: list[dict[str, object]], width: int | None) -> None:
    """Corrupts the seeded Gallus reading when a perturbation is requested."""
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
    """Builds the comparison report."""
    return {
        "run_id": time.time_ns(),
        "source_sha256": sha256(SOURCE),
        "reference": reference.as_posix(),
        "perturb_width": perturb_width,
        "python": rows,
        "summary": summary,
    }


def write_report(output: Path, report: dict[str, object]) -> None:
    """Writes the comparison report."""
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")


def report_outcome(mismatches: list[str], expect_failure: bool) -> None:
    """Prints the outcome and applies the lane's exit contract."""
    if expect_failure:
        require_geometry_mismatch(mismatches)
        return
    if mismatches:
        fail_with(mismatches)
    print("Python and Selenium readings agree")


def require_geometry_mismatch(mismatches: list[str]) -> None:
    """Requires the perturbation to produce a geometry mismatch."""
    geometry = [item for item in mismatches if "geometry" in item]
    if not mismatches or not geometry:
        raise SystemExit("the perturbation did not produce a geometry mismatch")
    print(f"perturbation rejected with {len(mismatches)} mismatches")


def fail_with(mismatches: list[str]) -> None:
    """Prints each mismatch and exits non-zero."""
    for item in mismatches:
        print(item)
    raise SystemExit(1)


if __name__ == "__main__":
    app()
