"""SIGINT interruption of the pinned CLI's real readiness wait.

Unlike the blocked-stand-in checks, the wrapper here forwards every batch to
the pinned agent-browser CLI. It publishes the real CLI process identity only
after the forwarded, closed-stdin readiness batch's serialized `wait` request
is observed written to the daemon socket and the real CLI is sleeping in that
socket wait, so the test can positively establish that the readiness request
itself is in flight before signalling.
"""

from __future__ import annotations

import json
import os
import re
import signal
import subprocess
import sys
import threading
import time
from pathlib import Path

from conftest import AGENT_BROWSER, SOURCE
from interrupt_support import (
    CHILD,
    hanging_server,
    process_session,
    surviving_processes,
    wait_for_path,
)
from process_handles import (
    kill_process,
    open_marker_process,
    process_exited,
    wait_for_process_exit,
)
from real_readiness import (
    forwarding_readiness_wrapper,
    forwarding_wrapper_log,
)

BLOCKING_CLI = """\
#!/usr/bin/env python3
import socket

pair = socket.socketpair()
pair[1].recv(1)
"""


def test_sigint_interrupts_the_real_forwarded_readiness_wait(tmp_path: Path) -> None:
    """SIGINT stops the real CLI readiness wait promptly with a partial report."""
    child = tmp_path / "real_readiness_child.py"
    child.write_text(CHILD.format(source=SOURCE), encoding="utf-8")
    wrapper, wrapper_marker, real_marker, ready_marker = forwarding_readiness_wrapper(
        tmp_path, AGENT_BROWSER, require_request_evidence=True
    )
    requested = threading.Event()
    server, url = hanging_server(requested)
    control_url = url.replace("/never.html", "/control.html")
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    environment = os.environ.copy()
    environment["GALLUS_AGENT_BROWSER"] = str(wrapper)
    process = subprocess.Popen(
        [sys.executable, str(child), url, "[data-test-never]", control_url],
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        env=environment,
    )
    wrapper_pid: int | None = None
    wrapper_handle: int | None = None
    real_pid: int | None = None
    real_handle: int | None = None
    session = ""
    survivors_after: str | None = None
    try:
        assert wait_for_path(ready_marker, 90), (
            "the forwarded real CLI readiness handoff must be fully published"
            " before SIGINT"
        )
        real_pid, real_handle = open_marker_process(real_marker)
        assert real_handle is not None, (
            f"the real readiness CLI process {real_pid} must be alive before SIGINT"
        )
        wrapper_pid, wrapper_handle = open_marker_process(wrapper_marker)
        assert wrapper_handle is not None, (
            f"the forwarding wrapper process {wrapper_pid} must be alive before SIGINT"
        )
        assert real_pid != wrapper_pid, (
            "the real readiness wait must be a separate forwarded CLI process"
        )
        assert not process_exited(real_handle), (
            "the forwarded readiness CLI must be alive immediately before SIGINT"
        )
        assert not process_exited(wrapper_handle), (
            "the forwarding wrapper must be alive immediately before SIGINT"
        )
        assert "REAL_READINESS" in forwarding_wrapper_log(tmp_path).read_text(
            encoding="utf-8"
        ), "the wrapper must log that the real readiness wait was observed"
        session = process_session(str(real_pid))
        assert re.fullmatch(r"gallus-\d+-\d+-\d+-\d+", session), (
            f"the forwarded readiness CLI must carry a real session, got {session!r}"
        )
        assert surviving_processes(session), (
            "the real browser tree for the in-flight readiness wait must exist"
            " before SIGINT"
        )
        signalled_at = time.monotonic()
        process.send_signal(signal.SIGINT)
        stdout, stderr = process.communicate(timeout=90)
        assert wait_for_process_exit(wrapper_handle, 10), (
            "the forwarding wrapper pidfd must report exit before fallback cleanup"
        )
        assert wait_for_process_exit(real_handle, 10), (
            "the real readiness CLI pidfd must report exit before fallback cleanup"
        )
        survivors_after = surviving_processes(session)
    finally:
        if process.poll() is None:
            process.kill()
            process.wait(timeout=5)
        kill_process(real_handle)
        kill_process(wrapper_handle)
        server.shutdown()
        server.server_close()
        thread.join(timeout=5)
    assert "RunCancelled" in stdout, (
        "a real-readiness SIGINT must raise RunCancelled, not return or surface"
        f" a raw interrupt: {stdout!r} {stderr!r}"
    )
    cancelled_lines = [
        line for line in stdout.splitlines() if line.startswith("CANCELLED_AT=")
    ]
    assert cancelled_lines, (
        f"the child must record when RunCancelled was raised: {stdout!r}"
    )
    cancelled_at = float(cancelled_lines[0].split("=", 1)[1])
    elapsed = cancelled_at - signalled_at
    assert elapsed < 2.0, (
        f"RunCancelled must reach Python promptly after SIGINT, took {elapsed:.3f}s"
    )
    sessions = [
        line.split("=", 1)[1]
        for line in stdout.splitlines()
        if line.startswith("SESSION=")
    ]
    assert sessions, f"RunCancelled must carry a partial report with a session: {stdout!r}"
    assert sessions[0] == session, (
        "the partial report must carry the interrupted real invocation's session:"
        f" expected {session!r}, got {sessions[0]!r}"
    )
    assert survivors_after is not None, "the survivor check must have run"
    assert not survivors_after, (
        f"the cancelled real readiness case must leave no survivor: {survivors_after}"
    )
    assert "FOLLOWUP=passed" in stdout, (
        "a clean follow-up case must pass after verified real cleanup:"
        f" {stdout!r} {stderr!r}"
    )


