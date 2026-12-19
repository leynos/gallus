"""Shared evidence builders for the width correspondence tests."""

from __future__ import annotations

import time

from width_correspondence_config import CHROME_VERSION, SOURCE, fixture_hashes, sha256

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
