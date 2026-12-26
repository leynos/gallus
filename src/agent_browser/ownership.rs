//! Verified ownership of one case's process tree.
//!
//! Ownership is established at launch and verified afterwards; it is never
//! inferred from a label. The adapter owns a unique session, namespace, and
//! lease-scoped directory set. agent-browser's daemon detaches into its own
//! session (`setsid`), and Chrome and its crashpad handler carry the session
//! only in their environment, so a process group and a command-line match are
//! both insufficient evidence. A process is therefore *owned* only when its
//! environment carries a lease-scoped value; a process that merely names the
//! session in its arguments is *unverified* and is never signalled.

use std::{
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};

use cap_std::{ambient_authority, fs::Dir};

use super::trace::{Clock, SystemClock};

/// The lease-scoped identities that establish a case's ownership.
///
/// `session` and `namespace` are labels passed to agent-browser; `paths` are
/// the directories only this case uses. A label that appears in an argument is
/// not proof; an environment value copied from this case's lease is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaseOwnership {
    session: String,
    namespace: String,
    paths: Vec<PathBuf>,
}

impl CaseOwnership {
    /// Builds an ownership record from a case's session, namespace, and paths.
    ///
    /// # Parameters
    ///
    /// - `session`: the session name passed to agent-browser.
    /// - `namespace`: the namespace label passed to agent-browser.
    /// - `paths`: the lease-scoped directories written into the child's environment.
    ///
    /// # Returns
    ///
    /// An ownership record for [`scan_owned_processes`].
    #[must_use]
    pub fn new(
        session: impl Into<String>,
        namespace: impl Into<String>,
        paths: Vec<PathBuf>,
    ) -> Self {
        Self {
            session: session.into(),
            namespace: namespace.into(),
            paths,
        }
    }

    /// The labels a matching environment value may equal.
    const fn labels(&self) -> [&str; 2] { [self.session.as_str(), self.namespace.as_str()] }
}

/// The result of one ownership scan.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OwnershipScan {
    /// Processes proven to belong to the case and safe to terminate.
    pub owned: Vec<u32>,
    /// Processes that carry only a label match; ownership is unproven.
    pub unverified: Vec<u32>,
}

/// The process inspection and termination operations the adapter depends on.
pub(crate) trait ProcessTable: Send + Sync {
    /// Returns the owned and unverified processes for one case.
    fn scan(&self, ownership: &CaseOwnership) -> Result<OwnershipScan, String>;

    /// Returns the owned and unverified processes, stopping at `deadline`.
    ///
    /// The default ignores the deadline and clock, so a fake need not model
    /// time.
    fn scan_before(
        &self,
        ownership: &CaseOwnership,
        _deadline: Option<Instant>,
        _clock: &dyn Clock,
    ) -> Result<OwnershipScan, String> {
        self.scan(ownership)
    }

    /// Sends TERM to the verified processes, then KILL those that survive
    /// `grace`.
    fn terminate(&self, processes: &[u32], grace: Duration) -> Result<(), String>;
}

/// The production process table backed by `/proc` and `kill`.
pub(crate) struct SystemProcessTable;

impl ProcessTable for SystemProcessTable {
    fn scan(&self, ownership: &CaseOwnership) -> Result<OwnershipScan, String> {
        scan_owned_processes(ownership)
    }

    fn scan_before(
        &self,
        ownership: &CaseOwnership,
        deadline: Option<Instant>,
        clock: &dyn Clock,
    ) -> Result<OwnershipScan, String> {
        scan_owned_processes_before(ownership, deadline, clock)
    }

    fn terminate(&self, processes: &[u32], grace: Duration) -> Result<(), String> {
        terminate(processes, grace)
    }
}

/// Scans `/proc` for processes owned by, or merely labelled as, one case.
///
/// A `/proc` entry that vanishes between listing and reading is skipped as
/// gone. A process whose environment carries a lease-scoped value is owned;
/// one that only names the session in its arguments is unverified and must not
/// be signalled.
///
/// # Errors
///
/// Returns a description when `/proc` cannot be listed or an entry cannot be
/// read for a reason other than the process having exited or being owned by
/// another user.
pub fn scan_owned_processes(ownership: &CaseOwnership) -> Result<OwnershipScan, String> {
    scan_owned_processes_before(ownership, None, &SystemClock)
}

