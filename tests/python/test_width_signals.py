"""Signal-boundary checks for the Python width pool.

The pre-lease test pauses the native supervisor inside its first lease
`mkdirat`, so a Python interrupt arrives before any lease evidence is
published. The custom-handler test proves a signal handler's own exception
type and message survive the cancellation path instead of being replaced by
`RunCancelled`.
"""

from __future__ import annotations

import os
import shutil
import signal
import subprocess
import sys
import time
from pathlib import Path

import pytest
from conftest import CHROME, SOURCE
from interrupt_support import wait_for_path
from readiness_run import (
    InterruptOutcome,
    ReadyChildOptions,
    assert_followup_passed,
    assert_no_survivors,
    run_ready_child,
)

PRE_LEASE_CHILD = """\
import sys
import time
from pathlib import Path
import gallus

marker, scratch, executable, chrome = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4]
source = {source!r}
contract = gallus.Contract.from_galen(source)
scenario = gallus.Scenario(
    url="http://127.0.0.1:9/never.html",
    ready_selector="[data-test-never]",
    fixture_id="pre-lease",
    app_revision="width-v1",
)
pool = gallus.BrowserViewPool(
    engine="chromium",
    workers=1,
    executable_path=executable,
    chrome_path=chrome,
    scratch_root=scratch,
)
with pool:
    Path(marker).write_text("ready", encoding="utf-8")
    try:
        pool.check(
            scenario=scenario,
            contract=contract,
            viewport=gallus.Viewport(width=1280, height=800, dpr=1.0),
        )
    except gallus.RunCancelled as error:
        print("CANCELLED_AT=%.6f" % time.monotonic(), flush=True)
        print("TYPE=" + type(error).__name__, flush=True)
        report = getattr(error, "report", None)
        print("REPORT_NONE=" + ("1" if report is None else "0"), flush=True)
        if report is not None:
            evidence = report.evidence or {{}}
            print("SESSION=" + str(evidence.get("session")), flush=True)
    except BaseException as error:
        print("OTHER_TYPE=" + type(error).__name__, flush=True)
        print("OTHER_MESSAGE=" + str(error), flush=True)
    else:
        print("RETURNED", flush=True)
"""

CUSTOM_SIGNAL_CHILD = """\
import os
import signal
import sys
import time
import gallus

source = {source!r}
url, ready, control_url = sys.argv[1], sys.argv[2], sys.argv[3]
contract = gallus.Contract.from_galen(source)
scenario = gallus.Scenario(
    url=url, ready_selector=ready, fixture_id="custom-signal", app_revision="width-v1"
)

def interrupt(_signum, _frame):
    raise RuntimeError("custom-signal-handler-message")

signal.signal(signal.SIGINT, interrupt)
with gallus.BrowserViewPool(
    engine="chromium",
    workers=1,
    executable_path=os.environ["GALLUS_AGENT_BROWSER"],
    chrome_path=os.environ["GALLUS_CHROME"],
    scratch_root=os.environ["GALLUS_SCRATCH"],
) as pool:
    print("READY", flush=True)
    try:
        pool.check(
            scenario=scenario,
            contract=contract,
            viewport=gallus.Viewport(width=1280, height=800, dpr=1.0),
        )
    except gallus.RunCancelled as error:
        print("RUN_CANCELLED=" + type(error).__name__, flush=True)
    except RuntimeError as error:
        print("ERROR_TYPE=" + type(error).__name__, flush=True)
        print("ERROR_MESSAGE=" + str(error), flush=True)
        report = getattr(error, "report", None)
        if report is None:
            print("REPORT_NONE=1", flush=True)
        else:
            evidence = report.evidence or {{}}
            print("REPORT_SESSION=" + str(evidence.get("session")), flush=True)
    else:
        print("RETURNED", flush=True)

with gallus.BrowserViewPool(
    engine="chromium",
    workers=1,
    executable_path=os.environ["GALLUS_AGENT_BROWSER"],
    chrome_path=os.environ["GALLUS_CHROME"],
    scratch_root=os.environ["GALLUS_SCRATCH"],
) as pool:
    follow = pool.check(
        scenario=gallus.Scenario(
            url=control_url,
            ready_selector="[data-test-ready]",
            fixture_id="follow-up",
            app_revision="width-v1",
        ),
        contract=contract,
        viewport=gallus.Viewport(width=1280, height=800, dpr=1.0),
    )
print("FOLLOWUP=" + follow.status, flush=True)
"""


