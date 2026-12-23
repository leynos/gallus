"""Interruption-support helpers for the Python width tests.

The child program, the hanging fixture server and the survivor scan live here so
the interruption test stays a readable sequence of steps.
"""

from __future__ import annotations

import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

CHILD = """\
import os
import sys
import time
import gallus

source = {source!r}
url, ready, follow_up = sys.argv[1], sys.argv[2], sys.argv[3]
contract = gallus.Contract.from_galen(source)
scenario = gallus.Scenario(
    url=url, ready_selector=ready, fixture_id="interrupt", app_revision="width-v1"
)
was_cancelled = False
try:
    with gallus.BrowserViewPool(
        engine="chromium",
        workers=1,
        executable_path=os.environ["GALLUS_AGENT_BROWSER"],
        chrome_path=os.environ["GALLUS_CHROME"],
        scratch_root=os.environ["GALLUS_SCRATCH"],
    ) as pool:
        print("READY", flush=True)
        try:
            result = pool.check(
                scenario=scenario,
                contract=contract,
                viewport=gallus.Viewport(width=1280, height=800, dpr=1.0),
            )
        except gallus.RunCancelled as error:
            # Timestamp before leaving the pool scope: `__exit__` calls `close()`
            # and waits for native cleanup, so measuring after the `with` block
            # would conflate prompt cancellation with cleanup duration.
            was_cancelled = True
            print("CANCELLED_AT=%.6f" % time.monotonic(), flush=True)
            print(type(error).__name__, flush=True)
            report = getattr(error, "report", None)
            if report is not None:
                evidence = report.evidence or {{}}
                session = evidence.get("session")
                if isinstance(session, str) and session:
                    print("SESSION=" + session, flush=True)
                else:
                    print("SESSION_MISSING", flush=True)
            else:
                print("SESSION_MISSING", flush=True)
        else:
            # A never-ready page yields an error result, not an exception;
            # printing the status distinguishes a completed case from a
            # cancellation.
            print("RETURNED=" + result.status, flush=True)
except BaseException as error:
    print(type(error).__name__, flush=True)
    report = getattr(error, "report", None)
    if report is not None:
        evidence = report.evidence or {{}}
        session = evidence.get("session")
        if isinstance(session, str) and session:
            print("SESSION=" + session, flush=True)
        else:
            print("SESSION_MISSING", flush=True)
    raise
if was_cancelled:
    with gallus.BrowserViewPool(
        engine="chromium",
        workers=1,
        executable_path=os.environ["GALLUS_AGENT_BROWSER"],
        chrome_path=os.environ["GALLUS_CHROME"],
        scratch_root=os.environ["GALLUS_SCRATCH"],
    ) as pool:
        follow_scenario = gallus.Scenario(
            url=follow_up,
            ready_selector="[data-test-ready]",
            fixture_id="follow-up",
            app_revision="width-v1",
        )
        follow = pool.check(
            scenario=follow_scenario,
            contract=contract,
            viewport=gallus.Viewport(width=1280, height=800, dpr=1.0),
        )
    print("FOLLOWUP=" + follow.status, flush=True)
"""


WRAPPER_LOG_NAME = "wrapper.log"
CLOSE_STARTED_NAME = "close.started"
CLOSE_GATE_NAME = "close.gate"


def wrapper_log(root: Path) -> Path:
    """Returns the invocation log written by the readiness wrapper.

    Parameters
    ----------
    root : Path
        Directory that receives the wrapper script and handoff files.

    Returns
    -------
    Path
        Path of the wrapper's invocation log.
    """
    return root / WRAPPER_LOG_NAME


def close_started_path(root: Path) -> Path:
    """Returns the marker written when the wrapper's close begins.

    Parameters
    ----------
    root : Path
        Directory that receives the wrapper script and handoff files.

    Returns
    -------
    Path
        Path of the wrapper's close-started marker, whose content is the close
        process's PID and creation start-time identity.
    """
    return root / CLOSE_STARTED_NAME