/// Scans `/proc`, stopping once `deadline` passes.
///
/// A walk over every PID can outlast a case budget under load, so a bounded
/// walk returns what it has and reports the truncation by error rather than
/// silently treating the unvisited remainder as clean. `None` walks to the end.
///
/// # Errors
///
/// As [`scan_owned_processes`], and additionally when `deadline` passes before
/// every entry has been classified.
pub(crate) fn scan_owned_processes_before(
    ownership: &CaseOwnership,
    deadline: Option<Instant>,
    clock: &dyn Clock,
) -> Result<OwnershipScan, String> {
    let proc_dir = Dir::open_ambient_dir("/proc", ambient_authority())
        .map_err(|error| format!("cannot open /proc: {error}"))?;
    let entries = proc_dir
        .entries()
        .map_err(|error| format!("cannot list /proc: {error}"))?;
    let own_pid = std::process::id();
    let mut scan = OwnershipScan::default();
    for raw_entry in entries {
        if deadline.is_some_and(|limit| clock.now() >= limit) {
            return Err(SCAN_DEADLINE_ERROR.to_owned());
        }
        let entry = raw_entry.map_err(|error| format!("cannot read a /proc entry: {error}"))?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let Ok(pid) = name.parse::<u32>() else {
            continue;
        };
        if pid == own_pid {
            continue;
        }
        match classify_entry(&proc_dir, &name, ownership)? {
            Some(Found::Owned) => scan.owned.push(pid),
            Some(Found::Unverified) => scan.unverified.push(pid),
            None => {}
        }
    }
    settle(&mut scan.owned);
    settle(&mut scan.unverified);
    Ok(scan)
}

/// What one `/proc` entry turned out to be.
enum Found {
    Owned,
    Unverified,
}

fn classify_entry(
    proc_dir: &Dir,
    name: &str,
    ownership: &CaseOwnership,
) -> Result<Option<Found>, String> {
    let directory = match proc_dir.open_dir(name) {
        Ok(directory) => directory,
        Err(error) if is_unavailable(&error) => return Ok(None),
        Err(error) => return Err(format!("cannot open /proc/{name}: {error}")),
    };
    // A process whose environment cannot be read is not proven owned. Its
    // command line is still inspected, so a labelled process with an unreadable
    // environment is classified unverified and quarantines the slot; a child
    // whose environment is hidden by ptrace restrictions remains an accepted
    // residual recorded in the ExecPlan.
    let owned = read_entry(&directory, name, "environ")?
        .is_some_and(|environment| carries_lease_value(&environment, ownership));
    if owned {
        return Ok(Some(Found::Owned));
    }
    let Some(command_line) = read_entry(&directory, name, "cmdline")? else {
        return Ok(None);
    };
    Ok(names_label(&command_line, ownership).then_some(Found::Unverified))
}

/// The bounded scan error returned when its walk reaches the deadline.
pub(crate) const SCAN_DEADLINE_ERROR: &str = "the process scan reached its deadline";

/// The escaped errno for "no such process", which a `/proc` read reports when
/// the process exits between listing and reading.
const ESRCH: i32 = 3;

/// Reports whether an entry vanished, is unreadable, or was reaped mid-scan.
///
/// A vanished entry is gone. A permission refusal normally means the process
/// belongs to another user, but under ptrace restrictions it can also be a
/// same-user process whose environment is unreadable; such an entry is skipped
/// rather than assumed clean, and the accepted residual in the `ExecPlan`
/// records
/// that a child hidden this way cannot be terminated.
fn is_unavailable(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        std::io::ErrorKind::NotFound | std::io::ErrorKind::PermissionDenied
    ) || error.raw_os_error() == Some(ESRCH)
}

