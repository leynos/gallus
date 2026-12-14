"""Interruption-support helpers for the Python width tests.

The child program, the hanging fixture server and the survivor scan live here so
the interruption test stays a readable sequence of steps.
"""

from __future__ import annotations

import select
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

CHILD = """\
import os
import sys
import gallus

source = {source!r}
url, ready = sys.argv[1], sys.argv[2]
contract = gallus.Contract.from_galen(source)
scenario = gallus.Scenario(
    url=url, ready_selector=ready, fixture_id="interrupt", app_revision="width-v1"
)
try:
    with gallus.BrowserViewPool(
        engine="chromium",
        workers=1,
        executable_path=os.environ["GALLUS_AGENT_BROWSER"],
        chrome_path=os.environ["GALLUS_CHROME"],
        scratch_root=os.environ["GALLUS_SCRATCH"],
    ) as pool:
        print("READY", flush=True)
        # Printed immediately before the blocking native readiness wait, so the
        # parent's SIGINT lands while that wait is the only work outstanding.
        print("WAITING", flush=True)
        result = pool.check(
            scenario=scenario,
            contract=contract,
            viewport=gallus.Viewport(width=1280, height=800, dpr=1.0),
        )
    # A never-ready page yields an error result, not an exception; printing the
    # status distinguishes a completed case from a cancellation.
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
"""


def read_until(stream, markers: set[str], timeout: float) -> str:
    """Reads lines until one matches a marker, returning that line or ""."""
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        readable, _, _ = select.select(
            [stream], [], [], max(0.0, deadline - time.monotonic())
        )
        if not readable:
            break
        line = stream.readline()
        if not line:
            break
        text = line.strip()
        if text in markers:
            return text
    return ""


def hanging_server(requested: threading.Event) -> tuple[ThreadingHTTPServer, str]:
    """Serves bytes for a page whose readiness marker never appears."""

    class NeverReadyHandler(BaseHTTPRequestHandler):
        def do_GET(self) -> None:
            if self.path == "/loaded":
                requested.set()
                self.send_response(204)
                self.end_headers()
                return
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
