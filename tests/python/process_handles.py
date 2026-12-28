"""Identity-safe process handles for Python test cleanup.

A process identifier (PID) is only a number and can be reused after a process
exits. A process-handle descriptor is an operating-system pidfd bound to the
original process, so saving one avoids signalling an unrelated replacement.
Markers publish a PID together with the kernel start-time identity, which is
checked before a descriptor is accepted.
"""

from __future__ import annotations

import errno
import os
import select
import signal
import time
from pathlib import Path


def process_start_time(pid: int) -> str | None:
    """Returns a process's kernel creation identity from ``/proc/<pid>/stat``.

    Parameters
    ----------
    pid : int
        Process identifier whose start-time field is read.

    Returns
    -------
    str | None
        The start-time field (field 22) or ``None`` when the process is gone
        or its stat record cannot be parsed.
    """
    try:
        stat = Path(f"/proc/{pid}/stat").read_text(encoding="utf-8")
    except OSError:
        return None
    tail = stat.rsplit(")", 1)
    if len(tail) != 2:
        return None
    fields = tail[1].split()
    return fields[19] if len(fields) > 19 else None


def read_process_marker(path: Path) -> tuple[int, str]:
    """Reads a PID and its published creation identity from a marker file.

    Parameters
    ----------
    path : Path
        Marker containing ``<pid> <start-time>``.

    Returns
    -------
    tuple[int, str]
        The published process identifier and start-time identity.

    Raises
    ------
    ValueError
        If the marker does not contain exactly two fields.
    """
    fields = path.read_text(encoding="utf-8").split()
    if len(fields) != 2:
        raise ValueError(
            f"process marker {path} must contain a pid and start time: {fields!r}"
        )
    return int(fields[0]), fields[1]


def open_process(pid: int, expected_start_time: str) -> int | None:
    """Opens a process-handle descriptor bound to a verified process identity.

    The descriptor is opened before reading the live identity, so a PID that
    was reused between reading a marker and opening binds the replacement only
    long enough to detect the mismatch. A mismatch closes the descriptor
    without signalling. A numeric PID can outlive its process while a
    surviving child keeps it as a process-group or session identifier; the
    kernel then reports ``EINVAL`` rather than ``ESRCH`` because the PID
    structure still exists without a live thread-group leader. Both outcomes
    mean the identified process is gone.

    Parameters
    ----------
    pid : int
        Process identifier recorded in a marker.
    expected_start_time : str
        Creation start time published with ``pid``.

    Returns
    -------
    int | None
        A process-handle descriptor bound to the identified process, or
        ``None`` when that process has exited or the identity differs.

    Raises
    ------
    OSError
        If the operating system refuses the handle for any reason other than
        the process being gone.
    """
    try:
        pidfd = os.pidfd_open(pid, 0)
    except ProcessLookupError:
        return None
    except OSError as error:
        if error.errno == errno.EINVAL:
            return None
        raise
    if process_start_time(pid) != expected_start_time:
        os.close(pidfd)
        return None
    return pidfd


def open_marker_process(path: Path) -> tuple[int, int | None]:
    """Reads a process marker and opens a verified process handle.

    Parameters
    ----------
    path : Path
        Marker containing ``<pid> <start-time>``.

    Returns
    -------
    tuple[int, int | None]
        The marker's PID and a process-handle descriptor for the matching live
        process, or ``None`` when it has exited or its PID was reused.

    Raises
    ------
    ValueError
        If the marker is malformed.
    OSError
        If the operating system refuses the handle for a reason other than the
        process being gone.
    """
    pid, start_time = read_process_marker(path)
    return pid, open_process(pid, start_time)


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
    poller = select.poll()
    poller.register(pidfd, select.POLLIN)
    events = poller.poll(0)
    if any(flags & (select.POLLERR | select.POLLNVAL) for _, flags in events):
        raise OSError("cannot poll the process handle")
    return any(flags & select.POLLIN for _, flags in events)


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
