#!/usr/bin/env python3
"""Serve the committed width fixtures on an ephemeral loopback port.

The script prints one JSON object naming the fixture URLs and then serves until
it receives SIGTERM or SIGINT. It is used by the Python lane and the
browser-correspondence lane, so both read exactly the same served bytes.
"""

from __future__ import annotations

import argparse
import json
import signal
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

FIXTURES = {
    "control": "control.html",
    "seeded": "seeded.html",
    "sentinel": "sentinel.html",
    "ambiguous": "ambiguous.html",
}


class FixtureHandler(BaseHTTPRequestHandler):
    """Serves named fixture files and refuses path traversal."""

    root: Path

    def do_GET(self) -> None:
        """Answer one fixture request."""
        name = self.path.lstrip("/")
        if not name or "/" in name or ".." in name:
            self.send_error(404)
            return
        try:
            body = (self.root / name).read_bytes()
        except OSError:
            self.send_error(404)
            return
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, format: str, *args: object) -> None:
        """Silence per-request logging."""


def main() -> None:
    """Serve the fixtures until a termination signal arrives."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--directory",
        type=Path,
        default=Path(__file__).resolve().parent.parent / "tests/fixtures/width",
        help="fixture directory (default: tests/fixtures/width)",
    )
    parser.add_argument(
        "--announce",
        choices=["json", "none"],
        default="json",
        help="announce the fixture URLs on standard output",
    )
    args = parser.parse_args()
    FixtureHandler.root = args.directory
    server = ThreadingHTTPServer(("127.0.0.1", 0), FixtureHandler)
    port = server.server_address[1]
    if args.announce == "json":
        urls = {
            name: f"http://127.0.0.1:{port}/{file}"
            for name, file in FIXTURES.items()
        }
        print(json.dumps(urls), flush=True)
    stop = threading.Event()
    signal.signal(signal.SIGTERM, lambda *_: stop.set())
    signal.signal(signal.SIGINT, lambda *_: stop.set())
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    stop.wait()
    server.shutdown()


if __name__ == "__main__":
    main()