# ADR 0002: Width profile, proof linkage, and browser ownership

Status: Proposed. Owner acceptance required.

## Context

Roadmap task 1.1.2 delivers one Python call that checks a real page's width
against a Galen-compatible contract. The pinned `galen-core-v1` harness (ADR
0001) supplies syntax and semantic answers, but it does not measure a browser,
expose a Python API, or prove the production classifier. The admitted slice
must fit the first Python workflow without claiming height, visibility,
fractional widths, other engines, warm reuse, or parallel scheduling.

## Decision

In the context of the first Python width check, facing a Galen oracle that
accepts reversed bounds and a browser that reports fractional geometry, the
decision is:

1. Admit exactly one `width` predicate per compiled contract, written as
   `width L to U px` or `width L px`, with inclusive integer bounds in
   `0..=2,147,483,647`. Reject reversed bounds, fractional bounds, comparison
   and approximate forms, `height`, `visible`, percentages, nested sections,
   multiple declarations, and empty selections before any browser starts.
2. Keep the classifier in `src/width.rs` as a pure kernel with checked
   constructors. Verify it with Verus through a generated file whose executable
   bodies are copied verbatim from production; widen the two data types' fields
   only in the generated copy so specifications can name their contents. Run
   the proof as the host-only `make verify-width` lane, outside ordinary gates.
3. Wrap agent-browser 0.45.0 as a process adapter. Each case owns one unique
   session, namespace, home directory, daemon, and browser tree; it sends one
   `batch --json --bail` request with argument vectors and fixed scripts, waits
   for the readiness marker and two stable frames, performs one read-only probe
   pass, and closes within a five-second cleanup budget. The budget is
   best-effort: a synchronous termination or recursive directory removal that
   has already started can finish after the deadline, so the case returns near
   rather than strictly within it (see the accepted 30-second whole-case
   residual in the ExecPlan). Cleanup failure quarantines the adapter; there
   are no retries, no queue, and no warm reuse.
4. Pin Chrome for Testing 159.0.8154.6 and its matching driver for both the
   Selenium reference lane and the agent-browser lane, provisioned under
   `target/` from committed SHA-256 checksums.
5. Put the Python boundary in a separate workspace extension crate under
   `python/`, built from source with a pinned maturin into a local virtual
   environment. PyO3 never enters the core library's dependency graph, and no
   Java, JSON, process handle, or browser type crosses the domain boundary.

## Amendment (2026-12-14): ownership is verified, not attributed

Item 3 above says each case owns one session, namespace, home, daemon, and
browser tree. It did not say how that ownership is proven at teardown, and the
first implementation proved it wrongly: it treated any process whose command
line contained the namespace as owned and killed it. Inspection of the pinned
agent-browser 0.45.0 revision and of live `/proc` entries shows why that is
unsound in both directions.

- The Rust CLI spawns its Node daemon with `pre_exec { libc::setsid() }` and
  `DETACHED_PROCESS` on Windows. The daemon, Chrome, and Chrome's crashpad
  handler therefore leave the process group the adapter creates, so group
  teardown — the mechanism Cuprum's ADR 0021 offers where the platform supports
  it — cannot contain this workload. A descendant that calls `setsid` is the
  documented escape in that ADR, and agent-browser is that descendant.
- Chrome and its crashpad handler carry the session only in their environment.
  A command-line match alone therefore misses the real workload, so a clean
  scan could certify a slot that still had a live browser.
- Crashpad handlers are reparented to `systemd --user`, an unrelated process.
  A command-line match cannot see them, and a process that merely mentions a
  session in its arguments is not the case's to kill.

The decision is unchanged in intent and stricter in evidence. A process is
owned only when its environment contains an exact lease value: the session or
namespace marker, or the case's home or runtime directory path. A process that
carries only a label in its arguments is unverified: it is reported, never
signalled, and quarantines the slot instead of being reused. A
permission-refused or reaped `/proc` entry is not evidence either way. The
regression the review requested pins both halves: a labelled stranger must be
left alone, and an unverified process must block reuse rather than be counted
as clean.

