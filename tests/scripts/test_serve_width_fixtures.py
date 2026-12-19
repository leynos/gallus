"""Unit tests for the width fixture server."""

from __future__ import annotations

import http.client
import threading
from collections.abc import Iterator
from pathlib import Path

import pytest

from serve_width_fixtures import create_server, fixture_urls, is_fixture_name


@pytest.mark.parametrize("name", ["control.html", "seeded.html", "a-b_c.html"])
def test_is_fixture_name_accepts_plain_names(name: str) -> None:
    assert is_fixture_name(name), f"plain fixture name {name!r} must be accepted"


@pytest.mark.parametrize(
    "name",
    ["", "/", "../manifest.json", "sub/control.html", "..", "control..html"],
)
def test_is_fixture_name_rejects_empty_slash_and_dotdot(name: str) -> None:
    assert not is_fixture_name(name), f"invalid fixture name {name!r} must be rejected"


@pytest.fixture
def served_fixture(tmp_path: Path) -> Iterator[tuple[str, int]]:
    """Serves one fixture file on an ephemeral loopback port."""
    (tmp_path / "control.html").write_text("<html>ok</html>", encoding="utf-8")
    server = create_server(tmp_path)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    host, port = server.server_address[:2]
    try:
        yield host, port
    finally:
        server.shutdown()
        server.server_close()
        thread.join(timeout=5)


def request(host: str, port: int, path: str) -> tuple[int, bytes]:
    """Performs one raw GET request and returns its status and body."""
    connection = http.client.HTTPConnection(host, port, timeout=5)
    try:
        connection.request("GET", path)
        response = connection.getresponse()
        return response.status, response.read()
    finally:
        connection.close()


def test_server_serves_a_named_fixture(served_fixture: tuple[str, int]) -> None:
    host, port = served_fixture
    status, body = request(host, port, "/control.html")
    assert status == 200, f"a named fixture must return 200, got {status}"
    assert body == b"<html>ok</html>", (
        f"the served fixture body must match, got {body!r}"
    )


@pytest.mark.parametrize("path", ["/", "/../manifest.json", "/sub/control.html"])
def test_server_returns_404_for_invalid_paths(
    served_fixture: tuple[str, int], path: str
) -> None:
    host, port = served_fixture
    status, _ = request(host, port, path)
    assert status == 404, f"invalid fixture path {path!r} must return 404, got {status}"


def test_server_returns_404_for_a_missing_fixture(
    served_fixture: tuple[str, int],
) -> None:
    host, port = served_fixture
    status, _ = request(host, port, "/missing.html")
    assert status == 404, (
        f"a missing fixture path must return 404, got {status}"
    )


def test_fixture_urls_cover_every_named_fixture(tmp_path: Path) -> None:
    server = create_server(tmp_path)
    try:
        urls = fixture_urls(server)
    finally:
        server.server_close()
    assert set(urls) == {"control", "seeded", "sentinel", "ambiguous"}, (
        f"the fixture URLs must cover every named fixture, got {sorted(urls)!r}"
    )
    assert all(url.startswith("http://127.0.0.1:") for url in urls.values()), (
        f"every fixture URL must point at loopback HTTP, got {urls!r}"
    )