def close_gate_path(root: Path) -> Path:
    """Returns the release file that lets a gated close proceed.

    Parameters
    ----------
    root : Path
        Directory that receives the wrapper script and handoff files.

    Returns
    -------
    Path
        Path whose creation releases a gated close invocation.
    """
    return root / CLOSE_GATE_NAME


def readiness_wrapper(
    root: Path,
    real_agent_browser: str,
    close_gate: Path | None = None,
) -> tuple[Path, Path, Path]:
    """Writes a wrapper that blocks the first readiness wait positively.

    Except for a gated close, every invocation is forwarded to the real CLI,
    and each invocation is recorded in the log returned by
    :func:`wrapper_log`. The first `wait` batch records its process, spawns a
    detached TERM-ignoring descendant that inherits the lease environment, and
    then blocks until cancelled. The descendant publishes its own PID and
    kernel start-time identity only after `setsid` and the TERM trap are in
    place, and the marker is published atomically last, so its appearance
    proves both the readiness wait is in flight and the owned survivor exists.
    A `close` invocation with
    `close_gate` waits for the gate, then ends without forwarding because the
    gated tests intercept the readiness wait and open no real CLI session. This
    holds cleanup unfinished while staying inside the cancellation cap, proving
    that close, context exit, and drop wait for it.

    Parameters
    ----------
    root : Path
        Directory that receives the wrapper script and handoff files.
    real_agent_browser : str
        Path to the pinned agent-browser executable to forward to.
    close_gate : Path | None
        When present, the close waits for this file before forwarding.

    Returns
    -------
    tuple[Path, Path, Path]
        The wrapper script, the readiness identity marker, and the survivor
        identity file, in that order. Each marker publishes ``<pid> <start>``.
    """
    marker = root / "readiness.marker"
    survivor = root / "readiness.survivor"
    log_path = wrapper_log(root)
    close_started = close_started_path(root)
    close_gate_value = "" if close_gate is None else str(close_gate)
    script = root / "readiness-wrapper"
    script.write_text(
        f"""#!/usr/bin/env python3
import json
import os
import subprocess
import sys
import time
from pathlib import Path

REAL = {real_agent_browser!r}
MARKER = {str(marker)!r}
SURVIVOR = {str(survivor)!r}
LOG = {str(log_path)!r}
CLOSE_STARTED = {str(close_started)!r}
CLOSE_GATE = {close_gate_value!r}

def log(message):
    with open(LOG, "a", encoding="utf-8") as handle:
        handle.write(message + "\\n")

def process_identity():
    with open("/proc/self/stat", encoding="utf-8") as handle:
        fields = handle.read().rsplit(")", 1)[1].split()
    return str(os.getpid()) + " " + fields[19]

args = sys.argv[1:]
log("INVOKE " + " ".join(args))
data = sys.stdin.buffer.read() if "close" not in args else b""
if "close" in args:
    started_at = time.monotonic()
    log("CLOSE_START %.6f" % started_at)
    log("ROOT_AT_CLOSE=" + ("1" if Path.cwd().parent.is_dir() else "0"))
    marker_tmp = CLOSE_STARTED + ".tmp"
    with open(marker_tmp, "w", encoding="utf-8") as handle:
        handle.write(process_identity())
    os.replace(marker_tmp, CLOSE_STARTED)
    if CLOSE_GATE:
        gate = Path(CLOSE_GATE)
        gate_deadline = time.monotonic() + 30.0
        while not gate.exists() and time.monotonic() < gate_deadline:
            time.sleep(0.005)
        # Gated tests intercept the readiness wait, so no real CLI session was
        # opened. Finishing here keeps this close inside the cancellation cap,
        # which bounds the whole wrapper invocation.
        completed_code = 0
    else:
        completed = subprocess.run([REAL, *args])
        completed_code = completed.returncode
    log("CLOSE_END %.6f" % time.monotonic())
    root = Path.cwd().parent
    log("ROOT_AFTER_CLOSE=" + ("1" if root.is_dir() else "0"))
    sys.exit(completed_code)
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
if is_readiness and not os.path.exists(MARKER):
    init = r'''trap '' TERM; awk '{{print $1, $22}}' /proc/$$/stat > "$1.tmp" && mv "$1.tmp" "$1"; while :; do sleep 1; done'''
    descendant = subprocess.Popen(
        ["/usr/bin/setsid", "/bin/sh", "-c", init, "sh", SURVIVOR],
        stdin=subprocess.DEVNULL,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    deadline = time.monotonic() + 5.0
    while not os.path.exists(SURVIVOR) and time.monotonic() < deadline:
        time.sleep(0.01)
    if not os.path.exists(SURVIVOR):
        descendant.kill()
        descendant.wait(timeout=5)
        sys.stderr.write("the owned survivor did not publish its pid in time\\n")
        sys.exit(1)
    marker_tmp = MARKER + ".tmp"
    with open(marker_tmp, "w", encoding="utf-8") as handle:
        handle.write(process_identity())
    os.replace(marker_tmp, MARKER)
    time.sleep(120)
    sys.exit(0)
completed = subprocess.run([REAL, *args], input=data if data else None)
sys.exit(completed.returncode)
""",
        encoding="utf-8",
    )
    script.chmod(0o755)
    return script, marker, survivor


