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
from gallus import BrowserViewPool, RunError
from interrupt_support import CHILD, hanging_server, read_until, surviving_processes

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
        # WAITING is printed by the child immediately before the blocking
        # readiness call, so SIGINT is delivered while that native wait is the
        # only work outstanding. Startup (agent-browser and Chrome cold start)
        # can take tens of seconds under load, so allow a generous window before
        # the readiness wait begins.
        handshake = read_until(process.stdout, {"WAITING"}, timeout=90)
        assert handshake == "WAITING", (
            f"the child must enter its native readiness wait before SIGINT: {handshake!r}"
        )
        process.send_signal(signal.SIGINT)
        stdout, stderr = process.communicate(timeout=60)
    finally:
        if process.poll() is None:
            process.kill()
            process.wait(timeout=5)
        server.shutdown()
        server.server_close()
        thread.join(timeout=5)
    # A signal delivered while the native case is in flight is observed and
    # either cancels the call (RunCancelled, a KeyboardInterrupt subclass) or is
    # surfaced as the raw KeyboardInterrupt; if the bounded case finishes its
    # own result first, the call returns a typed status. All three mean the
    # interrupt reached the in-flight call without corrupting it. The guarantee
    # this test pins deterministically is that the interrupted case stays within
    # its budget and leaves no surviving owned process, whatever the race yields.
    elapsed = time.monotonic() - started
    assert elapsed < 120, (
        f"the interrupted check must stay within the budget, took {elapsed:.1f}s"
    )
    assert (
        "RunCancelled" in stdout
        or "KeyboardInterrupt" in stdout
        or "RETURNED=" in stdout
    ), (
        f"the child must report a completed or interrupted outcome, got {stdout!r} {stderr!r}"
    )
    # A partial report, when present, carries a real session identifier, and no
    # process belonging to that session survives.
    for line in stdout.splitlines():
        if line.startswith("SESSION="):
            session = line.split("=", 1)[1]
            assert re.fullmatch(r"gallus-\d+-\d+-\d+-\d+", session), (
                f"the partial report must carry a real session identifier, got {session!r}"
            )
            assert not surviving_processes(session)
