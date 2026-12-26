"""Template for the readiness forwarding wrapper script used by Python tests."""

READINESS_WRAPPER_TEMPLATE = """#!/usr/bin/env python3
import json
import os
import subprocess
import sys
import time
from pathlib import Path

REAL = {real!r}
MARKER = {marker!r}
SURVIVOR = {survivor!r}
LOG = {log_path!r}
CLOSE_STARTED = {close_started!r}
CLOSE_GATE = {close_gate!r}

def log(message):
    with open(LOG, "a", encoding="utf-8") as handle:
        handle.write(message + "\\n")

def process_identity():
    with open("/proc/self/stat", encoding="utf-8") as handle:
        fields = handle.read().rsplit(")", 1)[1].split()
    return str(os.getpid()) + " " + fields[19]

args = sys.argv[1:]
log("INVOKE " + " ".join(args))
data = sys.stdin.buffer.read() if "close" not in args else b""
if "close" in args:
    started_at = time.monotonic()
    log("CLOSE_START %.6f" % started_at)
    log("ROOT_AT_CLOSE=" + ("1" if Path.cwd().parent.is_dir() else "0"))
    marker_tmp = CLOSE_STARTED + ".tmp"
    with open(marker_tmp, "w", encoding="utf-8") as handle:
        handle.write(process_identity())
    os.replace(marker_tmp, CLOSE_STARTED)
    if CLOSE_GATE:
        gate = Path(CLOSE_GATE)
        gate_deadline = time.monotonic() + 30.0
        while not gate.exists() and time.monotonic() < gate_deadline:
            time.sleep(0.005)
        # Gated tests intercept the readiness wait, so no real CLI session was
        # opened. Finishing here keeps this close inside the cancellation cap,
        # which bounds the whole wrapper invocation.
        completed_code = 0
    else:
        completed = subprocess.run([REAL, *args])
        completed_code = completed.returncode
    log("CLOSE_END %.6f" % time.monotonic())
    root = Path.cwd().parent
    log("ROOT_AFTER_CLOSE=" + ("1" if root.is_dir() else "0"))
    sys.exit(completed_code)
commands = []
if data:
    try:
        parsed = json.loads(data)
    except ValueError:
        parsed = []
    if isinstance(parsed, list):
        commands = parsed
is_readiness = (
    bool(commands)
    and isinstance(commands[0], list)
    and bool(commands[0])
    and commands[0][0] == "wait"
)
if is_readiness and not os.path.exists(MARKER):
    init = r'''trap '' TERM; awk '{{print $1, $22}}' /proc/$$/stat > "$1.tmp" && mv "$1.tmp" "$1"; while :; do sleep 1; done'''
    descendant = subprocess.Popen(
        ["/usr/bin/setsid", "/bin/sh", "-c", init, "sh", SURVIVOR],
        stdin=subprocess.DEVNULL,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    deadline = time.monotonic() + 5.0
    while not os.path.exists(SURVIVOR) and time.monotonic() < deadline:
        time.sleep(0.01)
    if not os.path.exists(SURVIVOR):
        descendant.kill()
        descendant.wait(timeout=5)
        sys.stderr.write("the owned survivor did not publish its pid in time\\n")
        sys.exit(1)
    marker_tmp = MARKER + ".tmp"
    with open(marker_tmp, "w", encoding="utf-8") as handle:
        handle.write(process_identity())
    os.replace(marker_tmp, MARKER)
    time.sleep(120)
    sys.exit(0)
completed = subprocess.run([REAL, *args], input=data if data else None)
sys.exit(completed.returncode)
"""
