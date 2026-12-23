"""Identity-safe process handles for Python test cleanup.

Saving a PID and signalling it later can race PID reuse after cleanup already
terminated the process. A pidfd stays bound to the original process, so the
fallback signal cannot reach an unrelated replacement.
"""

from __future__ import annotations

import os
import select
import signal


def open_process(pid: int) -> int | None:
    """Returns a pidfd bound to ``pid``, or ``None`` when it is already gone."""
    try:
        return os.pidfd_open(pid, 0)
    except ProcessLookupError:
        return None


def process_exited(pidfd: int | None) -> bool:
    """Reports whether the process bound to ``pidfd`` has exited."""
    if pidfd is None:
        return True
    readable, _, _ = select.select([pidfd], [], [], 0)
    return bool(readable)


def kill_process(pidfd: int | None) -> None:
    """Kills the process bound to ``pidfd`` and closes the handle."""
    if pidfd is None:
        return
    try:
        signal.pidfd_send_signal(pidfd, signal.SIGKILL)
    except ProcessLookupError:
        pass
    finally:
        os.close(pidfd)
