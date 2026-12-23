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
    hanging_server,
    kill_pid,
    readiness_wrapper,
    surviving_processes,
    wait_for_path,
    wrapper_log,
)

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
    for line in stdout.splitlines():
        if line.startswith(prefix):
            return line[len(prefix) :]
    return None


def _number(stdout: str, prefix: str) -> float:
    value = _line(stdout, prefix)
    assert value is not None, f"the child never printed {prefix}: {stdout!r}"
    return float(value)


def _log_number(log_text: str, prefix: str) -> float:
    for line in log_text.splitlines():
        if line.startswith(prefix):
            return float(line[len(prefix) :].strip())
    raise AssertionError(f"the wrapper log never recorded {prefix}: {log_text!r}")


def _interrupt(
    tmp_path: Path, child_source: str, close_delay: float = 0.0
) -> tuple[str, str, str, float, str]:
    child = tmp_path / "lifecycle_child.py"
    child.write_text(child_source.format(source=SOURCE), encoding="utf-8")
    wrapper, marker, survivor_file = readiness_wrapper(
        tmp_path, AGENT_BROWSER, close_delay=close_delay
    )
    requested = threading.Event()
    server, url = hanging_server(requested)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    environment = os.environ.copy()
    environment["GALLUS_AGENT_BROWSER"] = str(wrapper)
    process = subprocess.Popen(
        [sys.executable, str(child), url, "[data-test-never]"],
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        env=environment,
    )
    wrapper_pid: int | None = None
    survivor_pid: int | None = None
    signalled_at = time.monotonic()
    try:
        assert wait_for_path(marker, 90), (
            "the readiness wait must be positively recorded as in flight before SIGINT"
        )
        wrapper_pid = int(marker.read_text(encoding="utf-8").strip())
        survivor_pid = int(survivor_file.read_text(encoding="utf-8").strip())
        signalled_at = time.monotonic()
        process.send_signal(signal.SIGINT)
        stdout, stderr = process.communicate(timeout=90)
        session = _line(stdout, "SESSION=") or ""
        survivors = surviving_processes(session) if session else ""
        log_text = wrapper_log(tmp_path).read_text(encoding="utf-8")
    finally:
        if process.poll() is None:
            process.kill()
            process.wait(timeout=5)
        if survivor_pid is not None:
            kill_pid(survivor_pid)
        if wrapper_pid is not None:
            kill_pid(wrapper_pid)
        server.shutdown()
        server.server_close()
        thread.join(timeout=5)
    assert "Traceback" not in stderr, f"the child must not fail: {stderr!r}"
    return stdout, stderr, survivors, signalled_at, log_text


def _check_after_close(pool: BrowserViewPool) -> None:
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


def test_close_waits_for_verified_cleanup_before_removing_scratch(
    tmp_path: Path,
) -> None:
    """Context exit returns only after verified cleanup removed the root."""
    # Keep the delay well inside the cancelled-close wait budget, which is
    # half of the one-second close grace, so the wrapper can forward the real
    # close before the process runner terminates it.
    stdout, stderr, survivors, signalled_at, log_text = _interrupt(
        tmp_path, CLOSE_CHILD, close_delay=0.05
    )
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
    assert _line(stdout, "ROOT_DURING=") == "1", (
        f"the scratch root must exist while the case is still in flight: {stdout!r}"
    )
    assert "ROOT_AFTER_CLOSE=1" in log_text, (
        "the owned scratch root must still exist while cleanup closes the session: "
        f"{log_text!r}"
    )
    close_end = _log_number(log_text, "CLOSE_END ")
    closed_at = _number(stdout, "CLOSED_AT=")
    assert closed_at >= close_end - 0.05, (
        "context exit must return only after the supervisor's verified cleanup "
        f"finished: closed_at={closed_at:.6f}, close_end={close_end:.6f}"
    )
    assert _line(stdout, "ROOT_AFTER=") == "0", (
        f"the owned scratch root must be removed after close returns: {stdout!r}"
    )
    assert not survivors, (
        f"the cancelled case must leave no surviving owned process: {survivors}"
    )


def test_drop_waits_for_an_outstanding_supervisor(tmp_path: Path) -> None:
    """Dropping a pool with an outstanding run waits for its cleanup."""
    stdout, stderr, survivors, signalled_at, log_text = _interrupt(
        tmp_path, DROP_CHILD, close_delay=0.05
    )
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
    assert "BEFORE_DROP" in stdout, (
        f"the child must reach the drop point: {stdout!r} {stderr!r}"
    )
    close_end = _log_number(log_text, "CLOSE_END ")
    dropped_at = _number(stdout, "DROPPED_AT=")
    assert dropped_at >= close_end - 0.05, (
        "dropping the pool must wait for the supervisor's cleanup: "
        f"dropped_at={dropped_at:.6f}, close_end={close_end:.6f}"
    )
    assert _line(stdout, "CASE_DIRS=") == "0", (
        f"the supervisor must remove its case directory before drop returns: {stdout!r}"
    )
    assert not survivors, (
        f"the drained supervisor must leave no surviving owned process: {survivors}"
    )
