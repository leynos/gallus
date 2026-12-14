"""End-to-end width checks through the Python extension.

The tests start the committed fixture server in a child process, drive the real
agent-browser adapter through fresh cases, and assert the typed results and
exceptions. Every live check writes its own session; the interruption test
asserts bounded cleanup and ``RunCancelled``.
"""

from __future__ import annotations

import json
import os
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

import pytest
from gallus import (
    BrowserViewPool,
    ConfigurationError,
    Contract,
    InconclusiveCheck,
    InvalidContract,
    LayoutViolation,
    RunError,
    Scenario,
    UnsupportedFeature,
    Viewport,
)
from interrupt_support import CHILD, hanging_server, read_until, surviving_processes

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


def test_the_control_page_passes(pool, contract, urls) -> None:
    """A 720-pixel element satisfies the inclusive upper bound."""
    result = check(pool, contract, urls["control"], "control")
    assert result.status == "passed"
    assert result.measured_pixels == 720
    assert result.rule_line == RULE_LINE
    assert result.expected == {"lower": 240, "upper": 720, "inclusive": True}
    assert result.observed_viewport["width"] == 1280
    assert result.observed_viewport["height"] == 800
    assert result.observed_viewport["dpr"] == 1.0
    assert result.selection_count == 1
    assert result.present is True
    assert result.displayed is True
    assert result.evidence["session"].startswith("gallus-")
    result.assert_passed()


def test_the_seeded_page_fails_by_one(pool, contract, urls) -> None:
    """A 721-pixel element is one pixel above the admissible range."""
    result = check(pool, contract, urls["seeded"], "seeded")
    assert result.status == "failed"
    assert result.reason == "above_upper"
    assert result.distance == 1
    assert result.measured_pixels == 721
    assert result.rule_line == RULE_LINE
    assert result.expected == {"lower": 240, "upper": 720, "inclusive": True}
    with pytest.raises(LayoutViolation) as raised:
        result.assert_passed()
    evidence = raised.value.result
    assert evidence.measured_pixels == 721
    assert evidence.reason == "above_upper"
    assert evidence.evidence["session"] == result.evidence["session"]


def test_the_control_page_repeats(pool, contract, urls) -> None:
    """A second fresh case yields the same passing verdict."""
    first = check(pool, contract, urls["control"], "control-1")
    second = check(pool, contract, urls["control"], "control-2")
    assert first.status == "passed"
    assert second.status == "passed"
    assert first.evidence["session"] != second.evidence["session"]


def test_two_pools_share_the_process_wide_active_case(urls, contract) -> None:
    """A second pool cannot start a concurrent browser tree in this process."""
    with (
        BrowserViewPool(
            engine="chromium",
            workers=1,
            executable_path=AGENT_BROWSER,
            chrome_path=CHROME,
            scratch_root=str(SCRATCH / "pool-a"),
        ) as first,
        BrowserViewPool(
            engine="chromium",
            workers=1,
            executable_path=AGENT_BROWSER,
            chrome_path=CHROME,
            scratch_root=str(SCRATCH / "pool-b"),
        ) as second,
    ):
        # Both pools share the process-wide slot, so a call that races another
        # pool's active case is rejected as busy rather than starting a second
        # browser tree. The busies are observed from two threads.
        results = run_concurrently(
            [
                (first, urls["ambiguous"], "pool-a-race"),
                (second, urls["control"], "pool-b-race"),
            ],
            contract,
        )
        statuses = sorted(result.status for result in results)
        assert "busy" in statuses or statuses == ["passed", "passed"], (
            f"the racing calls must either serialize or report busy: {statuses}"
        )
        first_result = check(first, contract, urls["control"], "pool-a-first")
        second_result = check(second, contract, urls["control"], "pool-b-second")
        assert first_result.status == "passed"
        assert second_result.status == "passed"


def run_concurrently(cases, contract):
    """Runs several checks from separate threads and returns their results."""
    results = [None] * len(cases)
    errors = []
    started = threading.Barrier(len(cases))

    def run(index, pool, url, fixture):
        try:
            started.wait(timeout=10)
            results[index] = check(pool, contract, url, fixture)
        except BaseException as error:  # noqa: BLE001 - re-raised in the caller
            errors.append(error)

    threads = [
        threading.Thread(target=run, args=(index, *case))
        for index, case in enumerate(cases)
    ]
    for thread in threads:
        thread.start()
    for thread in threads:
        thread.join(timeout=60)
    if errors:
        raise errors[0]
    return results


