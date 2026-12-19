"""Process-isolation checks for the Python width extension.

Each test starts its own child process or pool, so it can assert scratch-root
ownership, collision refusal, removal failures and SIGINT cancellation without
sharing state with the live width checks.
"""

from __future__ import annotations

import os
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

import pytest
from conftest import AGENT_BROWSER, CHROME, SCRATCH, SOURCE
from gallus import BrowserViewPool, ConfigurationError, RunError
from interrupt_support import CHILD, hanging_server, surviving_processes

COLLISION_CHILD = """\
import os
import sys
import tempfile
from pathlib import Path
import gallus

# The pool's owned root is `gallus-python-<pid>-<serial>` under temp_dir, and the
# counter starts at zero in this fresh process, so this is exactly the name the
# pool will try to claim.
collision = Path(tempfile.gettempdir()) / f"gallus-python-{os.getpid()}-0"
collision.mkdir()
(collision / "keep.txt").write_text("pre-existing", encoding="utf-8")

try:
    gallus.BrowserViewPool(
        engine="chromium", workers=1,
        executable_path=os.environ["GALLUS_AGENT_BROWSER"],
        chrome_path=os.environ["GALLUS_CHROME"],
    )
except gallus.ConfigurationError:
    print("REJECTED", flush=True)
else:
    print("ACCEPTED", flush=True)
print("KEPT=" + (collision / "keep.txt").read_text(), flush=True)
"""


MISSING_CWD_CHILD = """\
import os
import shutil
import tempfile
import gallus

scratch = tempfile.mkdtemp(prefix="gallus-cwd-scratch-")
gone = tempfile.mkdtemp(prefix="gallus-cwd-gone-")
os.chdir(gone)
os.rmdir(gone)
try:
    pool = gallus.BrowserViewPool(
        engine="chromium",
        workers=1,
        executable_path=os.environ["GALLUS_AGENT_BROWSER"],
        chrome_path=os.environ["GALLUS_CHROME"],
        scratch_root=scratch,
    )
    print("CONSTRUCTED=" + pool.scratch_root, flush=True)
    pool.__exit__(None, None, None)
except gallus.ConfigurationError as error:
    print("REJECTED=" + str(error), flush=True)
finally:
    shutil.rmtree(scratch, ignore_errors=True)
"""


def test_absolute_paths_construct_a_pool_without_a_working_directory() -> None:
    """Absolute configuration must not need the process working directory."""
    child = SCRATCH / "missing_cwd_child.py"
    child.parent.mkdir(parents=True, exist_ok=True)
    child.write_text(MISSING_CWD_CHILD, encoding="utf-8")
    completed = subprocess.run(
        [sys.executable, str(child)],
        capture_output=True,
        text=True,
        timeout=120,
        env=os.environ.copy(),
        check=False,
    )
    assert completed.returncode == 0, (
        f"the child must exit normally: {completed.stdout!r} {completed.stderr!r}"
    )
    assert "CONSTRUCTED=" in completed.stdout, (
        "absolute paths must construct a pool after the working directory is gone:"
        f" {completed.stdout!r} {completed.stderr!r}"
    )
    assert "REJECTED=" not in completed.stdout, (
        f"a missing working directory must not reject absolute configuration: {completed.stdout!r}"
    )


def test_an_owned_scratch_collision_is_rejected() -> None:
    """A fresh process cannot adopt a pre-existing generated scratch name."""
    child = SCRATCH / "collision_child.py"
    child.parent.mkdir(parents=True, exist_ok=True)
    child.write_text(COLLISION_CHILD, encoding="utf-8")
    completed = subprocess.run(
        [sys.executable, str(child)],
        capture_output=True,
        text=True,
        timeout=120,
        env=os.environ.copy(),
        check=False,
    )
    kept = next(
        (
            line.split("=", 1)[1]
            for line in completed.stdout.splitlines()
            if line.startswith("KEPT=")
        ),
        "",
    )
    assert "REJECTED" in completed.stdout, (
        f"a collision must be refused: {completed.stdout!r} {completed.stderr!r}"
    )
    assert kept == "pre-existing", "a collision must not delete pre-existing contents"


def test_scope_exit_removes_an_owned_scratch_root() -> None:
    """Leaving an owned scope removes the scratch root it created."""
    prefix = f"gallus-python-{os.getpid()}-"
    before = set(Path(tempfile.gettempdir()).glob(prefix + "*"))
    with BrowserViewPool(
        engine="chromium",
        workers=1,
        executable_path=AGENT_BROWSER,
        chrome_path=CHROME,
    ):
        pass
    after = set(Path(tempfile.gettempdir()).glob(prefix + "*"))
    assert after == before, (
        "an owned scratch root must be removed on scope exit;"
        f" before={sorted(before)!r}, after={sorted(after)!r}"
    )


