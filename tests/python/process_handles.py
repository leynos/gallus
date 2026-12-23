"""Identity-safe process handles for Python test cleanup.

A process identifier (PID) is only a number and can be reused after a process
exits. A process-handle descriptor is an operating-system pidfd bound to the
original process, so saving one avoids signalling an unrelated replacement.
"""

from __future__ import annotations

import os
import select
import signal
import time


def open_process(pid: int) -> int | None:
    """Opens a process-handle descriptor for a live PID.

    Parameters
    ----------
    pid : int
        Process identifier that is known to be alive when the handle is opened.

    Returns
    -------
    int | None
        A process-handle descriptor bound to the original process, or ``None``
        when that process has already exited.

    Raises
    ------
    OSError
        If the operating system refuses the handle for any reason other than
        the process being gone.
    """
    try:
        return os.pidfd_open(pid, 0)
    except ProcessLookupError:
        return None


def process_exited(pidfd: int | None) -> bool:
    """Reports whether the process bound to a handle has exited.

    Parameters
    ----------
    pidfd : int | None
        Process-handle descriptor from :func:`open_process`, or ``None`` when
        the process was already gone.

    Returns
    -------
    bool
        ``True`` when the process has exited or no handle was available.
    """
    if pidfd is None:
        return True
    readable, _, _ = select.select([pidfd], [], [], 0)
    return bool(readable)


def wait_for_process_exit(pidfd: int | None, timeout: float) -> bool:
    """Waits up to ``timeout`` seconds for a process handle to report exit.

    Parameters
    ----------
    pidfd : int | None
        Process-handle descriptor from :func:`open_process`, or ``None`` when
        the process was already gone.
    timeout : float
        Maximum seconds to wait for the process to exit.

    Returns
    -------
    bool
        ``True`` when the process bound to the handle has exited before the
        timeout, or no handle was needed.
    """
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if process_exited(pidfd):
            return True
        time.sleep(0.01)
    return process_exited(pidfd)


def kill_process(pidfd: int | None) -> None:
    """Kills the process bound to a handle and consumes the descriptor.

    Parameters
    ----------
    pidfd : int | None
        Process-handle descriptor from :func:`open_process`, or ``None`` for no
        process. The descriptor is closed even when the process already exited.

    Raises
    ------
    OSError
        If closing the descriptor fails.
    """
    if pidfd is None:
        return
    try:
        signal.pidfd_send_signal(pidfd, signal.SIGKILL)
    except ProcessLookupError:
        pass
    finally:
        os.close(pidfd)