/// Reads one `/proc/<pid>` file, treating an unavailable entry as absent.
fn read_entry(directory: &Dir, name: &str, file: &str) -> Result<Option<Vec<u8>>, String> {
    match directory.read(file) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if is_unavailable(&error) => Ok(None),
        Err(error) => Err(format!("cannot read /proc/{name}/{file}: {error}")),
    }
}

/// Reports whether an environment value is exactly a lease-scoped identity.
///
/// The namespace marker is an exact value; the directory paths are absolute
/// paths under the case's scratch or runtime root, so a broader path that
/// merely contains the directory name cannot match.
fn carries_lease_value(environment: &[u8], ownership: &CaseOwnership) -> bool {
    environment
        .split(|byte| *byte == 0)
        .filter_map(environment_value)
        .any(|value| {
            ownership
                .labels()
                .iter()
                .any(|label| value == label.as_bytes())
                || ownership
                    .paths
                    .iter()
                    .any(|path| path.as_os_str().as_encoded_bytes() == value)
        })
}

/// Splits one `NAME=VALUE` environment entry into its value.
///
/// The slice is bounded by the first `=`, matching `VALUE` with no leading
/// `=` and no embedded delimiter. `split_once` with a predicate is avoided
/// because it is unstable on the older toolchain the linter uses.
fn environment_value(entry: &[u8]) -> Option<&[u8]> {
    let separator = entry.iter().position(|byte| *byte == b'=')?;
    entry.get(separator.saturating_add(1)..)
}

/// Reports whether an argument is exactly one of the case's labels.
fn names_label(command_line: &[u8], ownership: &CaseOwnership) -> bool {
    command_line.split(|byte| *byte == 0).any(|argument| {
        ownership
            .labels()
            .iter()
            .any(|label| argument == label.as_bytes())
    })
}

fn settle(pids: &mut Vec<u32>) {
    pids.sort_unstable();
    pids.dedup();
}

/// Sends TERM to the verified-owned processes, then KILL to those that survive
/// `grace`.
///
/// The KILL targets the exact set the caller verified, never a fresh `PID`
/// listing, and only when the process's start time is unchanged. A PID can be
/// reused during the grace period; comparing the kernel start time (field 22 of
/// `/proc/<pid>/stat`) binds the KILL to the process the scan verified, so a
/// recycled identifier is left alone. A vanished process simply absorbs the
/// signal; a live one is still ours.
pub(crate) fn terminate(processes: &[u32], grace: Duration) -> Result<(), String> {
    let identities: Vec<(u32, Option<u64>)> = processes
        .iter()
        .map(|pid| (*pid, process_start_time(*pid)))
        .collect();
    let mut failure: Option<String> = None;
    for (pid, _) in &identities {
        record_signal("-TERM", *pid, &mut failure);
    }
    thread::sleep(grace);
    for (pid, recorded) in identities {
        if recorded.is_some() && process_start_time(pid) == recorded {
            record_signal("-KILL", pid, &mut failure);
        }
    }
    failure.map_or(Ok(()), Err)
}

/// Signals one process, recording the first failure.
fn record_signal(signal: &str, pid: u32, failure: &mut Option<String>) {
    if let Err(error) = super::termination::signal(signal, pid) {
        failure.get_or_insert(error);
    }
}

/// Reads a process's start time (field 22 of `/proc/<pid>/stat`).
///
/// The `comm` field can contain spaces and parentheses, so fields are counted
/// from the last `)`. Returns `None` when the process is gone or unreadable.
/// `/proc` is opened through `cap_std` like the scan, so the capability policy
/// holds here too.
fn process_start_time(pid: u32) -> Option<u64> {
    let proc_dir = Dir::open_ambient_dir("/proc", ambient_authority()).ok()?;
    let directory = proc_dir.open_dir(pid.to_string()).ok()?;
    let stat = String::from_utf8(directory.read("stat").ok()?).ok()?;
    // `)` is ASCII, so its byte offset is a valid slice boundary.
    let tail = stat.get(stat.rfind(')')? + 1..)?;
    // Fields after `comm` begin at state (field 3); starttime is field 22,
    // which is the twentieth whitespace-separated token in the tail.
    tail.split_whitespace().nth(19)?.parse::<u64>().ok()
}
