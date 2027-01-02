"""Pool lifecycle checks for close, context exit, and drop.

These tests start their own child processes so shutdown paths can be observed
without sharing state with the live width module. They prove that a closed
pool rejects new checks, that ``close()`` and ``__exit__`` wait for verified
cleanup before removing an owned scratch root, and that dropping a pool waits
for an outstanding supervisor.
"""

from __future__ import annotations

import os
import re
import signal
import subprocess
import sys
import threading
import time
from pathlib import Path

import pytest
from conftest import AGENT_BROWSER, CHROME, SOURCE
from gallus import BrowserViewPool, Contract, RunError, Scenario, Viewport
from interrupt_support import (
    close_gate_path,
    close_started_path,
    hanging_server,
    process_session,
    readiness_wrapper,
    surviving_processes,
    wait_for_path,
    wrapper_log,
)
from process_handles import kill_process, open_marker_process, process_exited
from readiness_run import SESSION_PATTERN

CLOSE_CHILD = """\
import os
import sys
import time
import gallus

source = {source!r}
url, ready = sys.argv[1], sys.argv[2]
contract = gallus.Contract.from_galen(source)
scenario = gallus.Scenario(
    url=url, ready_selector=ready, fixture_id="lifecycle", app_revision="width-v1"
)
pool = gallus.BrowserViewPool(
    engine="chromium",
    workers=1,
    executable_path=os.environ["GALLUS_AGENT_BROWSER"],
    chrome_path=os.environ["GALLUS_CHROME"],
)
root = pool.scratch_root
print("ROOT=" + root, flush=True)
print("READY", flush=True)
with pool:
    try:
        pool.check(
            scenario=scenario,
            contract=contract,
            viewport=gallus.Viewport(width=1280, height=800, dpr=1.0),
        )
    except gallus.RunCancelled as error:
        print("CANCELLED_AT=%.6f" % time.monotonic(), flush=True)
        print("CANCELLED_TYPE=" + type(error).__name__, flush=True)
        print("ROOT_DURING=" + ("1" if os.path.isdir(root) else "0"), flush=True)
        report = getattr(error, "report", None)
        evidence = report.evidence if report is not None else None
        session = (evidence or {{}}).get("session")
        print("SESSION=" + (session or ""), flush=True)
    with open(os.environ["GALLUS_LIFECYCLE_ENTER"], "w", encoding="utf-8") as handle:
        handle.write("close")
print("CLOSED_AT=%.6f" % time.monotonic(), flush=True)
print("ROOT_AFTER=" + ("1" if os.path.isdir(root) else "0"), flush=True)
"""

DROP_CHILD = """\
import os
import sys
import time
import gallus

source = {source!r}
url, ready = sys.argv[1], sys.argv[2]
contract = gallus.Contract.from_galen(source)
scenario = gallus.Scenario(
    url=url, ready_selector=ready, fixture_id="lifecycle", app_revision="width-v1"
)
pool = gallus.BrowserViewPool(
    engine="chromium",
    workers=1,
    executable_path=os.environ["GALLUS_AGENT_BROWSER"],
    chrome_path=os.environ["GALLUS_CHROME"],
)
root = pool.scratch_root
print("ROOT=" + root, flush=True)
print("READY", flush=True)
try:
    pool.check(
        scenario=scenario,
        contract=contract,
        viewport=gallus.Viewport(width=1280, height=800, dpr=1.0),
    )
except gallus.RunCancelled as error:
    print("CANCELLED_AT=%.6f" % time.monotonic(), flush=True)
    print("CANCELLED_TYPE=" + type(error).__name__, flush=True)
    report = getattr(error, "report", None)
    evidence = report.evidence if report is not None else None
    session = (evidence or {{}}).get("session")
    print("SESSION=" + (session or ""), flush=True)
print("BEFORE_DROP", flush=True)
with open(os.environ["GALLUS_LIFECYCLE_ENTER"], "w", encoding="utf-8") as handle:
    handle.write("drop")
del pool
print("DROPPED_AT=%.6f" % time.monotonic(), flush=True)
case_dirs = (
    [name for name in os.listdir(root) if name.startswith("case-")]
    if os.path.isdir(root)
    else []
)
print("CASE_DIRS=" + str(len(case_dirs)), flush=True)
import shutil
shutil.rmtree(root, ignore_errors=True)
"""


def _line(stdout: str, prefix: str) -> str | None:
    """Return the first child output line beginning with ``prefix``."""
    for line in stdout.splitlines():
        if line.startswith(prefix):
            return line[len(prefix) :]
    return None


def _number(stdout: str, prefix: str) -> float:
    """Parse the numeric child output line beginning with ``prefix``."""
    value = _line(stdout, prefix)
    assert value is not None, f"the child never printed {prefix}: {stdout!r}"
    return float(value)


