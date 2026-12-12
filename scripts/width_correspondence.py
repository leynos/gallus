#!/usr/bin/env python3
"""Compare the Python width result with the Selenium reference evidence.

Both paths read the same committed fixture bytes, request the same viewport,
and drive the same pinned Chrome for Testing release. The comparison treats
selection, readiness, presence, displayed state, geometry, and verdict as
separate assertions. ``--perturb-width`` deliberately corrupts the Gallus
reading so the negative control proves that a same-verdict measurement
mismatch cannot pass.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import subprocess
import sys
import time
from pathlib import Path

from gallus import BrowserViewPool, Contract, Scenario, Viewport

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


def start_server() -> tuple[subprocess.Popen[str], dict[str, str]]:
    """Starts the fixture server and returns its process and URLs."""
    process = subprocess.Popen(
        [sys.executable, str(ROOT / "scripts/serve_width_fixtures.py")],
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )
    assert process.stdout is not None
    line = process.stdout.readline()
    if not line:
        process.kill()
        raise SystemExit(f"the fixture server did not start: {process.stderr.read()}")
    return process, json.loads(line)


def required_env(name: str) -> str:
    """Returns a required development-lane environment value."""
    value = os_environ(name)
    if not value:
        raise SystemExit(f"{name} is required; run this lane through `make width-correspondence`")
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
                    "fixture_sha256": fixture_hashes()[variant],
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
    generated = evidence.get("generated_at")
    if not isinstance(generated, int):
        raise SystemExit("the reference evidence has no generated_at; rerun make width-reference")
    age = int(time.time()) - generated
    if age < 0 or age > MAX_REFERENCE_AGE_SECONDS:
        raise SystemExit(
            f"the reference evidence is stale ({age}s old); rerun make width-reference"
        )
    if evidence.get("contract_sha256") != sha256(SOURCE):
        raise SystemExit("the reference evidence was recorded for a different contract source")
    recorded = {fixture["name"]: fixture["sha256"] for fixture in evidence.get("fixtures", [])}
    for variant, digest in fixture_hashes().items():
        if recorded.get(variant) != digest:
            raise SystemExit(f"the reference evidence used different {variant} bytes")
    if evidence.get("chrome_version") != CHROME_VERSION:
        raise SystemExit(
            f"the reference browser is {evidence.get('chrome_version')!r}; expected {CHROME_VERSION!r}"
        )
    if not evidence.get("runs"):
        raise SystemExit("the reference evidence has no runs")
    return evidence


def reference_rows(evidence: dict[str, object]) -> dict[str, dict[str, object]]:
    """Indexes the Selenium reference runs by variant."""
    rows = {}
    for run in evidence["runs"]:
        variant = run.get("fixture")
        if variant in VARIANTS:
            rows[variant] = run
    for variant in VARIANTS:
        if variant not in rows:
            raise SystemExit(f"the reference evidence has no {variant} run")
    return rows


def compare(
    evidence: dict[str, object], python: list[dict[str, object]]
) -> tuple[list[str], dict[str, object]]:
    """Compares every promised field and returns mismatches and a summary."""
    reference = reference_rows(evidence)
    sessions = [row["session"] for row in python]
    pids = [run["pid"] for run in evidence["runs"]]
    mismatches = []
    if len(set(sessions)) != len(sessions):
        mismatches.append(f"sessions: Python sessions repeat: {sessions}")
    if len(set(pids)) != len(pids):
        mismatches.append(f"processes: reference pids repeat: {pids}")
    for row in python:
        variant = row["variant"]
        run = reference[variant]
        response = run["response"]
        obj = response["object"]
        verdict = response["verdict"]
        expected_status = "passed" if verdict["kind"] == "passed" else "failed"
        if row["status"] != expected_status:
            mismatches.append(
                f"{variant} verdict: Python {row['status']} != reference {expected_status}"
            )
        if row["selection_count"] != obj["selection_count"]:
            mismatches.append(
                f"{variant} selection: Python {row['selection_count']} != reference {obj['selection_count']}"
            )
        if row["present"] != obj["present"]:
            mismatches.append(f"{variant} presence: Python {row['present']} != reference {obj['present']}")
        if row["displayed"] != obj["displayed"]:
            mismatches.append(
                f"{variant} displayed: Python {row['displayed']} != reference {obj['displayed']}"
            )
        rect = row["rect"]
        galen = obj["galen_rect"]
        for field in ("left", "top", "width", "height"):
            if rect is None or rect[field] != galen[field]:
                mismatches.append(
                    f"{variant} geometry {field}: Python {None if rect is None else rect[field]}"
                    f" != reference {galen[field]}"
                )
        raw = obj["raw_rect"]["width"]
        if row["raw_width"] is None or abs(row["raw_width"] - raw) > 1.0e-9:
            mismatches.append(
                f"{variant} geometry raw width: Python {row['raw_width']} != reference {raw}"
            )
        if row["requested_viewport"] != response["requested_viewport"]:
            mismatches.append(f"{variant} requested viewport differs")
        observed = row["observed_viewport"] or {}
        for field in ("width", "height", "dpr"):
            if observed.get(field) != response["observed_viewport"][field]:
                mismatches.append(
                    f"{variant} observed viewport {field}: Python {observed.get(field)}"
                    f" != reference {response['observed_viewport'][field]}"
                )
    summary = {"sessions": sessions, "pids": pids, "mismatches": mismatches}
    return mismatches, summary


def main() -> None:
    """Run the comparison and write a fresh report."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--reference", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--perturb-width", type=int, default=None)
    parser.add_argument("--expect-failure", action="store_true")
    args = parser.parse_args()
    evidence = load_reference(args.reference)
    server, urls = start_server()
    try:
        rows = python_rows(urls)
    finally:
        server.terminate()
        server.wait(timeout=5)
    if args.perturb_width is not None:
        for row in rows:
            if row["variant"] == "seeded" and row["rect"] is not None:
                row["rect"]["width"] = args.perturb_width
                row["raw_width"] = float(args.perturb_width)
    mismatches, summary = compare(evidence, rows)
    report = {
        "run_id": time.time_ns(),
        "source_sha256": sha256(SOURCE),
        "reference": args.reference.as_posix(),
        "perturb_width": args.perturb_width,
        "python": rows,
        "summary": summary,
    }
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    if args.expect_failure:
        geometry = [item for item in mismatches if "geometry" in item]
        if not mismatches or not geometry:
            raise SystemExit("the perturbation did not produce a geometry mismatch")
        print(f"perturbation rejected with {len(mismatches)} mismatches")
        return
    if mismatches:
        for item in mismatches:
            print(item)
        raise SystemExit(1)
    print("Python and Selenium readings agree")


if __name__ == "__main__":
    main()