## Amendment (2026-12-18): cleanup deadline is best-effort

The best-effort qualification of item 3's five-second cleanup budget is
recorded here so the accepted limit is not mistaken for a strict deadline. The
budget bounds when cleanup steps are requested, not their duration: a
synchronous termination command or recursive directory removal that has already
started can finish after it, and directory removal can start after the deadline
when earlier steps overrun. A case may therefore return after the five-second
cleanup budget and the 30-second whole-case budget. Issue #25 tracks the strict
bound with asynchronous teardown. The original decision and runtime ownership
design remain accepted.

## Amendment (2026-12-23): staged execution, prompt cancellation, and strict caller budget

Issue #25 closes the strict-deadline question left open by the 2026-12-18
amendment for the caller-visible bound, and changes item 3 from one batch to
three staged invocations on the same lease: setup, a single readiness `wait`
command, and the read-only probe pass. Staging makes the readiness wait an
observable process that a per-invocation cancellation token can terminate
promptly. A Python SIGINT cancels the in-flight case and raises `RunCancelled`
with the latest validated partial `CaseResult`; cleanup continues in the native
supervisor, which keeps admission and the slot until the close, verified
survivor scan and removals finish. A deadline expiry returns a pending-cleanup
failure while the supervisor retains ownership; a later failed verification
quarantines the adapter. After a cancellation the graceful `close` gets at most
a one-second cap so the verification and removal steps retain their allowance;
stopping at that cap is not a close failure, and verified survivor inspection
decides whether termination was confirmed. Recursive directory removal and
synchronous termination commands still have no interruptible form and remain
the accepted residual: cleanup already started can finish after the 30-second
budget. The injected-clock contract changes accordingly - once the deadline has
passed, verified survivor inspection still runs with one fresh bounded cleanup
allowance instead of being skipped. A termination that crosses the deadline
starts that one allowance for the required post-termination rescan; an
allowance already started is reused exactly and never renewed. The adapter
classifies raw exit status into `BatchOutcome` before constructing the domain
cancellation failure, and injects its monotonic clock into the supervised
caller wait and system runner so deadline paths share one clock. The original
decisions remain accepted.

## Amendment (2026-12-23): admission withdrawal and caller accounting

A cleanup that fails verification withholds process-wide browser admission as
well as quarantining the adapter: the adapter reports `Quarantined`, while
another adapter in the same process reports `Busy` until the process ends. This
prevents a fresh adapter from overlapping a possibly live browser tree after a
failed or truncated survivor scan, a surviving owned process, or an unverified
process. Ownership verification is derived from the survivor rescan alone: a
close, removal, or termination failure whose rescan is clean is
ownership-verified and does not withhold admission, while the failure is still
reported and the owning adapter remains quarantined.

Caller deadline accounting begins before dispatch: both the Rust `measure` path
and the Python `check` path capture their start instant before starting or
registering the supervised run. Pending expiry records the caller's measured
elapsed wait outside the state lock, and returns the completed result without
an expiry event when completion wins the race. A batch start event is emitted
only after the child confirms stdin handoff, whose time is subtracted from the
wait budget. Stage failures are published together with the aggregate batch
outcome in one state update so a snapshot cannot pair a failure with a stale
batch outcome. The Python boundary preserves a non-`KeyboardInterrupt`
signal-handler exception's type and message, attaches the partial report when
one exists, and raises `RunCancelled` without a report or invented session when
interrupted before lease evidence exists. Python `BrowserViewPool.close()`
gates scratch-root removal on verified cleanup: an unverified cleanup record is
preserved across register pruning and repeated close calls, `close` returns an
error without removing the root, and `Drop` logs the unverified cleanup while
leaving the root in place. A process failure carries the observed aggregate
batch outcome so a non-zero exit followed by output-collection failure still
reports a failed batch. The original decisions remain accepted.

## Amendment (2026-12-23): caller-boundary telemetry and injected timing