class _LifecycleRun:
    """State for one lifecycle child launch and its owned cleanup handles."""

    def __init__(self, tmp_path: Path, child_source: str, hold_close: bool) -> None:
        self.tmp_path = tmp_path
        self.hold_close = hold_close
        self.child = tmp_path / "lifecycle_child.py"
        self.child.write_text(child_source.format(source=SOURCE), encoding="utf-8")
        self.gate = close_gate_path(tmp_path) if hold_close else None
        self.enter_marker = tmp_path / "child.enter"
        self.wrapper, self.marker, self.survivor_file = readiness_wrapper(
            tmp_path, AGENT_BROWSER, close_gate=self.gate
        )
        self.requested = threading.Event()
        self.server, self.url = hanging_server(self.requested)
        self.thread = threading.Thread(target=self.server.serve_forever, daemon=True)
        self.handles: list[int | None] = []
        self.process: subprocess.Popen[str] | None = None

    def start(self) -> None:
        """Starts the fixture server and the lifecycle child under the wrapper."""
        self.thread.start()
        environment = os.environ.copy()
        environment["GALLUS_AGENT_BROWSER"] = str(self.wrapper)
        environment["GALLUS_LIFECYCLE_ENTER"] = str(self.enter_marker)
        self.process = subprocess.Popen(
            [sys.executable, str(self.child), self.url, "[data-test-never]"],
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            env=environment,
        )


def _hold_close_gate(run: _LifecycleRun) -> float | None:
    """Holds the gated close until the child reaches its close/drop call."""
    assert run.gate is not None and run.process is not None, (
        "the close-gated run must hold both a gate file and a running child process"
    )
    close_marker = close_started_path(run.tmp_path)
    assert wait_for_path(close_marker, 90), (
        "the gated close must run before the test releases it"
    )
    _, close_handle = open_marker_process(close_marker)
    run.handles.append(close_handle)
    assert wait_for_path(run.enter_marker, 90), (
        "the child must reach its close or drop call before the gate releases"
    )
    released_at: float | None = None
    try:
        run.process.wait(timeout=0.05)
    except subprocess.TimeoutExpired:
        released_at = time.monotonic()
    else:
        if not process_exited(close_handle):
            raise AssertionError(
                "context exit or drop must not return while close cleanup is held"
            )
        # The runner killed the held close process at the cancellation cap.
    run.gate.write_text("release", encoding="utf-8")
    return released_at


def _interrupt(
    tmp_path: Path, child_source: str, hold_close: bool = False
) -> tuple[str, str, str, float, str, float | None]:
    """Run a child, SIGINT it during readiness, and report its cleanup evidence."""
    run = _LifecycleRun(tmp_path, child_source, hold_close)
    run.start()
    process = run.process
    assert process is not None, "the lifecycle child process must have started"
    signalled_at = time.monotonic()
    released_at: float | None = None
    try:
        assert wait_for_path(run.marker, 90), (
            "the readiness wait must be positively recorded as in flight before SIGINT"
        )
        wrapper_pid, wrapper_handle = open_marker_process(run.marker)
        _, survivor_handle = open_marker_process(run.survivor_file)
        run.handles.extend([survivor_handle, wrapper_handle])
        observed_session = process_session(str(wrapper_pid))
        assert re.fullmatch(SESSION_PATTERN, observed_session), (
            f"the readiness process must expose its real session: {observed_session!r}"
        )
        signalled_at = time.monotonic()
        process.send_signal(signal.SIGINT)
        if run.gate is not None:
            released_at = _hold_close_gate(run)
        stdout, stderr = process.communicate(timeout=90)
        session = _line(stdout, "SESSION=") or ""
        assert session == observed_session, (
            f"the partial report session {session!r} must match {observed_session!r}"
        )
        survivors = surviving_processes(observed_session)
        log_text = wrapper_log(tmp_path).read_text(encoding="utf-8")
    finally:
        _cleanup_lifecycle(run)
    assert "Traceback" not in stderr, f"the child must not fail: {stderr!r}"
    return stdout, stderr, survivors, signalled_at, log_text, released_at


def _cleanup_lifecycle(run: _LifecycleRun) -> None:
    """Releases gates, kills process handles and stops the fixture server."""
    if run.gate is not None and not run.gate.exists():
        run.gate.write_text("release", encoding="utf-8")
    if run.process is not None and run.process.poll() is None:
        run.process.kill()
        run.process.wait(timeout=5)
    for handle in reversed(run.handles):
        kill_process(handle)
    run.server.shutdown()
    run.server.server_close()
    run.thread.join(timeout=5)