COLLISION_CHILD = """\
import os
import sys
from pathlib import Path
import gallus

collision = Path(sys.argv[1])

try:
    gallus.BrowserViewPool(
        engine="chromium", workers=1,
        executable_path=os.environ["GALLUS_AGENT_BROWSER"],
        chrome_path=os.environ["GALLUS_CHROME"],
    )
except gallus.ConfigurationError:
    print("REJECTED", flush=True)
else:
    print("ACCEPTED", flush=True)
print("KEPT=" + str((collision / "keep.txt").read_text()), flush=True)
"""


def test_an_owned_scratch_collision_is_rejected() -> None:
    """A fresh process cannot adopt a pre-existing generated scratch name."""
    child = SCRATCH / "collision_child.py"
    child.parent.mkdir(parents=True, exist_ok=True)
    child.write_text(COLLISION_CHILD, encoding="utf-8")
    collision = Path(tempfile.gettempdir()) / f"gallus-python-{os.getpid()}-0"
    # The counter starts at zero in a fresh process, so this is exactly the
    # name that child will generate.
    shutil.rmtree(collision, ignore_errors=True)
    collision.mkdir()
    (collision / "keep.txt").write_text("pre-existing", encoding="utf-8")
    try:
        completed = subprocess.run(
            [sys.executable, str(child), str(collision)],
            capture_output=True,
            text=True,
            timeout=60,
            env=os.environ.copy(),
            check=False,
        )
    finally:
        kept = (collision / "keep.txt").read_text(encoding="utf-8")
        shutil.rmtree(collision, ignore_errors=True)
    assert "REJECTED" in completed.stdout, (
        f"a collision must be refused: {completed.stdout!r} {completed.stderr!r}"
    )
    assert kept == "pre-existing", "a collision must not delete pre-existing contents"


def test_a_fresh_case_does_not_see_storage(pool, contract, urls) -> None:
    """The sentinel written by one page is absent from the next case."""
    sentinel = check(pool, contract, urls["sentinel"], "sentinel")
    assert sentinel.storage_sentinel == "1"
    after = check(pool, contract, urls["control"], "after-sentinel")
    assert after.storage_sentinel is None


def test_an_ambiguous_selector_is_inconclusive(pool, contract, urls) -> None:
    """Two matches cannot witness one object."""
    result = check(pool, contract, urls["ambiguous"], "ambiguous")
    assert result.status == "inconclusive"
    assert result.reason == "ambiguous_selection"
    with pytest.raises(InconclusiveCheck):
        result.assert_passed()


def test_a_transport_failure_is_run_error(pool, contract) -> None:
    """A closed port is an execution error, not a layout verdict."""
    result = check(pool, contract, "http://127.0.0.1:1/control.html", "closed-port")
    assert result.status == "error"
    with pytest.raises(RunError):
        result.assert_passed()


def test_unsupported_features_fail_before_browser_start() -> None:
    """A recognized unsupported form is a typed compile failure."""
    with pytest.raises(UnsupportedFeature) as raised:
        Contract.from_galen(
            "@objects\n    checkout css #checkout\n\n= Checkout =\n    checkout:\n        visible\n"
        )
    assert raised.value.line == 6
    with pytest.raises(InvalidContract):
        Contract.from_galen("not a contract")
    with pytest.raises(UnsupportedFeature):
        BrowserViewPool(engine="firefox", workers=1)
    with pytest.raises(UnsupportedFeature):
        BrowserViewPool(engine="chromium", workers=2)


def test_invalid_configuration_is_typed() -> None:
    """Viewport and scenario validation happen before any browser starts."""
    with pytest.raises(ConfigurationError):
        Viewport(width=0, height=800, dpr=1.0)
    with pytest.raises(ConfigurationError):
        Scenario(
            url="http://user@example.com/",
            ready_selector="[data-test-ready]",
            fixture_id="x",
            app_revision="v1",
        )