The caller handle is kept to run state, waiting and cancellation control.
`CaseRun::wait_until`, `wait_until_since` and `expire_wait` are read-only in
effect: they return a `WaitOutcome` carrying the final or partial outcome and
the observed expiry interval. A caller that records a cancellation request or a
pending wait expiry does so through `CaseRunObserver` at its boundary;
`CaseRun::cancel` only signals the token. Domain result rendering moved out of
the handle into `render_case_result`, called at the Rust caller edge, in the
Python wait loop and by tests. The Python pool and its cancellation wait loop
share an injected monotonic `Clock` for dispatch timing, pending-expiry elapsed
time and lifecycle logging instead of reading `Instant::now()` directly. The
outstanding-supervisor gauge handle is resolved once at registration and reused
for the matching decrement on drop, so registration and drop reach the same
recorder even across threads; a recorder installed after registration does not
observe that supervisor, and a thread-local recorder on the registering thread
receives both updates. The gauge is updated by +1 and -1 on the same
registration and drop paths that own each adapter's `Outstanding` count under
the lock `drain` waits on, updating before idle waiters are notified, so every
adapter contributes to one aggregate without a process-wide static counter and
drain tracks the matching per-adapter registrations. Metrics scenarios run in
isolated child test processes so the global debugging recorder is safe under
both nextest and the `cargo test` fallback. A generated operation-sequence
property test drives cancel-before-lease, deadline expiry, verified cleanup,
failed cleanup, termination error with a clean rescan, and drain events against
real supervisor admission and slot state. The original decisions remain
accepted.

## Amendment (2026-12-23): supervisor panics fail closed on cleanup ownership

A supervisor panic after lease ownership is acquired no longer releases
process-wide admission or loses the cleanup record. The supervisor phase owns
the slot and admission through one guard: it records the terminal outcome and
whether cleanup ownership was verified before any telemetry callback runs,
marks the slot quarantined, and releases the slot and admission (withholding
admission when ownership is unverified) before emitting quarantine and outcome
telemetry. A panic in telemetry therefore cannot release a possibly live
browser tree. If unwinding skips normal release, the guard's drop keeps
admission withheld, quarantines the slot when a lease was owned, and forwards
the pending cleanup record to the outer panic handler. A panic before lease
ownership owns no process tree: it releases admission and records no cleanup
failure, while a poisoned slot lock still fails closed. `CaseRun::finish`
derives its unverified-cleanup flag from the cleanup record and verification
result, so `BrowserViewPool.close()` retains the scratch root and reports the
original cleanup failure after a panic. One-shot panic regressions run in
isolated child processes for both the core adapter and the Python pool. The
original decisions remain accepted.

## Amendment (2026-12-24): shared launch deadline and real readiness acceptance

The supervisor now shares the caller's original start instant instead of
starting a fresh budget when it is dispatched. `CaseRun::start` captures the
adapter clock at start, `CaseRun::start_at` accepts the caller's pre-dispatch
instant, and the Rust `measure` and Python `check` paths pass that instant so
dispatch and lease-acquisition delay count against the same whole-case
deadline. An expired dispatch is rejected before opening a case or taking a
lease, and an expired lease is rejected before launching any measurement stage;
both report a timeout whose detail is `dispatch` and launch no child. When a
lease was already acquired, cleanup still runs its verified survivor scan and
directory removals, but skips graceful `close` because no session was launched
and no child may be spawned after the launch budget expired. The system runner
rejects a zero-budget command before spawning a child and keeps cancellation
ahead of timeout. The deterministic seams for these deadline paths are
`ManualClock`, `GatedAdmission`, and `LeaseGateClock` in
`width_driver_deadline_support.rs`. The Python readiness acceptance test now
forwards the readiness batch to the pinned CLI and publishes the real CLI
identity only after observing it in the daemon Unix-socket wait, so SIGINT
interrupts a real in-flight wait rather than a blocked stand-in. The original
decisions remain accepted.

## Amendment (2026-12-24): telemetry panics preserve completion and pool ownership

