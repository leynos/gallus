"""Forwarding readiness wrapper for the real agent-browser CLI.

The interception wrapper used by the prompt-cancellation checks proves cleanup
of a blocked stand-in. This wrapper instead forwards every batch to the pinned
CLI, and for the first readiness batch waits for evidence specific to the
serialized readiness request (its `wait` action and selector written to the
daemon socket) while the real CLI process is blocked on that socket, before
publishing its identity and then a final ready marker. The ready marker is
written only after both process identities and the readiness log exist, so a
test that waits for it knows the complete handoff is visible and the real
readiness wait is in flight before it sends SIGINT.
"""

from __future__ import annotations

from pathlib import Path

WRAPPER_MARKER_NAME = "readiness-wrapper.marker"
REAL_MARKER_NAME = "readiness-real.marker"
READY_MARKER_NAME = "readiness-ready.marker"
INVOCATION_LOG_NAME = "forwarding.log"


def forwarding_wrapper_log(root: Path) -> Path:
    """Returns the invocation log written by the forwarding wrapper."""
    return root / INVOCATION_LOG_NAME


def forwarding_readiness_wrapper(
    root: Path,
    real_agent_browser: str,
    publication_gate: Path | None = None,
    require_request_evidence: bool = False,
) -> tuple[Path, Path, Path, Path]:
    """Writes a wrapper that forwards the readiness batch to the real CLI.

    Parameters
    ----------
    root : Path
        Directory that receives the wrapper script and identity markers.
    real_agent_browser : str
        Path to the pinned agent-browser executable to forward to.
    publication_gate : Path | None
        Optional gate held before the final ready marker is published, so a
        test can prove the marker is written only after both identities and
        the log entry exist.
    require_request_evidence : bool
        When true, run the forwarded CLI under `strace` and publish the real
        identity only after the serialized readiness `wait` request for the
        requested selector has been written to the daemon socket.

    Returns
    -------
    tuple[Path, Path, Path, Path]
        The wrapper script, the wrapper identity marker, the forwarded real-CLI
        identity marker, and the final ready marker, in that order. The
        identity markers publish ``<pid> <start-time>``; the ready marker is
        written last.
    """
    wrapper_marker = root / WRAPPER_MARKER_NAME
    real_marker = root / REAL_MARKER_NAME
    ready_marker = root / READY_MARKER_NAME
    log_path = forwarding_wrapper_log(root)
    publication_gate_value = "" if publication_gate is None else str(publication_gate)
    trace_path = root / "readiness-write.trace"
    require_evidence_value = "1" if require_request_evidence else ""
    script = root / "forwarding-readiness-wrapper"
    script.write_text(
        f"""#!/usr/bin/env python3
import json
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path

REAL = {real_agent_browser!r}
WRAPPER_MARKER = {str(wrapper_marker)!r}
REAL_MARKER = {str(real_marker)!r}
READY_MARKER = {str(ready_marker)!r}
PUBLICATION_GATE = {publication_gate_value!r}
REQUIRE_REQUEST_EVIDENCE = {require_evidence_value!r}
TRACE = {str(trace_path)!r}
LOG = {str(log_path)!r}


def log(message):
    with open(LOG, "a", encoding="utf-8") as handle:
        handle.write(message + "\\n")


def process_identity(pid):
    with open(f"/proc/{{pid}}/stat", encoding="utf-8") as handle:
        fields = handle.read().rsplit(")", 1)[1].split()
    return f"{{pid}} {{fields[19]}}"


def write_marker(path, text):
    with open(path + ".tmp", "w", encoding="utf-8") as handle:
        handle.write(text)
    os.replace(path + ".tmp", path)


def wait_for_daemon_wait(pid):
    # The real CLI writes its request over the daemon's Unix socket and then
    # sleeps in `unix_stream_data_wait` waiting for the response.
    stat_path = Path(f"/proc/{{pid}}/stat")
    wchan_path = Path(f"/proc/{{pid}}/wchan")
    deadline = time.monotonic() + 10.0
    while time.monotonic() < deadline:
        try:
            stat = stat_path.read_text(encoding="utf-8")
            tail = stat.rsplit(")", 1)[1].split()
            state = tail[0]
            wchan = wchan_path.read_text(encoding="utf-8").strip()
        except OSError:
            return False
        if state in ("S", "D") and wchan == "unix_stream_data_wait":
            return True
        time.sleep(0.01)
    return False


def wait_for_readiness_request(selector):
    # The daemon socket also carries internal shutdown requests, whose
    # `unix_stream_data_wait` state would not prove the readiness wait.
    # strace shows the serialized JSON write; requiring the `wait` action and
    # this case's selector proves the readiness request itself is in flight.
    needle = '\\\\"action\\\\":\\\\"wait\\\\"'
    deadline = time.monotonic() + 10.0
    while time.monotonic() < deadline:
        try:
            contents = Path(TRACE).read_text(encoding="utf-8", errors="replace")
        except OSError:
            contents = ""
        if any(
            needle in line and (not selector or selector in line)
            for line in contents.splitlines()
        ):
            return True
        time.sleep(0.01)
    return False


def traced_child_pid(strace_pid):
    # strace forks the traced CLI as its direct child; the marker must name
    # the CLI process, not strace and not a writer thread identifier.
    children = Path(f"/proc/{{strace_pid}}/task/{{strace_pid}}/children")
    deadline = time.monotonic() + 10.0
    while time.monotonic() < deadline:
        try:
            values = children.read_text(encoding="utf-8").split()
        except OSError:
            values = []
        if values and values[0].isdigit():
            return int(values[0])
        time.sleep(0.01)
    return None

args = sys.argv[1:]
log("INVOKE " + " ".join(args))
data = sys.stdin.buffer.read() if "close" not in args else b""
commands = []
if data:
    try:
        parsed = json.loads(data)
    except ValueError:
        parsed = []
    if isinstance(parsed, list):
        commands = parsed
is_readiness = (
    bool(commands)
    and isinstance(commands[0], list)
    and bool(commands[0])
    and commands[0][0] == "wait"
)
if is_readiness and not os.path.exists(REAL_MARKER):
    selector = commands[0][1] if len(commands[0]) > 1 else ""
    if REQUIRE_REQUEST_EVIDENCE:
        strace = shutil.which("strace")
        if not strace:
            sys.stderr.write("strace is required to witness the readiness request\\n")
            sys.exit(1)
        invocation = [
            strace,
            "--kill-on-exit",
            "-f",
            "-s",
            "4096",
            "-o",
            TRACE,
            "-e",
            "trace=write,writev,sendto,sendmsg",
            REAL,
            *args,
        ]
    else:
        invocation = [REAL, *args]
    child = subprocess.Popen(
        invocation,
        stdin=subprocess.PIPE,
        stdout=sys.stdout,
        stderr=sys.stderr,
    )
    child.stdin.write(data)
    child.stdin.close()
    if REQUIRE_REQUEST_EVIDENCE:
        real_pid = traced_child_pid(child.pid)
        if real_pid is None:
            child.kill()
            child.wait(timeout=5)
            sys.stderr.write("strace never started the real readiness CLI\\n")
            sys.exit(1)
        if not wait_for_readiness_request(selector):
            child.kill()
            child.wait(timeout=5)
            sys.stderr.write("the readiness wait request was never written\\n")
            sys.exit(1)
        if not wait_for_daemon_wait(real_pid):
            child.kill()
            child.wait(timeout=5)
            sys.stderr.write("the real readiness wait never entered its daemon wait\\n")
            sys.exit(1)
    else:
        real_pid = child.pid
        if not wait_for_daemon_wait(real_pid):
            child.kill()
            child.wait(timeout=5)
            sys.stderr.write("the real readiness wait never entered its daemon wait\\n")
            sys.exit(1)
    write_marker(REAL_MARKER, process_identity(real_pid))
    write_marker(WRAPPER_MARKER, process_identity(os.getpid()))
    log("REAL_READINESS " + process_identity(real_pid))
    if PUBLICATION_GATE:
        gate = Path(PUBLICATION_GATE)
        deadline = time.monotonic() + 30.0
        while not gate.exists() and time.monotonic() < deadline:
            time.sleep(0.005)
        if not gate.exists():
            child.kill()
            child.wait(timeout=5)
            sys.stderr.write("the readiness publication gate was not released\\n")
            sys.exit(1)
    write_marker(READY_MARKER, process_identity(real_pid))
    sys.exit(child.wait())
completed = subprocess.run([REAL, *args], input=data if data else None)
sys.exit(completed.returncode)
""",
        encoding="utf-8",
    )
    script.chmod(0o755)
    return script, wrapper_marker, real_marker, ready_marker