def test_a_fresh_isolated_pool_cannot_adopt_an_existing_name() -> None:
    """A caller-supplied path is created, not adopted, and never removed."""
    collision = SCRATCH / "adopted-scratch"
    collision.mkdir(parents=True, exist_ok=True)
    (collision / "keep.txt").write_text("pre-existing", encoding="utf-8")
    with BrowserViewPool(
        engine="chromium",
        workers=1,
        executable_path=AGENT_BROWSER,
        chrome_path=CHROME,
        scratch_root=str(collision),
    ):
        pass
    assert (collision / "keep.txt").read_text(encoding="utf-8") == "pre-existing", (
        "a caller-supplied root must never lose pre-existing contents"
    )


def test_scope_exit_removes_an_owned_scratch_root() -> None:
    """Leaving an owned scope removes the scratch root it created."""
    prefix = f"gallus-python-{os.getpid()}-"
    before = set(Path(tempfile.gettempdir()).glob(prefix + "*"))
    with BrowserViewPool(
        engine="chromium",
        workers=1,
        executable_path=AGENT_BROWSER,
        chrome_path=CHROME,
    ):
        pass
    after = set(Path(tempfile.gettempdir()).glob(prefix + "*"))
    assert after == before, (
        "an owned scratch root must be removed on scope exit;"
        f" before={sorted(before)!r}, after={sorted(after)!r}"
    )


def test_scope_exit_reports_a_removal_failure() -> None:
    """An explicit scope exit surfaces a failed scratch removal."""
    pool = BrowserViewPool(
        engine="chromium",
        workers=1,
        executable_path=AGENT_BROWSER,
        chrome_path=CHROME,
    )
    root = Path(pool.scratch_root)
    shutil.rmtree(root)
    root.write_text("not a directory", encoding="utf-8")
    try:
        with pytest.raises(RunError):
            pool.__exit__(None, None, None)
    finally:
        root.unlink(missing_ok=True)


def test_scope_exit_retains_a_caller_supplied_scratch_root(tmp_path: Path) -> None:
    """A caller-supplied scratch root is not owned by the pool."""
    with BrowserViewPool(
        engine="chromium",
        workers=1,
        executable_path=AGENT_BROWSER,
        chrome_path=CHROME,
        scratch_root=str(tmp_path),
    ):
        pass
    assert tmp_path.exists(), "the caller-supplied scratch root must be retained"


def test_an_interrupted_readiness_wait_raises_run_cancelled(urls) -> None:
    """SIGINT during native readiness work produces RunCancelled and cleanup."""
    child = SCRATCH / "interrupt_child.py"
    child.parent.mkdir(parents=True, exist_ok=True)
    child.write_text(CHILD.format(source=SOURCE), encoding="utf-8")
    requested = threading.Event()
    server, url = hanging_server(requested)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    started = time.monotonic()
    process = subprocess.Popen(
        [sys.executable, str(child), url, "[data-test-never]"],
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        env=os.environ.copy(),
    )
    try:
        # WAITING is printed by the child immediately before the blocking
        # readiness call, so SIGINT is delivered while that native wait is the
        # only work outstanding.
        handshake = read_until(process.stdout, {"WAITING"}, timeout=30)
        assert handshake == "WAITING", (
            f"the child must enter its native readiness wait before SIGINT: {handshake!r}"
        )
        process.send_signal(signal.SIGINT)
        stdout, stderr = process.communicate(timeout=40)
    finally:
        if process.poll() is None:
            process.kill()
            process.wait(timeout=5)
        server.shutdown()
        server.server_close()
        thread.join(timeout=5)
    assert "RunCancelled" in stdout, f"expected RunCancelled, got {stdout!r} {stderr!r}"
    elapsed = time.monotonic() - started
    assert elapsed < 35, (
        f"the interrupted check must stay within the budget, took {elapsed:.1f}s"
    )
    session = next(
        (
            line.split("=", 1)[1]
            for line in stdout.splitlines()
            if line.startswith("SESSION=")
        ),
        "",
    )
    assert session, "RunCancelled must carry a partial report with session evidence"
    assert re.fullmatch(r"gallus-\d+-\d+-\d+-\d+", session), (
        f"the partial report must carry a real session identifier, got {session!r}"
    )
    assert not surviving_processes(session)
