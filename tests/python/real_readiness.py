"""Forwarding readiness wrapper for the real agent-browser CLI.

The interception wrapper used by the prompt-cancellation checks proves cleanup
of a blocked stand-in. This wrapper instead forwards every batch to the pinned
CLI, and for the first readiness batch waits for evidence specific to the
serialized readiness request (its `wait` action and selector written to the
daemon socket) while the real CLI process is blocked on that socket, before
publishing its identity and then a final ready marker. The ready marker is
written only after both process identities and the readiness log exist, so a
test that waits for it knows the complete handoff is visible and the real
readiness wait is in flight before it sends SIGINT.
"""

from __future__ import annotations

from pathlib import Path

from forwarding_wrapper_template import FORWARDING_WRAPPER_TEMPLATE

WRAPPER_MARKER_NAME = "readiness-wrapper.marker"
REAL_MARKER_NAME = "readiness-real.marker"
READY_MARKER_NAME = "readiness-ready.marker"
INVOCATION_LOG_NAME = "forwarding.log"


def forwarding_wrapper_log(root: Path) -> Path:
    """Returns the invocation log written by the forwarding wrapper."""
    return root / INVOCATION_LOG_NAME




def forwarding_readiness_wrapper(
    root: Path,
    real_agent_browser: str,
    publication_gate: Path | None = None,
    require_request_evidence: bool = False,
) -> tuple[Path, Path, Path, Path]:
    """Writes a wrapper that forwards the readiness batch to the real CLI.

    Parameters
    ----------
    root : Path
        Directory that receives the wrapper script and identity markers.
    real_agent_browser : str
        Path to the pinned agent-browser executable to forward to.
    publication_gate : Path | None
        Optional gate held before the final ready marker is published, so a
        test can prove the marker is written only after both identities and
        the log entry exist.
    require_request_evidence : bool
        When true, run the forwarded CLI under `strace` and publish the real
        identity only after the serialized readiness `wait` request for the
        requested selector has been written to the daemon socket.

    Returns
    -------
    tuple[Path, Path, Path, Path]
        The wrapper script, the wrapper identity marker, the forwarded real-CLI
        identity marker, and the final ready marker, in that order. The
        identity markers publish ``<pid> <start-time>``; the ready marker is
        written last.
    """
    wrapper_marker = root / WRAPPER_MARKER_NAME
    real_marker = root / REAL_MARKER_NAME
    ready_marker = root / READY_MARKER_NAME
    log_path = forwarding_wrapper_log(root)
    publication_gate_value = "" if publication_gate is None else str(publication_gate)
    trace_path = root / "readiness-write.trace"
    require_evidence_value = "1" if require_request_evidence else ""
    script = root / "forwarding-readiness-wrapper"
    script.write_text(
        FORWARDING_WRAPPER_TEMPLATE.format(
            real=real_agent_browser,
            wrapper_marker=str(wrapper_marker),
            real_marker=str(real_marker),
            ready_marker=str(ready_marker),
            publication_gate=publication_gate_value,
            require_evidence=require_evidence_value,
            trace_path=str(trace_path),
            log_path=str(log_path),
        ),
        encoding="utf-8",
    )
    script.chmod(0o755)
    return script, wrapper_marker, real_marker, ready_marker
