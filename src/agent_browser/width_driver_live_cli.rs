//! A stand-in agent-browser CLI for the adapter's live lanes.
//!
//! The live lanes drive the production runner and process table, so they need a
//! command that behaves like the real CLI's launch and batch surface while it
//! can also misbehave on demand: leave a detached descendant holding the batch
//! pipe, leave a labelled stranger in its own session, or block in `close`. The
//! script is written per test so the behaviour, marker, and handoff directory
//! are literals.
//!
//! [`Behaviour`] is the module's single dial; [`write_cli`] materialises it.

use std::path::{Path, PathBuf};

use cap_std::{
    ambient_authority,
    fs::{Dir, Permissions, PermissionsExt as _},
};

/// What the stand-in CLI does for one batch.
#[derive(Clone, Copy)]
pub(super) enum Behaviour {
    /// Emits well-formed rows and exits, leaving nothing behind.
    Control,
    /// Leaves a detached descendant holding the batch pipe.
    PipeHolder,
    /// Leaves a stranger that names the session in its arguments but inherits
    /// none of the lease environment.
    Stranger,
    /// Does both at once: the mixed case the ownership rule must separate.
    Mixed,
    /// Answers the batch, then blocks in `close` past any sane budget.
    SlowClose,
    /// Leaves a TERM-ignoring owned survivor and blocks in `close`, so one case
    /// exercises the timed-out close and the survivor-termination path together.
    SlowCloseSurvivor,
    /// Starts a TERM-ignoring owned survivor and blocks in the readiness `wait`
    /// stage, so cancellation can be observed while the wait is in flight.
    BlockReadiness,
}

impl Behaviour {
    pub(super) const fn tag(self) -> &'static str {
        match self {
            Self::Control => "control",
            Self::PipeHolder => "pipe_holder",
            Self::Stranger => "stranger",
            Self::Mixed => "mixed",
            Self::SlowClose => "slow_close",
            Self::SlowCloseSurvivor => "slow_close_survivor",
            Self::BlockReadiness => "block_readiness",
        }
    }
}

/// The stand-in CLI; `@MODE@`, `@MARKER@` and `@HANDOFF@` are substituted.
const SCRIPT: &str = r#"#!/usr/bin/env python3
import json, os, subprocess, sys, time

MODE = "@MODE@"
MARKER = "@MARKER@"
HANDOFF = "@HANDOFF@"

def once():
    if os.path.exists(MARKER):
        return False
    open(MARKER, "w").close()
    return True

def record(name, pid):
    with open(os.path.join(HANDOFF, name), "w") as handle:
        handle.write(str(pid))

def spawn_holder():
    # Detached into its own session, so the runner's group kill cannot reach
    # it, and holding this process's stdout, so the batch pipe stays open.
    child = subprocess.Popen(["/usr/bin/setsid", "/bin/sleep", "60"],
                             stdout=sys.stdout.fileno())
    record("holder.pid", child.pid)