def process_session(pid: str) -> str:
    """Returns the `--session` value from a process's command line.

    Parameters
    ----------
    pid : str
        Process identifier whose command line is inspected.

    Returns
    -------
    str
        The session value, or an empty string when absent.
    """
    command_line = Path(f"/proc/{pid}/cmdline").read_bytes().split(b"\0")
    arguments = [part.decode() for part in command_line if part]
    if "--session" not in arguments:
        return ""
    index = arguments.index("--session")
    return arguments[index + 1] if index + 1 < len(arguments) else ""


def wait_for_path(path: Path, timeout: float) -> bool:
    """Waits for a file to appear, bounded so a stuck wrapper fails.

    Parameters
    ----------
    path : Path
        File whose appearance is awaited.
    timeout : float
        Maximum seconds to wait.

    Returns
    -------
    bool
        ``True`` when the path exists before the timeout.
    """
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if path.exists():
            return True
        time.sleep(0.02)
    return path.exists()


def hanging_server(requested: threading.Event) -> tuple[ThreadingHTTPServer, str]:
    """Serves a never-ready page and the control fixture on one server."""

    control = (
        Path(__file__).resolve().parents[2] / "tests/fixtures/width/control.html"
    ).read_bytes()

    class NeverReadyHandler(BaseHTTPRequestHandler):
        def do_GET(self) -> None:
            if self.path == "/loaded":
                requested.set()
                self.send_response(204)
                self.end_headers()
                return
            if self.path == "/control.html":
                body = control
            else:
                body = b'<!doctype html><html><body><div id="checkout"></div>'
                body += b"<script>window.addEventListener('load',"
                body += b" () => fetch('/loaded'));</script></body></html>"
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def log_message(self, format: str, *args: object) -> None:
            return

    server = ThreadingHTTPServer(("127.0.0.1", 0), NeverReadyHandler)
    host, port = server.server_address[:2]
    return server, f"http://{host}:{port}/never.html"


def surviving_processes(marker: str) -> str:
    """Returns processes naming the marker in argv or in the environment.

    agent-browser's daemon detaches into its own session and Chrome carries the
    session only in its environment, so a command-line scan alone would miss a
    real survivor. This independent check therefore matches either.
    """
    needle = marker.encode()
    survivors = []
    for entry in Path("/proc").iterdir():
        if not entry.name.isdigit():
            continue
        try:
            command_line = (entry / "cmdline").read_bytes().replace(b"\0", b" ")
        except OSError:
            continue
        try:
            environment = (entry / "environ").read_bytes()
        except OSError:
            environment = b""
        if needle in command_line or needle in environment:
            survivors.append(f"{entry.name}: {command_line.decode(errors='replace')}")
    return "\\n".join(survivors)
