"""Shared harness for SIGINT-readiness child-process tests.

The isolation, signal-boundary and real-readiness tests all launch a Python
child with a wrapper, wait for a positive readiness marker, open verified
process handles, send SIGINT and then assert the prompt cancellation and
cleanup evidence. This module owns that shared launch, signal, evidence and
cleanup sequence so each test stays focused on its distinct contract.
"""

from __future__ import annotations

import os
import re
import signal
import subprocess
import sys
import threading
import time
from dataclasses import dataclass
from pathlib import Path

from conftest import AGENT_BROWSER, SOURCE
from interrupt_support import (
    hanging_server,
    process_session,
    readiness_wrapper,
    surviving_processes,
    wait_for_path,
)
from process_handles import (
    kill_process,
    open_marker_process,
    process_exited,
    wait_for_process_exit,
)
from real_readiness import forwarding_readiness_wrapper, forwarding_wrapper_log

SESSION_PATTERN = r"gallus-\d+-\d+-\d+-\d+"
PROMPT_CANCEL_LIMIT = 2.0


@dataclass(frozen=True)
class ReadyChildOptions:
    """How one readiness child is launched and checked before SIGINT."""

    child_name: str = "ready_child.py"
    wrapper_kind: str = "ready"
    pre_signal_survivor_message: str | None = None


@dataclass
class InterruptOutcome:
    """Evidence captured from one interrupted readiness child."""

    stdout: str
    stderr: str
    session: str
    signalled_at: float
    survivors_after: str | None
    returncode: int


def _prepare_wrapper(
    tmp_path: Path, wrapper_kind: str
) -> tuple[Path, Path, tuple[Path, ...]]:
    """Writes the selected wrapper and returns its wait and handle markers.

    The first handle marker always identifies the process that carries the
    case session; the wait marker is the marker the test waits for before
    signalling.
    """
    if wrapper_kind == "forwarding":
        wrapper, wrapper_marker, real_marker, ready_marker = (
            forwarding_readiness_wrapper(
                tmp_path, AGENT_BROWSER, require_request_evidence=True
            )
        )
        return wrapper, ready_marker, (real_marker, wrapper_marker)
    if wrapper_kind == "ready":
        wrapper, marker, survivor_file = readiness_wrapper(tmp_path, AGENT_BROWSER)
        return wrapper, marker, (marker, survivor_file)
    raise ValueError(f"unknown wrapper kind {wrapper_kind!r}")


class _ReadyChildRun:
    """One launched readiness child and its owned cleanup resources."""

    def __init__(
        self,
        tmp_path: Path,
        child_source: str,
        options: ReadyChildOptions,
    ) -> None:
        self.tmp_path = tmp_path
        self.options = options
        child = tmp_path / options.child_name
        child.write_text(child_source.format(source=SOURCE), encoding="utf-8")
        self.wrapper, self.wait_marker, self.handle_markers = _prepare_wrapper(
            tmp_path, options.wrapper_kind
        )
        self.session = ""
        self.signalled_at = 0.0
        self.handles: list[int | None] = []
        requested = threading.Event()
        self.server, url = hanging_server(requested)
        control_url = url.replace("/never.html", "/control.html")
        self.thread = threading.Thread(target=self.server.serve_forever, daemon=True)
        self.thread.start()
        environment = os.environ.copy()
        environment["GALLUS_AGENT_BROWSER"] = str(self.wrapper)
        try:
            self.process = subprocess.Popen(
                [sys.executable, str(child), url, "[data-test-never]", control_url],
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                text=True,
                env=environment,
            )
        except BaseException:
            self.server.shutdown()
            self.server.server_close()
            self.thread.join()
            raise

    def wait_ready(self) -> None:
        """Waits for readiness and opens verified handles to every process."""
        assert wait_for_path(self.wait_marker, 90), (
            "the readiness wait must be positively recorded as in flight"
            " before SIGINT"
        )
        pids = [self._open_handle(marker) for marker in self.handle_markers]
        if self.options.wrapper_kind == "forwarding":
            self._assert_forwarded(pids)
        self.session = process_session(str(pids[0]))
        assert re.fullmatch(SESSION_PATTERN, self.session), (
            f"the readiness process must carry a real session, got {self.session!r}"
        )
        message = self.options.pre_signal_survivor_message
        if message is not None:
            assert surviving_processes(self.session), message

    def _open_handle(self, marker: Path) -> int:
        """Opens and validates the live process described by a marker."""
        pid, handle = open_marker_process(marker)
        self.handles.append(handle)
        assert handle is not None, (
            f"the marker process {pid} from {marker.name} must be alive"
            " before SIGINT"
        )
        assert not process_exited(handle), (
            f"the marker process {pid} must be alive immediately before SIGINT"
        )
        return pid

    def _assert_forwarded(self, pids: list[int]) -> None:
        """Checks the forwarded CLI is a separate logged process."""
        assert pids[0] != pids[-1], (
            "the real readiness wait must be a separate forwarded CLI process"
        )
        assert "REAL_READINESS" in forwarding_wrapper_log(self.tmp_path).read_text(
            encoding="utf-8"
        ), "the wrapper must log that the real readiness wait was observed"

    def interrupt(self) -> tuple[str, str, str | None]:
        """Sends SIGINT and returns the child output and survivor scan."""
        self.signalled_at = time.monotonic()
        self.process.send_signal(signal.SIGINT)
        stdout, stderr = self.process.communicate(timeout=90)
        for handle in self.handles:
            assert wait_for_process_exit(handle, 10), (
                "each readiness process handle must report exit before fallback"
                " cleanup"
            )
        return stdout, stderr, surviving_processes(self.session)

    def cleanup(self) -> None:
        """Kills remaining processes and stops the fixture server."""
        if self.process.poll() is None:
            self.process.kill()
            self.process.wait(timeout=5)
        for handle in self.handles:
            kill_process(handle)
        self.server.shutdown()
        self.server.server_close()
        self.thread.join(timeout=5)

    def outcome(
        self,
        stdout: str,
        stderr: str,
        survivors_after: str | None,
    ) -> InterruptOutcome:
        """Builds the evidence record for these collected results."""
        return InterruptOutcome(
            stdout=stdout,
            stderr=stderr,
            session=self.session,
            signalled_at=self.signalled_at,
            survivors_after=survivors_after,
            returncode=self.process.returncode or 0,
        )