def test_scope_exit_reports_a_removal_failure() -> None:
    """An explicit scope exit surfaces a failed scratch removal."""
    pool = BrowserViewPool(
        engine="chromium",
        workers=1,
        executable_path=AGENT_BROWSER,
        chrome_path=CHROME,
    )
    root = Path(pool.scratch_root)
    shutil.rmtree(root)
    root.write_text("not a directory", encoding="utf-8")
    try:
        with pytest.raises(RunError):
            pool.__exit__(None, None, None)
    finally:
        root.unlink(missing_ok=True)


def test_scope_exit_retains_a_caller_supplied_scratch_root(tmp_path: Path) -> None:
    """A caller-supplied scratch root is not owned by the pool."""
    with BrowserViewPool(
        engine="chromium",
        workers=1,
        executable_path=AGENT_BROWSER,
        chrome_path=CHROME,
        scratch_root=str(tmp_path),
    ):
        pass
    assert tmp_path.exists(), "the caller-supplied scratch root must be retained"


def test_a_relative_scratch_root_is_resolved_at_construction(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    """A relative scratch root must not follow the subprocess working directory."""
    monkeypatch.chdir(tmp_path)
    expected = Path.cwd() / "relative-scratch"
    with BrowserViewPool(
        engine="chromium",
        workers=1,
        executable_path=AGENT_BROWSER,
        chrome_path=CHROME,
        scratch_root="relative-scratch",
    ) as pool:
        assert Path(pool.scratch_root) == expected, (
            "the relative scratch root must resolve against the construction"
            f" directory; expected {str(expected)!r}, got {pool.scratch_root!r}"
        )
        assert expected.is_dir(), (
            f"the resolved relative scratch root must be created: {expected}"
        )


def test_an_empty_scratch_root_is_rejected_before_startup() -> None:
    """An empty scratch root must not resolve to the working directory."""
    with pytest.raises(ConfigurationError) as raised:
        BrowserViewPool(
            engine="chromium",
            workers=1,
            executable_path=AGENT_BROWSER,
            chrome_path=CHROME,
            scratch_root="",
        )
    assert "empty" in str(raised.value), (
        f"the empty scratch-root error must explain the rejection: {raised.value}"
    )


def test_an_interrupted_readiness_wait_raises_run_cancelled() -> None:
    """SIGINT during native readiness work produces RunCancelled and cleanup."""
    child = SCRATCH / "interrupt_child.py"
    child.parent.mkdir(parents=True, exist_ok=True)
    child.write_text(CHILD.format(source=SOURCE), encoding="utf-8")
    requested = threading.Event()
    server, url = hanging_server(requested)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    started = time.monotonic()
    process = subprocess.Popen(
        [sys.executable, str(child), url, "[data-test-never]"],
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        env=os.environ.copy(),
    )
    try:
        # The page has loaded (its `/loaded` beacon fired) and its readiness
        # marker never appears. The batch runs navigate and then the readiness
        # wait with no other work between them, so once the page has loaded the
        # only step that can still be outstanding is that blocking wait: the
        # interruption is confirmed-readiness, not one that lands before the
        # native case starts. Startup (agent-browser and Chrome cold start) can
        # take tens of seconds under load, so the beacon gets a generous window.
        requested_ready = requested.wait(timeout=90)
        assert requested_ready, (
            "the page must load and confirm the readiness wait is in progress"
            " before SIGINT"
        )
        process.send_signal(signal.SIGINT)
        stdout, stderr = process.communicate(timeout=90)
    finally:
        if process.poll() is None:
            process.kill()
            process.wait(timeout=5)
        server.shutdown()
        server.server_close()
        thread.join(timeout=5)
    # The signal lands while the native readiness wait is the only work
    # outstanding, so the call must be cancelled with the module's typed error
    # and a partial report that names the owned session.
    elapsed = time.monotonic() - started
    assert elapsed < 120, (
        f"the interrupted check must stay within the budget, took {elapsed:.1f}s"
    )
    assert "RunCancelled" in stdout, (
        "a confirmed-readiness interrupt must raise RunCancelled, not return or"
        f" surface a raw interrupt: {stdout!r} {stderr!r}"
    )
    sessions = [
        line.split("=", 1)[1]
        for line in stdout.splitlines()
        if line.startswith("SESSION=")
    ]
    assert sessions, f"RunCancelled must carry a partial report with a session: {stdout!r}"
    assert re.fullmatch(r"gallus-\d+-\d+-\d+-\d+", sessions[0]), (
        f"the partial report must carry a real session identifier, got {sessions[0]!r}"
    )
    assert not surviving_processes(sessions[0]), (
        f"the cancelled case must leave no surviving owned process: {sessions[0]}"
    )