class ReadinessHandoff:
    """Runs one forwarding readiness wrapper and cleans up both processes."""

    def __init__(self, root: Path, fake_cli: Path, gate: Path) -> None:
        self.root = root
        self.wrapper, self.wrapper_marker, self.real_marker, self.ready_marker = (
            forwarding_readiness_wrapper(root, str(fake_cli), publication_gate=gate)
        )
        self.log = forwarding_wrapper_log(root)
        self.process: subprocess.Popen[bytes] | None = None

    def start(self) -> None:
        """Starts the wrapper with one readiness batch on standard input."""
        self.process = subprocess.Popen(
            [sys.executable, str(self.wrapper), "--session", "test", "--namespace", "test"],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            env=os.environ.copy(),
            start_new_session=True,
        )
        assert self.process.stdin is not None, "the wrapper needs a standard-input pipe"
        self.process.stdin.write(json.dumps([["wait", "[data-test-ready]"]]).encode())
        self.process.stdin.close()

    def wait_for_artifacts(self) -> None:
        """Waits until both identities and a complete readiness log entry exist."""
        assert wait_for_path(self.real_marker, 15), (
            "the blocking stand-in CLI should publish its real identity"
        )
        assert wait_for_path(self.wrapper_marker, 15), (
            "the wrapper should publish its own identity"
        )
        assert wait_for_path(self.log, 15), (
            "the wrapper should publish its invocation log"
        )
        deadline = time.monotonic() + 15
        while time.monotonic() < deadline:
            lines = self.log.read_text(encoding="utf-8").splitlines()
            for line in lines:
                parts = line.split()
                if (
                    len(parts) == 3
                    and parts[0] == "REAL_READINESS"
                    and parts[1].isdigit()
                    and parts[2].isdigit()
                ):
                    return
            time.sleep(0.01)
        raise AssertionError(
            "the wrapper should log a complete observed readiness wait entry"
        )

    def interrupt(self) -> None:
        """Interrupts the wrapper while its publication gate is held."""
        assert self.process is not None, "the wrapper should have started"
        self.process.send_signal(signal.SIGINT)
        try:
            self.process.wait(timeout=5)
        except subprocess.TimeoutExpired as error:
            raise AssertionError(
                "the wrapper must interrupt while its publication gate is held"
            ) from error

    def close(self) -> None:
        """Kills the wrapper and stand-in CLI through verified process handles."""
        real_handle: int | None = None
        wrapper_handle: int | None = None
        if self.real_marker.exists():
            _, real_handle = open_marker_process(self.real_marker)
        if self.wrapper_marker.exists():
            _, wrapper_handle = open_marker_process(self.wrapper_marker)
        kill_process(real_handle)
        kill_process(wrapper_handle)
        if self.process is None:
            return
        is_running = self.process.poll() is None
        if is_running:
            self.process.kill()
            try:
                os.killpg(self.process.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
        self.process.wait(timeout=5)
        if self.process.stdout is not None:
            self.process.stdout.close()
        if self.process.stderr is not None:
            self.process.stderr.close()


def test_readiness_handoff_publishes_ready_marker_after_every_artifact(
    tmp_path: Path,
) -> None:
    """The final ready marker is published only after both identities and log."""
    fake_cli = tmp_path / "blocking-cli.py"
    fake_cli.write_text(BLOCKING_CLI, encoding="utf-8")
    fake_cli.chmod(0o755)
    gate = tmp_path / "ready.gate"
    handoff = ReadinessHandoff(tmp_path, fake_cli, gate)
    try:
        handoff.start()
        handoff.wait_for_artifacts()
        assert not handoff.ready_marker.exists(), (
            "the ready marker must stay unpublished while its gate is held"
        )
        gate.write_text("release", encoding="utf-8")
        assert wait_for_path(handoff.ready_marker, 15), (
            "the ready marker should publish after its gate releases"
        )
        assert handoff.ready_marker.read_text(
            encoding="utf-8"
        ) == handoff.real_marker.read_text(
            encoding="utf-8"
        ), "the ready marker should carry the verified real-process identity"
    finally:
        handoff.close()


def test_readiness_handoff_interrupted_before_gate_never_publishes_ready_marker(
    tmp_path: Path,
) -> None:
    """Interrupting a gated handoff never publishes the final ready marker."""
    fake_cli = tmp_path / "blocking-cli.py"
    fake_cli.write_text(BLOCKING_CLI, encoding="utf-8")
    fake_cli.chmod(0o755)
    gate = tmp_path / "ready.gate"
    handoff = ReadinessHandoff(tmp_path, fake_cli, gate)
    try:
        handoff.start()
        handoff.wait_for_artifacts()
        assert not handoff.ready_marker.exists(), (
            "the ready marker must stay unpublished while its gate is held"
        )
        handoff.interrupt()
        assert not handoff.ready_marker.exists(), (
            "an interrupted wrapper must not publish the ready marker"
        )
    finally:
        handoff.close()