def _check_after_close(pool: BrowserViewPool) -> None:
    """Assert that a closed pool rejects another check without creating state."""
    contract = Contract.from_galen(SOURCE)
    scenario = Scenario(
        url="http://127.0.0.1:1/never.html",
        ready_selector="[data-test-never]",
        fixture_id="closed",
        app_revision="width-v1",
    )
    with pytest.raises(RunError) as raised:
        pool.check(
            scenario=scenario,
            contract=contract,
            viewport=Viewport(width=1280, height=800, dpr=1.0),
        )
    assert "closed" in str(raised.value), (
        f"a closed pool must reject its checks explicitly: {raised.value}"
    )


def test_check_after_explicit_close_is_rejected(tmp_path: Path) -> None:
    """Closing a pool rejects new checks without starting a case."""
    root = tmp_path / "scratch"
    pool = BrowserViewPool(
        engine="chromium",
        workers=1,
        executable_path=AGENT_BROWSER,
        chrome_path=CHROME,
        scratch_root=str(root),
    )
    pool.close()
    _check_after_close(pool)
    assert list(root.iterdir()) == [], (
        f"a rejected check must not create case state: {list(root.iterdir())!r}"
    )


def test_check_after_scope_exit_is_rejected_without_recreating_scratch() -> None:
    """Leaving the scope rejects checks and never recreates an owned root."""
    pool = BrowserViewPool(
        engine="chromium",
        workers=1,
        executable_path=AGENT_BROWSER,
        chrome_path=CHROME,
    )
    root = Path(pool.scratch_root)
    with pool:
        pass
    assert not root.exists(), f"the owned scratch root must be removed: {root}"
    _check_after_close(pool)
    assert not root.exists(), (
        f"a rejected check must not recreate the removed scratch root: {root}"
    )


def _assert_lifecycle_common(
    result: tuple[str, str, str, float, str, float | None]
) -> tuple[str, str, float | None]:
    """Asserts prompt cancellation and a real session for a lifecycle case."""
    stdout, stderr, survivors, signalled_at, log_text, released_at = result
    assert _line(stdout, "CANCELLED_TYPE=") == "RunCancelled", (
        f"the interrupted case must raise RunCancelled: {stdout!r} {stderr!r}"
    )
    cancelled_at = _number(stdout, "CANCELLED_AT=")
    assert cancelled_at - signalled_at < 2.0, (
        f"RunCancelled must arrive promptly after SIGINT, took "
        f"{cancelled_at - signalled_at:.3f}s"
    )
    session = _line(stdout, "SESSION=") or ""
    assert re.fullmatch(r"gallus-\d+-\d+-\d+-\d+", session), (
        f"the partial report must carry a real session, got {session!r}"
    )
    assert "ROOT_AT_CLOSE=1" in log_text, (
        "the owned scratch root must still exist when cleanup begins closing: "
        f"{log_text!r}"
    )
    assert not survivors, (
        f"the cancelled case must leave no surviving owned process: {survivors}"
    )
    return stdout, stderr, released_at


def test_close_waits_for_verified_cleanup_before_removing_scratch(
    tmp_path: Path,
) -> None:
    """Context exit returns only after verified cleanup removed the root."""
    # The gated close holds supervisor cleanup until the test releases it, so
    # context exit must still be waiting and the owned root must remain.
    stdout, _stderr, released_at = _assert_lifecycle_common(
        _interrupt(tmp_path, CLOSE_CHILD, hold_close=True)
    )
    assert _line(stdout, "ROOT_DURING=") == "1", (
        f"the scratch root must exist while the case is still in flight: {stdout!r}"
    )
    closed_at = _number(stdout, "CLOSED_AT=")
    if released_at is not None:
        assert closed_at >= released_at - 0.05, (
            "context exit must return only after the held cleanup is released: "
            f"closed_at={closed_at:.6f}, released_at={released_at:.6f}"
        )
    assert _line(stdout, "ROOT_AFTER=") == "0", (
        f"the owned scratch root must be removed after close returns: {stdout!r}"
    )


def test_drop_waits_for_an_outstanding_supervisor(tmp_path: Path) -> None:
    """Dropping a pool with an outstanding run waits for its cleanup."""
    stdout, stderr, released_at = _assert_lifecycle_common(
        _interrupt(tmp_path, DROP_CHILD, hold_close=True)
    )
    assert "BEFORE_DROP" in stdout, (
        f"the child must reach the drop point: {stdout!r} {stderr!r}"
    )
    dropped_at = _number(stdout, "DROPPED_AT=")
    if released_at is not None:
        assert dropped_at >= released_at - 0.05, (
            "dropping the pool must wait for the held cleanup to be released: "
            f"dropped_at={dropped_at:.6f}, released_at={released_at:.6f}"
        )
    assert _line(stdout, "CASE_DIRS=") == "0", (
        f"the supervisor must remove its case directory before drop returns: {stdout!r}"
    )
