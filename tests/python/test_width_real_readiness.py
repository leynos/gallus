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
import shutil
import signal
import subprocess
import sys
import time
from pathlib import Path

import pytest
from interrupt_support import CHILD, wait_for_path
from process_handles import (
    kill_process,
    open_marker_process,
)
from readiness_run import (
    ReadyChildOptions,
    assert_followup_passed,
    assert_no_survivors,
    assert_prompt_run_cancelled,
    run_ready_child,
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
    if shutil.which("strace") is None:
        pytest.skip("strace is not installed")
    outcome = run_ready_child(
        tmp_path,
        CHILD,
        ReadyChildOptions(
            child_name="real_readiness_child.py",
            wrapper_kind="forwarding",
            pre_signal_survivor_message=(
                "the real browser tree for the in-flight readiness wait must exist"
                " before SIGINT"
            ),
        ),
    )
    assert_prompt_run_cancelled(outcome)
    assert_no_survivors(outcome, "the cancelled real readiness case")
    assert_followup_passed(outcome, "a clean follow-up case after verified real cleanup")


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
            if self._has_complete_readiness_entry():
                return
            time.sleep(0.01)
        raise AssertionError(
            "the wrapper should log a complete observed readiness wait entry"
        )

    def _has_complete_readiness_entry(self) -> bool:
        """Reports whether the log holds one complete observed readiness entry."""
        for line in self.log.read_text(encoding="utf-8").splitlines():
            parts = line.split()
            is_complete = (
                len(parts) == 3
                and parts[0] == "REAL_READINESS"
                and parts[1].isdigit()
                and parts[2].isdigit()
            )
            if is_complete:
                return True
        return False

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