def _read_trace(trace_path: Path) -> str:
    """Reads the partial strace output, tolerating its absence."""
    try:
        return trace_path.read_text(encoding="utf-8", errors="replace")
    except FileNotFoundError:
        return ""


def _is_blocked_lease_line(line: str) -> bool:
    """Reports whether a trace line is a partial lease mkdirat entry."""
    if "mkdirat(" not in line:
        return False
    if "case-" not in line:
        return False
    return ") = " not in line


def _blocked_lease_line(contents: str) -> str | None:
    """Returns the first partial mkdirat line naming a case directory."""
    for line in contents.splitlines():
        if _is_blocked_lease_line(line):
            return line
    return None


def wait_for_blocked_lease(trace_path: Path, timeout: float) -> str:
    """Waits for a partial trace line proving the lease mkdirat is delayed."""
    deadline = time.monotonic() + timeout
    contents = ""
    while time.monotonic() < deadline:
        contents = _read_trace(trace_path)
        blocked = _blocked_lease_line(contents)
        if blocked is not None:
            return blocked
        time.sleep(0.005)
    raise AssertionError(
        f"the supervisor did not reach the delayed lease mkdirat; trace={contents!r}"
    )


def traced_child_pid(strace_pid: int, timeout: float) -> int:
    """Returns the process identifier of strace's traced child."""
    children = Path(f"/proc/{strace_pid}/task/{strace_pid}/children")
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        try:
            values = children.read_text(encoding="utf-8").split()
        except OSError:
            values = []
        if values:
            return int(values[0])
        time.sleep(0.01)
    raise AssertionError(f"strace process {strace_pid} has no traced child")


def _pre_lease_command(tmp_path: Path) -> tuple[list[str], Path, Path]:
    """Builds the traced pre-lease command and returns its scratch and marker."""
    child = tmp_path / "pre_lease_child.py"
    child.write_text(PRE_LEASE_CHILD.format(source=SOURCE), encoding="utf-8")
    scratch = tmp_path / "scratch"
    scratch.mkdir()
    marker = tmp_path / "ready.marker"
    trace = tmp_path / "trace.log"
    dummy = tmp_path / "dummy-agent-browser"
    dummy.write_text("#!/bin/sh\nexit 0\n", encoding="utf-8")
    dummy.chmod(0o755)
    command = [
        "strace",
        "--kill-on-exit",
        "-f",
        "-s",
        "256",
        "-o",
        str(trace),
        "-e",
        "trace=mkdirat",
        "-e",
        "inject=mkdirat:delay_enter=1000000",
        sys.executable,
        str(child),
        str(marker),
        str(scratch),
        str(dummy),
        CHROME,
    ]
    return command, scratch, marker


def _assert_pre_lease_output(stdout: str, stderr: str, elapsed: float) -> None:
    """Asserts the pre-lease SIGINT returned a reportless prompt cancellation."""
    assert "TYPE=RunCancelled" in stdout, (
        "a pre-lease interrupt must raise RunCancelled:"
        f" {stdout!r} {stderr!r}"
    )
    assert "REPORT_NONE=1" in stdout, (
        "a pre-lease interrupt must not invent a partial report:"
        f" {stdout!r} {stderr!r}"
    )
    assert "SESSION=" not in stdout, (
        f"a pre-lease interrupt must not report a session: {stdout!r}"
    )
    assert "RETURNED" not in stdout and "OTHER_TYPE=" not in stdout, (
        f"the pre-lease interrupt must not return or surface another error: {stdout!r}"
    )
    assert elapsed < 2.0, (
        f"RunCancelled must reach Python promptly before lease evidence, took {elapsed:.3f}s"
    )