The supervisor thread's outer panic guard now covers entering the inherited
caller span, so a tracing subscriber panicking on span entry still publishes a
terminal `CaseRun` outcome and releases waiters. Python
`BrowserViewPool::close` keeps its run handles in `PoolState` until the wait
completes and `wait_for_runs` records the first unverified cleanup detail
through a callback before emitting warning telemetry. A telemetry panic during
close therefore leaves pending cleanup owned and retains the unverified failure
for a later `close()` retry, which reports the failure without removing the
scratch root. Isolated one-shot panic regressions cover wait telemetry, the
unverified warning and span entry; the pool test stranger's cleanup opens a
pidfd with the `rustix` development dependency only while the recorded
`/proc/<pid>/stat` start time matches and signals that handle instead of a raw
PID. The original decisions remain accepted.

## Amendment (2026-12-24): stage deadlines and atomic readiness handoff

Measurement stages now carry a `Deadline` that is an absolute case-deadline
instant computed before command encoding and tracing, rather than a remaining
duration re-applied when the runner starts. A supervisor delayed between budget
calculation and stage launch therefore cannot spawn a child after the deadline:
the system runner rejects the expired launch without spawning, and the stage is
recorded as not launched so cleanup skips graceful `close` for a session that
never started while still verifying survivors and removing directories. Cleanup
close keeps its relative budget measured from launch. The Python forwarding
readiness wrapper now writes a final ready marker only after both process
identities and the readiness log exist, and the acceptance test waits for that
marker; a gated publication regression proves the ready marker is hidden while
the gate is held, appears after release, and never appears when the wrapper is
interrupted first. The original decisions remain accepted.

## Amendment (2026-12-24): bounded launch cancellation and cleanup continuation

The launch boundary now checks the cancellation token immediately before
spawning as well as before command encoding, so a request that arrives while a
stage launch is gated cannot start a child. The system runner anchors both the
stdin handoff wait and the child wait to the original launch instant and caps
them by the same absolute deadline, so spawn or pipe-setup delay cannot grant a
fresh wait budget; a gated test delays the path after deadline resolution and
verifies the child is timed out promptly.

A survivor scan whose walk crosses the original whole-case deadline is retried
once under the one fresh bounded verification allowance. If the retry finds an
owned survivor, cleanup still terminates it and performs the required rescan;
if the retry is truncated again, cleanup fails closed and withholds admission.
A scan that already used the fresh allowance never starts another, so an
expired rescan is not renewed. Caller snapshots now read the cleanup evidence
the supervisor publishes before telemetry: while telemetry is stalled, a
deadline or polling expiry reports the known cleanup failure alongside the
unfinished handoff, and an interrupt snapshot includes that failure rather than
omitting cleanup. The Python readiness acceptance wrapper runs the forwarded
CLI under `strace` and publishes the real identity only after the serialized
`wait` request for the requested selector has been written and the real CLI is
blocked in the daemon socket wait, making the witness command-specific; the
handoff regressions wait for a complete `REAL_READINESS` log entry rather than
just the log file's existence. The original decisions remain accepted.

## Amendment (2026-12-24): drop telemetry panics and inherited-span witnesses

The Python pool distinguishes close from drop when tracing subscriber telemetry
panics. `close()` propagates the panic immediately because the pending run
handles remain registered for a retry; `Drop` cannot rely on a later retry, so
it captures the first telemetry panic, still awaits every drained supervisor,
and resumes the panic only after all waits complete. An isolated-child
regression proves the drop thread stays blocked while cleanup is gated, then
reports the retained unverified cleanup and scratch root after the panic
unwinds. The close wait regression now releases its cleanup gate only after the
retry has reached its pending wait, so a retry that returned early cannot pass
by releasing cleanup before the wait starts. The cancellation test wrappers
accept a disconnected release channel once cancellation has been requested,
because a cancelled wait may exit before the release send.