def spawn_stranger(namespace):
    # The namespace is an argument, never an inherited value: exactly the
    # labelled stranger the ownership rule must refuse to signal.
    child = subprocess.Popen(
        ["/usr/bin/setsid", "/bin/sh", "-c",
         "trap '' TERM; while :; do sleep 1; done", namespace],
        env={"PATH": "/usr/bin:/bin"}, stdin=subprocess.DEVNULL,
        stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    record("stranger.pid", child.pid)

def spawn_owned_survivor():
    # Inherits this process's environment, so the lease values the adapter wrote
    # (session namespace, home and runtime paths) are carried, which is exactly
    # what makes the process verified-owned. It ignores TERM, so only the KILL
    # after the survivor grace can end it. The child publishes its own pid only
    # after it has completed setsid and installed the TERM trap, so a test that
    # waits for `survivor.pid` knows TERM cannot stop it before cleanup runs.
    pid_file = os.path.join(HANDOFF, "survivor.pid")
    init = (
        "trap '' TERM; "
        "printf '%s' \"$$\" > \"$1.tmp\" && mv \"$1.tmp\" \"$1\"; "
        "while :; do sleep 1; done"
    )
    subprocess.Popen(
        ["/usr/bin/setsid", "/bin/sh", "-c", init, "sh", pid_file],
        stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL)

def rows(commands):
    out = []
    for command in commands:
        head = command[0] if command else ""
        sub = command[1] if len(command) > 1 else ""
        if head == "open":
            result = {"launched": True}
        elif head == "set":
            result = {"mobile": False, "deviceScaleFactor": 1}
        elif head in ("navigate", "wait"):
            result = {}
        elif head == "get" and sub == "count":
            result = {"count": 1}
        elif head == "get" and sub == "box":
            result = {"x": 0, "y": 0, "width": 720, "height": 100}
        elif head == "is":
            result = {"visible": True}
        elif head == "eval":
            script = command[1] if len(command) > 1 else ""
            if script.startswith("[window.innerWidth"):
                result = {"result": [1280, 800, 1, 0, 0, 1280, 800]}
            elif script.startswith("(async"):
                result = {"result": True}
            elif "localStorage" in script:
                result = {"result": None}
            elif "getComputedStyle" in script:
                result = {"result": "none"}
            else:
                result = None
        else:
            result = None
        out.append({"command": command, "success": True, "result": result, "error": None})
    return out

args = sys.argv[1:]
namespace = args[args.index("--namespace") + 1] if "--namespace" in args else ""
if "close" in args:
    if MODE in ("slow_close", "slow_close_survivor"):
        time.sleep(40)
    sys.exit(0)
commands = json.load(sys.stdin)
if (MODE == "block_readiness" and commands and commands[0]
        and commands[0][0] == "wait"):
    record("readiness.pid", os.getpid())
    if once():
        spawn_owned_survivor()
        time.sleep(60)
mode_rows = rows(commands)
if MODE in ("pipe_holder", "mixed", "stranger", "slow_close_survivor") and once():
    if MODE in ("pipe_holder", "mixed"):
        spawn_holder()
    if MODE in ("stranger", "mixed"):
        spawn_stranger(namespace)
    if MODE == "slow_close_survivor":
        spawn_owned_survivor()
json.dump(mode_rows, sys.stdout)
sys.stdout.flush()
"#;

/// Returns a path as an escaped Python string literal body.
///
/// The path is interpolated into the stand-in's source, so a quote or backslash
/// must not end the literal early.
fn path_text(path: &Path) -> Result<String, String> {
    let text = path
        .to_str()
        .ok_or_else(|| format!("{} is not valid UTF-8", path.display()))?;
    Ok(text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Writes the stand-in CLI into `root` and returns its path.
pub(super) fn write_cli(root: &Path, behaviour: Behaviour) -> Result<PathBuf, String> {
    let handoff = root.join("handoff");
    Dir::create_ambient_dir_all(&handoff, ambient_authority())
        .map_err(|error| format!("cannot create the handoff directory: {error}"))?;
    let script = SCRIPT
        .replacen("@MODE@", behaviour.tag(), 1)
        .replacen("@MARKER@", &path_text(&handoff.join("spawned"))?, 1)
        .replacen("@HANDOFF@", &path_text(&handoff)?, 1);
    let directory = Dir::open_ambient_dir(root, ambient_authority())
        .map_err(|error| format!("cannot open the stand-in root: {error}"))?;
    directory
        .write("stand-in-cli", script)
        .map_err(|error| format!("cannot write the stand-in CLI: {error}"))?;
    directory
        .set_permissions("stand-in-cli", Permissions::from_mode(0o755))
        .map_err(|error| format!("cannot make the stand-in CLI executable: {error}"))?;
    Ok(root.join("stand-in-cli"))
}