def test_a_pre_lease_interrupt_reports_no_invented_session(tmp_path: Path) -> None:
    """SIGINT before lease evidence is published returns RunCancelled promptly."""
    if shutil.which("strace") is None:
        pytest.skip("strace is not installed")
    command, scratch, marker = _pre_lease_command(tmp_path)
    trace = tmp_path / "trace.log"
    environment = os.environ.copy()
    environment["PYTHONDONTWRITEBYTECODE"] = "1"
    process = subprocess.Popen(
        command,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        env=environment,
    )
    try:
        assert wait_for_path(marker, 90), (
            "the child must construct the pool and report ready before SIGINT"
        )
        blocked_line = wait_for_blocked_lease(trace, 30)
        assert "case-" in blocked_line, (
            f"the delayed lease mkdirat must name the case directory: {blocked_line!r}"
        )
        child_pid = traced_child_pid(process.pid, 10)
        signalled_at = time.monotonic()
        os.kill(child_pid, signal.SIGINT)
        stdout, stderr = process.communicate(timeout=90)
    finally:
        if process.poll() is None:
            process.kill()
            process.wait(timeout=5)
    assert process.returncode == 0, (
        f"the traced child must exit normally: {stdout!r} {stderr!r}"
    )
    cancelled_lines = [
        line for line in stdout.splitlines() if line.startswith("CANCELLED_AT=")
    ]
    assert cancelled_lines, f"the child must record RunCancelled time: {stdout!r}"
    elapsed = float(cancelled_lines[0].split("=", 1)[1]) - signalled_at
    _assert_pre_lease_output(stdout, stderr, elapsed)
    leftovers = list(scratch.iterdir())
    assert not leftovers, (
        f"the started run must clean up its lease directories: {leftovers!r}"
    )


def _assert_custom_signal_preserved(outcome: InterruptOutcome) -> None:
    """Asserts a custom handler error kept its type, message and partial report."""
    stdout, stderr = outcome.stdout, outcome.stderr
    assert outcome.returncode == 0, (
        f"the child must exit normally: {stdout!r} {stderr!r}"
    )
    assert "ERROR_TYPE=RuntimeError" in stdout, (
        "a custom signal handler's exception type must be preserved:"
        f" {stdout!r} {stderr!r}"
    )
    assert "ERROR_MESSAGE=custom-signal-handler-message" in stdout, (
        "a custom signal handler's exception message must be preserved:"
        f" {stdout!r} {stderr!r}"
    )
    assert "RUN_CANCELLED=" not in stdout, (
        f"a custom handler error must not be replaced by RunCancelled: {stdout!r}"
    )
    sessions = [
        line.split("=", 1)[1]
        for line in stdout.splitlines()
        if line.startswith("REPORT_SESSION=")
    ]
    assert sessions == [outcome.session], (
        "the preserved exception must carry the interrupted invocation's session:"
        f" expected {[outcome.session]!r}, got {sessions!r}; stdout={stdout!r}"
    )
    assert "REPORT_NONE=1" not in stdout, (
        f"the started run must attach its partial report: {stdout!r}"
    )


def test_a_custom_signal_handler_keeps_its_exception_type_and_message(
    tmp_path: Path,
) -> None:
    """A non-KeyboardInterrupt handler error is preserved with its report."""
    outcome = run_ready_child(
        tmp_path,
        CUSTOM_SIGNAL_CHILD,
        ReadyChildOptions(child_name="custom_signal_child.py"),
    )
    _assert_custom_signal_preserved(outcome)
    assert_no_survivors(outcome, "the interrupted case")
    assert_followup_passed(outcome, "a clean follow-up case after verified cleanup")
