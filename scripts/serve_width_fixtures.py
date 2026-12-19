#!/usr/bin/env -S uv run --script
# /// script
# requires-python = ">=3.14"
# dependencies = ["cyclopts>=4.3,<5"]
# ///

"""Serve the committed width fixtures on an ephemeral loopback port.

The script prints one JSON object naming the fixture URLs and then serves until
it receives SIGTERM or SIGINT. It is used by the Python lane and the
browser-correspondence lane, so both read exactly the same served bytes.

The correspondence lane imports :func:`create_server` and runs the server
in-process; that lane therefore launches no external command. This CLI entry
point remains available for manual inspection and for the Python test lane.
"""

from __future__ import annotations

import json
import signal
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import Literal

from cyclopts import App

FIXTURES = {
    "control": "control.html",
    "seeded": "seeded.html",
    "sentinel": "sentinel.html",
    "ambiguous": "ambiguous.html",
}

app = App(name="serve-width-fixtures", help=__doc__)
DEFAULT_DIRECTORY = Path(__file__).resolve().parent.parent / "tests/fixtures/width"


def is_fixture_name(name: str) -> bool:
    """Reports whether a request name is one plain fixture file name."""
    if not name:
        return False
    if "/" in name:
        return False
    return ".." not in name


class FixtureHandler(BaseHTTPRequestHandler):
    """Serves named fixture files and refuses path traversal."""

    root: Path

    def do_GET(self) -> None:
        """Answer one fixture request."""
        name = self.path.lstrip("/")
        if not is_fixture_name(name):
            self.send_error(404)
            return
        try:
            body = (self.root / name).read_bytes()
        except FileNotFoundError:
            self.send_error(404)
            return
        except OSError:
            self.send_error(500)
            return
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, format: str, *args: object) -> None:
        """Silence per-request logging."""


def create_server(directory: Path) -> ThreadingHTTPServer:
    """Builds a loopback fixture server rooted at ``directory``.

    Parameters
    ----------
    directory : Path
        Directory holding the committed fixture files.

    Returns
    -------
    ThreadingHTTPServer
        A bound server whose socket is ready to serve; the caller owns
        ``shutdown`` and ``server_close``.
    """

    class BoundFixtureHandler(FixtureHandler):
        root = directory

    return ThreadingHTTPServer(("127.0.0.1", 0), BoundFixtureHandler)


def fixture_urls(server: ThreadingHTTPServer) -> dict[str, str]:
    """Returns the served fixture URLs for a bound server.

    Parameters
    ----------
    server : ThreadingHTTPServer
        A server returned by :func:`create_server`.

    Returns
    -------
    dict[str, str]
        One absolute loopback URL per fixture variant.
    """
    host, port = server.server_address[:2]
    return {name: f"http://{host}:{port}/{file}" for name, file in FIXTURES.items()}


@app.default
def main(
    *,
    directory: Path = DEFAULT_DIRECTORY,
    announce: Literal["json", "none"] = "json",
) -> None:
    """Serve the fixtures until a termination signal arrives.

    Parameters
    ----------
    directory : Path
        Fixture directory; defaults to ``tests/fixtures/width``.
    announce : Literal["json", "none"]
        Whether to announce the fixture URLs on standard output.
    """
    server = create_server(directory)
    if announce == "json":
        print(json.dumps(fixture_urls(server)), flush=True)
    stop = threading.Event()
    signal.signal(signal.SIGTERM, lambda *_: stop.set())
    signal.signal(signal.SIGINT, lambda *_: stop.set())
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    stop.wait()
    server.shutdown()
    server.server_close()


if __name__ == "__main__":
    app()
