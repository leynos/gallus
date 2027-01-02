"""Process-isolation checks for the Python width extension.

Each test starts its own child process or pool, so it can assert scratch-root
ownership, collision refusal, removal failures and SIGINT cancellation without
sharing state with the live width checks.
"""

from __future__ import annotations

import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

import pytest
import readiness_run
from conftest import AGENT_BROWSER, CHROME
from gallus import BrowserViewPool, ConfigurationError, RunError
from interrupt_support import CHILD
from process_handles import open_process, process_exited
from readiness_run import (
    ReadyChildOptions,
    assert_followup_passed,
    assert_no_survivors,
    assert_prompt_run_cancelled,
    run_ready_child,
)


@pytest.mark.skipif(not hasattr(os, "pidfd_open"), reason="pidfds require Linux")
def test_process_exit_check_accepts_high_descriptor() -> None:
    """Poll a real pidfd above select's limit before and after child exit."""
    import fcntl
    import resource

    if resource.getrlimit(resource.RLIMIT_NOFILE)[0] <= 1024:
        pytest.skip("descriptor limit does not permit a high pidfd")
    with subprocess.Popen(["sleep", "30"]) as child:
        handle = os.pidfd_open(child.pid)
        high = None
        try:
            high = fcntl.fcntl(handle, fcntl.F_DUPFD_CLOEXEC, 1024)
            assert not process_exited(handle), "the low pidfd must observe the live child"
            assert not process_exited(high), "the high pidfd must observe the live child"
            child.terminate()
            child.wait(timeout=5)
            assert process_exited(handle), "the low pidfd must observe the exited child"
            assert process_exited(high), "the high pidfd must observe the exited child"
        finally:
            os.close(handle)
            if high is not None:
                os.close(high)
            if child.poll() is None:
                child.kill()
                child.wait(timeout=5)


def test_readiness_child_spawn_failure_closes_server(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    """A refused child launch must close the already-started HTTP server."""
    servers = []
    start_server = readiness_run.hanging_server

    def tracked_server(event):
        server, url = start_server(event)
        servers.append(server)
        return server, url

    def refused_spawn(*args, **kwargs):
        raise OSError("injected spawn failure")

    monkeypatch.setattr(readiness_run, "hanging_server", tracked_server)
    monkeypatch.setattr(readiness_run.subprocess, "Popen", refused_spawn)
    with pytest.raises(OSError, match="injected spawn failure"):
        readiness_run.run_ready_child(tmp_path, CHILD)
    assert len(servers) == 1, "the fixture server must have been started"
    assert servers[0].socket.fileno() == -1, "the fixture socket must be closed"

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


def test_absolute_paths_construct_a_pool_without_a_working_directory(
    tmp_path: Path,
) -> None:
    """Absolute configuration must not need the process working directory."""
    child = tmp_path / "missing_cwd_child.py"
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


def test_an_owned_scratch_collision_is_rejected(tmp_path: Path) -> None:
    """A fresh process cannot adopt a pre-existing generated scratch name."""
    child = tmp_path / "collision_child.py"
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


def test_an_interrupted_readiness_wait_raises_run_cancelled(
    tmp_path: Path,
) -> None:
    """SIGINT during the readiness wait returns RunCancelled promptly."""
    outcome = run_ready_child(
        tmp_path,
        CHILD,
        ReadyChildOptions(
            child_name="interrupt_child.py",
            pre_signal_survivor_message=(
                "the owned survivor from the blocked readiness wait must exist"
                " before SIGINT"
            ),
        ),
    )
    assert_prompt_run_cancelled(outcome)
    assert_no_survivors(outcome, "the cancelled case")
    assert_followup_passed(outcome, "a clean follow-up case after verified cleanup")


def test_a_reused_pid_identity_is_rejected_without_signalling() -> None:
    """A marker's creation identity is checked before opening a process handle."""
    handle = open_process(os.getpid(), "0")
    assert handle is None, (
        "a pidfd must not be returned when the live process identity does not"
        " match the marker"
    )