The caller-span panic regression now installs a subscriber whose `current_span`
reports the entered caller span and whose `enter` panics only for that span ID,
so the supervisor's inherited span entry is reached and exercised. This test
uses `tracing-core` as a development dependency for `span::Current`; the crate
is already present transitively through `tracing` and enters no runtime code.
The design and migration documentation now describe unverified cleanup as the
condition that withholds admission and avoid second-person wording. The
original decisions remain accepted.

## Amendment (2026-12-24): pre-spawn deadline recheck and post-spawn wait

`SystemRunner::run_observed` now rechecks both cancellation and the absolute
deadline immediately before spawning, so a request or expiry that arrives
during deadline resolution or command encoding rejects the launch without
starting a child. Scheduling and the OS spawn are not atomic, so the recheck
bounds rather than eliminates the interval between observation and child start.
The launch deadline regressions live in `width_driver_process_deadline.rs`: one
gates the second clock read after resolution and proves no child starts after
expiry, and another gates the first clock read after the child starts, advances
past the original wait allowance, and proves the original deadline governs the
timeout with the child terminated, reaped and absent from its process group.
The original decisions remain accepted.

## Amendment (2026-12-26): start-event panic guard and Python expiry coverage

The system runner now emits the batch start event inside a catch guard. If a
tracing subscriber panics while handling that event, the runner terminates and
reaps the direct child before resuming the panic, so telemetry cannot leave an
unreaped process behind. When the reap grace expires or the wait fails, the
teardown failure in `process_reap.rs` retains the unreaped handle and hands it
to a detached reaper on drop instead of abandoning the child. A refused reaper
start recomputes remaining grace at the wait boundary, a deferred wait that
does not confirm the reap retains it too, and `process_retention.rs` keeps
polling retained children through a retry worker or a persistent process-wide
reaping owner until reaped. The runner establishes that owner before launching
a child and refuses the launch if it cannot start, so a failed retry-worker
start cannot strand a child without an independent poller. Neither failure path
blocks past the deadline or reports an unconfirmed reap. The event emission
lives in `process_streams.rs` just beside the handoff signal that authorizes
it. The Python drop telemetry regression synchronizes on a bounded panic-fired
handoff instead of racing the drop thread. A Python-boundary regression now
proves a whole-case budget expiry returns a pending-cleanup result carrying the
leased session evidence and records the pending-expiry event. The users' guide
qualifies the fail-closed panic rule to panics before cleanup ownership is
verified, preserving the distinction between adapter quarantine and
process-wide admission after a clean survivor rescan. The original decisions
remain accepted.

## Consequences

- The 1.1.2 profile deliberately refuses forms Galen accepts, including
  reversed ranges and duplicate declarations; the corpus records those
  distinctions as exclusions rather than weakening the recorded answers.
- Every case pays browser startup and teardown cost. Reuse remains future work
  behind a fixture restoration contract.
- The proof establishes integer interval membership and positive violation
  distances only. It does not prove Galen, browser layout, parsing, formatting,
  subprocess behaviour, or the Python bindings; those are tested at their real
  interfaces.
- The host lanes are declared for Linux x86-64 with the pinned browser, JDK 21,
  Verus, Z3, and maturin. A changed browser or verifier release is a reviewed
  pin change.

## Alternatives rejected

- Importing agent-browser as a Rust library: the inspected revision exposes no
  public Rust library target.
- Driving Playwright directly for the first slice: it would add a second
  browser protocol before the process adapter is established.
- Rounding fractional browser widths into the integer domain: the design
  excludes them from compatibility evaluation rather than inventing a value.
- Reusing one session for several cases: it would make isolation depend on an
  unproved reset.
- A PyO3 feature on the core crate: it would put Python linking and
  extension-module flags into every ordinary Rust gate.

## References

- [Technical design](../gallus-design.md), §§3–7, 9, 11, 12
- [ADR 0001: Galen oracle harness](adr-0001-galen-oracle-harness.md)
- Roadmap task 1.1.2
- ExecPlan `docs/execplans/1-1-2-python-native-real-page-width-check.md`