def run_ready_child(
    tmp_path: Path,
    child_source: str,
    options: ReadyChildOptions | None = None,
) -> InterruptOutcome:
    """Launches a child, interrupts its readiness wait and cleans up.

    The cleanup path always runs even when an assertion inside this function
    fails, and the outcome is returned only after every process handle reports
    exit and the survivor scan has completed.
    """
    run = _ReadyChildRun(tmp_path, child_source, options or ReadyChildOptions())
    try:
        run.wait_ready()
        stdout, stderr, survivors_after = run.interrupt()
    finally:
        run.cleanup()
    return run.outcome(stdout, stderr, survivors_after)


def _cancelled_at(stdout: str) -> float:
    """Parses the child's recorded RunCancelled timestamp."""
    lines = [
        line for line in stdout.splitlines() if line.startswith("CANCELLED_AT=")
    ]
    assert lines, f"the child must record when RunCancelled was raised: {stdout!r}"
    return float(lines[0].split("=", 1)[1])


def _reported_sessions(stdout: str) -> list[str]:
    """Returns every session the child reported for a partial result."""
    return [
        line.split("=", 1)[1]
        for line in stdout.splitlines()
        if line.startswith("SESSION=")
    ]


def assert_prompt_run_cancelled(outcome: InterruptOutcome) -> None:
    """Asserts RunCancelled arrived promptly with the interrupted session."""
    assert "RunCancelled" in outcome.stdout, (
        "a confirmed-readiness interrupt must raise RunCancelled:"
        f" {outcome.stdout!r} {outcome.stderr!r}"
    )
    elapsed = _cancelled_at(outcome.stdout) - outcome.signalled_at
    assert elapsed < PROMPT_CANCEL_LIMIT, (
        f"RunCancelled must reach Python promptly after SIGINT, took {elapsed:.3f}s"
    )
    sessions = _reported_sessions(outcome.stdout)
    assert sessions, (
        "RunCancelled must carry a partial report with a session:"
        f" {outcome.stdout!r}"
    )
    assert re.fullmatch(SESSION_PATTERN, sessions[0]), (
        f"the partial report must carry a real session, got {sessions[0]!r}"
    )
    assert sessions[0] == outcome.session, (
        "the partial report must carry the interrupted invocation's session:"
        f" expected {outcome.session!r}, got {sessions[0]!r}"
    )


def assert_no_survivors(outcome: InterruptOutcome, context: str) -> None:
    """Asserts the interrupted case left no surviving owned process."""
    assert outcome.survivors_after is not None, "the survivor check must have run"
    assert not outcome.survivors_after, (
        f"{context} must leave no surviving owned process: {outcome.survivors_after}"
    )


def assert_followup_passed(outcome: InterruptOutcome, context: str) -> None:
    """Asserts a follow-up case passed after verified cleanup."""
    assert "FOLLOWUP=passed" in outcome.stdout, (
        f"{context} must pass after verified cleanup:"
        f" {outcome.stdout!r} {outcome.stderr!r}"
    )
