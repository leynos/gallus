"""Shared setup for the Python width checks.

Both width modules start the committed fixture server, drive the real
agent-browser adapter, and assert typed results, so the fixture server, the
central contract, the module-wide browser pool and their helpers live here.
Pytest makes the fixtures visible to every test module in this directory; the
plain helpers are imported by the modules that call them.
"""

from __future__ import annotations

import json
import os
import subprocess
import sys
from pathlib import Path

import pytest
from gallus import BrowserViewPool, Contract, Scenario, Viewport

ROOT = Path(__file__).resolve().parents[2]
SOURCE = """@objects
    checkout css #checkout

= Checkout =
    checkout:
        width 240 to 720 px
"""
RULE_LINE = 6


def required_env(name: str) -> str:
    """Returns a required environment value or fails the test lane."""
    value = os.environ.get(name)
    if not value:
        pytest.fail(f"{name} is required; run this lane through `make width-python`")
    return value


AGENT_BROWSER = required_env("GALLUS_AGENT_BROWSER")
CHROME = required_env("GALLUS_CHROME")
SCRATCH = Path(required_env("GALLUS_SCRATCH"))


@pytest.fixture(scope="module")
def urls() -> dict[str, str]:
    """Starts the committed fixture server for this module."""
    script = ROOT / "scripts/serve_width_fixtures.py"
    process = subprocess.Popen(
        [sys.executable, str(script)],
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )
    try:
        assert process.stdout is not None
        line = process.stdout.readline()
        if not line:
            pytest.fail(f"the fixture server did not start: {process.stderr.read()}")
        fixtures = json.loads(line)
    except BaseException:
        process.kill()
        process.wait(timeout=5)
        raise
    yield fixtures
    process.terminate()
    process.wait(timeout=5)


@pytest.fixture(scope="module")
def contract() -> Contract:
    """The central width contract."""
    return Contract.from_galen(SOURCE, profile="galen-core-v1")


@pytest.fixture(scope="module")
def pool() -> BrowserViewPool:
    """One browser worker for the module."""
    with BrowserViewPool(
        engine="chromium",
        workers=1,
        executable_path=AGENT_BROWSER,
        chrome_path=CHROME,
        scratch_root=str(SCRATCH),
    ) as pool:
        yield pool


def scenario(url: str, fixture_id: str, ready: str = "[data-test-ready]") -> Scenario:
    """Builds a scenario for one served fixture."""
    return Scenario(
        url=url,
        ready_selector=ready,
        fixture_id=fixture_id,
        app_revision="width-v1",
    )


def viewport() -> Viewport:
    """The reference viewport."""
    return Viewport(width=1280, height=800, dpr=1.0)


def check(pool: BrowserViewPool, contract: Contract, url: str, fixture_id: str):
    """Checks one fixture at the reference viewport."""
    return pool.check(
        scenario=scenario(url, fixture_id),
        contract=contract,
        viewport=viewport(),
    )
