# Developer Guide

This guide explains the contributor workflow for the generated project.

## Local Workflow

Use `make all` as the public entrypoint for formatting, linting, tests, and
workflow contracts. `make lint` runs the strict YAML gate, actionlint with
shellcheck over rendered workflows, shellcheck over tracked scripts, rustdoc,
Clippy, and Whitaker. `make lint-yaml` checks every tracked YAML file with
strict yamllint, `make lint-actions` lints rendered GitHub Actions workflows,
and `make lint-shell` checks the scripts under `scripts/`. `make test` prefers
`cargo nextest run` and falls back to `cargo test` when cargo-nextest is not
available. `.config/nextest.toml` bounds every run with a slow-test and global
timeout and serializes compiler-spawning tests in a `nested-cargo` group.
`make test-ui` runs compile-time contract targets named `tests/compile_*.rs`
and reports an intentional no-op when the project has none; `make all` includes
the lane. The default run excludes those targets when they exist, because each
one builds a nested Cargo project that only the UI lane should run; nextest
rejects a filter that names no binary, so the exclusion is added only when a
target is discovered. Without nextest, `cargo test` cannot express the filter,
so `make test` and `make coverage` run the compile-time targets as ordinary
tests. With nextest, `make coverage` passes the same filter to
`cargo llvm-cov nextest`. The shared CI coverage action accepts no test filter,
so its caller runs the UI lane first and then has
`scripts/exclude-ui-targets.sh` add the same filter to the project's nextest
profile before the instrumented run; those nested Cargo builds contribute no
coverage and would bypass the serialized group. The targets stay in the crate,
so an explicit `[[test]]` declaration keeps pointing at an existing file.
`make check-fmt` verifies Rust formatting with `cargo fmt --all -- --check` and
Markdown formatting with
`mdtablefix --check --git --include-untracked --wrap --renumber
--breaks --ellipsis --fences`;
`make fmt` applies the same selection in place and formats Rust sources with
nightly `rustfmt`. The Markdown selection is Git-aware, so ignored files stay
untouched and untracked non-ignored files are formatted. `make typecheck`
type-checks without building via `cargo check`. `make audit` derives the Rust
workspace root with `cargo metadata`, logs workspace member manifests, and runs
`cargo audit` once from the workspace root. PR CI skips `make audit` and the
audit-only setup when `github.actor` is `dependabot[bot]`; that keeps
whole-lockfile advisories from blocking unrelated Dependabot PRs while human
PRs retain the audit gate. The compensating control is
`.github/workflows/audit.yml`, which runs weekly and can also be triggered
manually. `make coverage` uses `cargo llvm-cov` with `lld`.

A scheduled `.github/workflows/mutation-testing.yml` workflow also runs
`cargo-mutants` via the shared reusable workflow, daily and on manual dispatch.
It is informational and does not gate pull requests. Dependabot keeps its
pinned reusable-workflow SHA current. See the user guide's "Scheduled Mutation
Testing" section for behaviour, and promote surviving mutants into new tests.

## Tooling

Development builds use the default LLVM backend; Cranelift is
[opt-in](#opting-in-to-cranelift). On Linux targets, `.cargo/config.toml`
configures clang to link with `mold` so debug builds link quickly. Coverage
generation uses `lld` because LLVM coverage tooling expects LLVM-compatible
linker behaviour.

### Build tools and effective flags

`make check-rust-toolchain` verifies the pinned toolchain and its required
components without installing anything. `make install-build-tools` installs the
pinned `mold` release, verified against `tools/mold/SHA256SUMS`, and the
Cranelift component for the pinned nightly; `make install-cranelift` installs
only that component. `make check-build-tools` and `make check-coverage-tools`
are read-only: they report missing tools and never install. Both install
targets require `rustup`; `make install-build-tools` also needs `curl`, `tar`,
and `sha256sum` on Linux, where it downloads and verifies the pinned `mold`
archive.

The development flags live in two places. `.cargo/config.toml` supplies
`-Zthreads=8` to bare Cargo commands, and the Makefile composes the same value
into `DEV_RUST_FLAGS` for its recipes. Cargo selects one `rustflags` source
rather than merging them, so the Linux `cfg` table repeats every flag as well
as the `mold` link argument, and an assigned `RUSTFLAGS` environment variable
replaces all of them. Coverage, Whitaker, and release therefore use their own
composed routes and omit the threading default. The release route keeps
`-Zpolonius=next` only for a project whose source needs the borrow-checker
analysis; every other project clears `RUSTFLAGS` and uses stable Cargo, which
cannot parse nightly-only flags.

The host-only `width-browser` and `width-reference` lanes override `RUSTFLAGS`
with `HOST_RUST_FLAGS`. That route keeps warnings denied, the pinned `mold`
linker and the same toolchain, and never takes the opt-in Cranelift flags
because the current Cranelift release cannot compile the SHA-2 path this host
selects (`llvm.x86.sse2.pmulhu.w`). Ordinary gates, including `make test`,
continue to use `DEV_RUST_FLAGS`; only the live browser lanes take the host
route.

#### Opting in to Cranelift

Override the development code generation flags on the command line:

```sh
make test DEV_CODEGEN_FLAGS="-Zthreads=8 -Zcodegen-backend=cranelift"
```

`make install-cranelift` installs the component if it is missing.

Rendered CI installs `rust-analyzer` with `rustup component add rust-analyzer`
after the toolchain is available, so editors and agents use the same pinned
compiler as the build.

### Workflow contracts

`make test-workflow-contracts` runs the pinned shared CV-005 checker over the
repository. The selection and output policy live in `.github/cv005.toml`, which
Copier renders from the repository answer. The checker runs through
`uv tool run` from the shared-actions revision pinned in the Makefile, so do
not copy the rules into this repository. `make all` includes the target; run it
directly after changing a workflow.

Rendered `ci.yml` declares a workflow-level concurrency group keyed on the
workflow and the pull-request number, falling back to the run ID, with
`cancel-in-progress` bound to the pull-request event. Keep the group and the
cancellation condition intact when editing the workflow: superseded
pull-request runs are cancelled, while a dispatch is never cancelled while it
runs. Each dispatch has a group of its own, so a newer dispatch never replaces
an older pending one. `actionlint` and the workflow contracts cover the shape;
no test pins the block's text.

Install `clang`, `lld`, `mold`, `python3`, and `cargo-audit` before running the
full generated workflow locally on Linux.

## Galen oracle harness

The conformance harness lives in the integration-test binary
`tests/conformance/`. It compares a candidate implementation with the pinned
Galen build. The recorded tier replays committed answers and runs inside
`make test` without Java. The live tier asks the pinned build and runs only
through `make oracle-verify` or `make oracle-record`. The full rationale is in
[ADR 0001](adrs/adr-0001-galen-oracle-harness.md).

### Prerequisites

The live tier needs a JDK of feature release 21 and Maven 3.9 on the host, and
network access to Maven Central on first use. Java and Maven are development
dependencies: nothing under `src/` uses them, and `make test`, `make lint`,
`make typecheck`, and `make check-fmt` pass without a JDK. JDK 27 is the first
contingency if JDK 21 misbehaves; a Java 8 container is the documented
fallback. A runtime change is a reviewed change to the manifest and this guide.

### Targets

- `make oracle-build` resolves the committed dependency closure, compiles the
  adapter under `tools/galen-oracle/`, copies every jar into
  `target/galen-oracle/lib/`, and writes
  `target/galen-oracle/installation.json`. Maven runs with a cleared
  environment, committed `settings.xml` as both user and global settings, and
  `--strict-checksums`.
- `make oracle-record` asks the pinned build every corpus question and writes
  `expected/` and the manifest seal. It is the only writer of those files.
- `make oracle-verify` asks the pinned build every question again and reports
  any difference from the committed answers. It does not write the corpus or
  expected files; it runs `oracle-build`, which rebuilds `target/galen-oracle/`
  and rewrites `installation.json`.

The oracle targets accept `JAVA` (default `java`; `make oracle-build` records
its resolved absolute path) and `MVN` (default `mvn`). The selected JDK must be
JDK 21: `oracle-build` clears `JAVA_HOME`, so the JDK's `bin` directory must
precede any other Java installation on `PATH` for Maven's compilation. Only the
default `tools/galen-oracle` adapter directory is supported. The ignored live
and record tests run in the serialized `oracle-live` nextest group. When
nextest is absent, the `cargo test` fallback selects the same tests by name and
passes `--test-threads=1` for the live tier.

Run `make oracle-verify` after changing any corpus case, the expected files,
the Java adapter, the pinned artefacts, or the enforced configuration. The seal
catches most staleness in ordinary gates without Java; the live tier is what
re-establishes that the recorded answers are still Galen's answers.

### Adding a case

Add the case to `tests/conformance/corpus/galen-core-v1/cases/`, state its
origin and licence, and write its author's prediction before consulting the
oracle. Run `make oracle-record`, then `make test` and `make oracle-verify`.
When a prediction and the oracle disagree, correct the prediction or reclassify
the case as a quirk with a reason; never edit an expected file or the seal by
hand. The corpus README records the schema and the witness classes.

### Updating the pin

Changing the Galen pin means updating `GALEN_COMMIT`, `GALEN_ARTIFACT`, and
`GALEN_VERSION` in `tests/conformance/manifest.rs`, `GALEN_VERSION` in
`tools/galen-oracle/src/main/java/gallus/oracle/Protocol.java`, and the Galen
dependency version in `tools/galen-oracle/pom.xml`, then rebuilding,
regenerating `tools/galen-oracle/SHA256SUMS` from the reviewed class path,
re-recording the corpus, and recording the new enforced identity in the
manifest and the decision record. Treat the first `SHA256SUMS` for a new pin as
a reviewed step: confirm the published checksum of `galen-core` before trusting
the generated file.

### Snapshots

The report and the central normalized structure use `insta`. Inspect a generated
`.snap.new` before accepting it; run `cargo insta review` where `cargo-insta`
is installed, or rename the file after inspection. Never accept a snapshot
without confirming that the change is a real contract change.

### Reuse policy

The conformance test binary owns the harness types. The recorded and Java
adapters are the only implementations of the oracle port; the prediction-backed
candidates and the production candidate in `tests/conformance/production.rs`
are the implementations of the candidate port. The production candidate reads
only the query and the production compiler/evaluator; it never reads
predictions or recorded answers. Nothing outside `tests/conformance/` parses
expected files or reimplements classification. A second consumer means
promoting the harness under the abstraction policy in `AGENTS.md`, not copying
it.

## Width compiler, kernel, and proof

The admitted source surface and its located errors live in `src/contract/`.
`mod.rs` owns `Contract`, profile selection, the byte cap, and line-mode
predicate compilation; `ir.rs` holds the source entities and spans; `error.rs`
holds the located failures; `page.rs` performs the explicit indentation
transitions; `dimension.rs` tokenizes with Logos and parses the whole predicate
with Chumsky. The parser consumes the entire source; it never lowers a
recovered partial tree.

The classifier lives in `src/width.rs`. `CssPixels::new` admits
`0..=2,147,483,647`; `WidthRange::new` refuses a reversed interval; `classify`
returns an inclusive verdict and a positive distance. Corpus evidence for the
oracle's acceptance of zero, the maximum, overflow rejection, and reversed
bounds is recorded in `tests/conformance/corpus/galen-core-v1/`.

See [ADR 0002](adrs/adr-0002-width-profile-proof-and-browser-ownership.md) for
the profile, proof linkage and browser-ownership decision. `make verify-width`
is a host-only acceptance lane and is not part of `make test`, `make lint`, or
`make all`. It runs `scripts/render_width_proof.py`, which copies the
executable bodies of `src/width.rs` into `target/width-verification/width.rs`,
attaches specifications, and fails closed if a required signature is missing or
duplicated. The independent interval model and lemmas are in
`verification/width_obligations.vrs`. The pinned Verus release is
0.2026.09.06.8dea4a2 with Z3 4.16.0 on this host; provide `VERUS` and
`VERUS_Z3_PATH` if the installation is elsewhere. Changing the production upper
comparison to exclusive or corrupting only the excess distance must make both
the proof and the focused width tests fail; restore the tree and rerun
afterwards.

## Width browser and Python lanes

See [ADR 0002](adrs/adr-0002-width-profile-proof-and-browser-ownership.md) for
the width and ownership decisions exercised by these lanes.

The live lanes are development-only and require the pinned toolchains:

- `make width-tools` downloads and verifies Chrome for Testing 159.0.8154.6 and
  its matching ChromeDriver into `target/chrome-for-testing/`.
- `make width-agent-browser` installs agent-browser 0.45.0 under
  `target/agent-browser-tools/`. An existing ambient installation is never used
  by these lanes.
- `make width-reference` drives the Selenium/Galen reader and writes
  `target/width-reference/evidence.json`.
- `make width-browser` drives the production adapter through fresh 720/721/720
  cases, a storage sentinel, a missing readiness marker, and a deliberately
  reused session that must expose the sentinel.
- `make width-extension` builds the Python extension from source into
  `target/python-venv` with maturin 1.16.0 on Python 3.14. It never installs
  globally.
- `make width-python` runs the Python tests.
- `make width-correspondence` reruns the Selenium reference, captures the Python
  result, compares selection, readiness, presence, displayed state, geometry,
  and verdict, and then requires a perturbed 722-pixel reading to fail the
  geometry comparison.

The width targets accept `AGENT_BROWSER`, `AGENT_BROWSER_DIR`,
`CHROME_FOR_TESTING_ROOT`, `PYTHON_VENV`, `VERUS` and `VERUS_Z3_PATH`. The
Makefile sets `GALLUS_AGENT_BROWSER`, `GALLUS_CHROME` and `GALLUS_SCRATCH` in
`WIDTH_PYTHON_ENV` for the Python and correspondence lanes; a developer may
override the tool and root variables when the pinned defaults are elsewhere.

The adapter gives each case a unique session, namespace, and short owned socket
directory under a runtime root, because agent-browser caps a session socket
path at 103 bytes and Chrome caps its singleton socket path.
`AgentBrowserConfig` carries both `scratch_root` and `runtime_root`; the
constructor defaults the runtime root to the system temporary directory, and
tests can substitute a short owned root. Profiles and scratch files live under
`target/`. Cleanup failure quarantines the adapter, and no retry or warm reuse
is attempted. A missing socket directory, daemon, or browser should be
diagnosed with `agent-browser session list --namespace <name>`.

Ownership is verified, not inferred from a label. agent-browser spawns its
daemon with `setsid`, so the daemon, Chrome, and Chrome's crashpad handler
leave the process group the adapter creates; Chrome and the reparented handler
carry the session only in their environment. `scan_owned_processes` therefore
reports two sets. A process whose environment holds an exact lease value — the
session or namespace marker, or the case's home or runtime directory path — is
`owned` and is terminated. A process that only names the session in its
arguments is `unverified`; it is never signalled, and it raises a cleanup
failure that quarantines the slot. Permission-refused and reaped `/proc`
entries are skipped as not evidence. The `ProcessTable` trait isolates this
scan and `kill`; the production `SystemProcessTable` is injected through the
adapter constructor, and tests substitute a fake table for cleanup, quarantine
and survivor transitions. `DirectoryOps` isolates case and runtime directory
removal, and `AgentBrowserConfig` carries the survivor grace.

The rule is also exercised against real processes, not only the fakes.
`make width-adapter` runs the ignored `width_driver::live` lane, which drives
the production `SystemRunner` and `SystemProcessTable` through the adapter
against a stand-in CLI. One case leaves a detached descendant holding the batch
pipe while an unrelated process names the session in its arguments: the holder
must be terminated, the stranger left alone, the case must return on time and
the slot must stay quarantined. A close that blocks for 40 s proves the default
30-second whole-case budget cuts it short before cleanup. The same lane
includes a gated directory removal held past the default 30-second budget,
asserting the case directory remains until release while a competing case is
rejected as busy. This lane complements `make width-browser`, which proves the
same adapter against a real browser.

The adapter emits bounded `tracing` spans named `agent_browser.case`,
`agent_browser.batch`, and `agent_browser.cleanup`, plus events for lease
acquisition and failure, busy rejection, batch start, batch and cleanup
outcome, quarantine entry, survivor-scan failures, cancellation requests,
stage-boundary cancellations, pending wait expiry, capped close timeouts, and
supervisor spawn failures, and unverified-cleanup admission withholding. Each
batch start event is emitted only after the child confirms stdin handoff, so a
failed handoff cannot report a started batch; handoff time is subtracted from
the wait budget. Each batch span and its start and outcome events carry the
bounded `phase` identity (`setup`, `readiness`, or `probe`), so a readiness
wait has an observable start before it completes or is cancelled. Cancellation
events carry `category = "cancelled"` and the stage `phase` when observed at a
boundary; pending expiry carries `category = "cleanup_pending"` and the
caller's measured `elapsed_ms`; spawn failure carries `category = "spawn"`;
unverified cleanup carries `category = "unverified_cleanup"`. Survivor warnings
carry `adapter_id` and `generation`, including the scan-failure and surviving
owned-process warnings. It also emits the counters
`gallus.browser.case.outcomes`, `gallus.browser.quarantine`,
`gallus.browser.busy`, `gallus.browser.survivor_scan.failures`,
`gallus.browser.case.pending_expired` (category `cleanup_pending`),
`gallus.browser.case.cancellation_requests`, and
`gallus.browser.case.start_failures` (category `spawn`), plus the
`gallus.browser.{case,batch,cleanup}.duration_ms` and
`gallus.browser.case.pending_wait_ms` histograms and the
`gallus.browser.case.outstanding_supervisors` gauge. Labels are limited to
bounded categories and phases; event fields add the adapter identity,
generation and elapsed milliseconds. `CaseRun` waits and expiry observations
are read-only in effect: they return a `WaitOutcome` carrying the observed
expiry interval, and a caller reports cancellation requests and pending expiry
through `CaseRunObserver` at its boundary. `CaseRun::cancel` only signals the
token, and `render_case_result` renders the domain result at the caller edge.
The Python pool and cancellation wait share an injected monotonic `Clock`
instead of reading `Instant::now()` directly. The outstanding-supervisor gauge
handle is resolved once at registration and reused for the matching decrement
on drop, so registration and drop reach the same recorder even on different
threads and a recorder installed later cannot observe an unmatched decrement.
The gauge is updated by +1 and -1 on the same registration and drop paths that
own each adapter's `Outstanding` count under the lock `drain` waits on, so
every adapter contributes to one aggregate without a separate process-wide
static counter. The metrics tests run their scenarios in isolated child test
processes so the global debugging recorder is safe under both nextest and the
`cargo test` fallback. The Python pool logs `operation`, `outstanding_runs`, and
`elapsed_ms` while waiting for outstanding cases on close or drop, raising
completion to info when runs were outstanding, and logs closed-pool check
rejections with `operation = "check"` and `category = "pool_closed"`. An
interrupted Python check logs `elapsed_ms` from before dispatch to the
interrupt and `cancellation_return_ms` for the request to return. Pending
expiry is reported by the caller outside the run-state lock with the caller's
measured elapsed wait; if completion wins the race, the final result is
returned without an expiry event. The library uses only the tracing and metrics
facades and installs neither a subscriber nor a recorder. The supervisor shares
the caller's original start instant through `CaseRun::start_at`, so dispatch
and lease-acquisition delay count against the same budget. An expired dispatch
or lease acquisition is rejected with a `dispatch`-phase timeout before any
measurement stage launches; a lease acquired just before expiry still gets
verified survivor cleanup and directory removal without spawning a close child.
`SystemRunner::run_observed` computes its representable deadline, checks
cancellation and the absolute deadline immediately before spawning as well as
at launch entry, and rejects a zero-budget command before spawning, preserving
cancellation precedence over timeout. Scheduling and the OS spawn are not
atomic, so the pre-spawn check bounds rather than eliminates the interval
between observation and child start; no child is started once the runner has
observed the expiry or cancellation. The stdin handoff and child waits are
anchored to the original launch instant and capped by the same absolute
deadline, so spawn or setup delay cannot grant a fresh wait budget. The process
runner bounds every phase by one absolute deadline. A subprocess is waited for
until the budget less a reserved teardown, and the reap and the post-exit drain
are both capped by the same deadline, so a `close` that times out returns
inside the whole-case budget rather than adding its own graces on top. A killed
child keeps a small drain floor so a timeout is still reported as a timeout.
Cleanup after a cancellation caps the graceful close at one second
(`CANCELLED_CLOSE_GRACE`) while passing no cancellation token when the
cancellation was already requested; a cancellation that arrives while the close
is running still stops it promptly. A close that reaches that capped deadline
is not recorded as a cleanup failure: the survivor scan decides whether the
tree was terminated, quarantining the slot on any owned or unverified survivor.
Survivor verification runs even after the whole-case deadline, with one fresh
bounded allowance of the cleanup budget so a delayed cleanup cannot skip the
scan; a deadline-truncated initial scan retries once under that allowance
before failing closed, and a started allowance is never renewed. `run_wait.rs`
merges cleanup evidence the supervisor publishes before telemetry into
deadline, polling-expiry and interrupt snapshots, retaining the known cleanup
failure while reporting any unfinished ownership handoff. See
[design §11](gallus-design.md#11-budgets-failures-and-artefacts).

The Java reference adapter is development tooling under
`tools/galen-oracle/src/main/java/gallus/oracle/`. `RealPageMain` reads one
JSON request and writes one JSON response. `RealPageProbe` requires explicit
`width`, `height` and `dpr` values, establishes the layout viewport before
navigation, waits for the readiness marker and two stable animation frames,
verifies the observed viewport and scroll position, and records both Galen's
integer rectangle and the browser's raw rectangle. A failed `driver.quit()` is
an execution failure, and the Rust lane kills the probe's process group on a
non-zero exit.

### Case algebra and precedence

`src/case/` owns the browser-independent boundary between compilation and
measurement. `MeasurementPort` is the only port: `check` sends one
`CaseRequest<'_>` and receives a `MeasurementOutcome`. `input.rs` validates
URLs, selectors, DPRs, viewports and scenario identities; `owned.rs` holds the
owned request that outlives a caller borrow for a supervised run;
`cancellation.rs` provides the per-invocation `CancellationToken`;
`measurement.rs` holds the typed viewport, rectangle, object and session
evidence, including the cancelled failure; `evaluate.rs` applies viewport,
selection, presentation and width rules; and `result.rs` defines the status,
reason and diagnostic surface, including the `cancelled` reason.
`width_case.rs` and its support module exercise the algebra with an injected
port, while `src/agent_browser/` is the production adapter that turns process
output into the same measurements. `run.rs` owns the `CaseRun` supervisor
handle and snapshot state; `run_start.rs` owns supervisor-thread spawning,
including entering the caller's inherited span inside the outer panic guard and
publishing a terminal outcome when span entry or supervision panics;
`run_wait.rs` owns bounded pending waits and expiry outside the state lock;
`run_observer.rs` owns caller-boundary cancellation and pending-expiry
telemetry; `run_supervisor.rs` owns the supervisor phase order and panic
guards, releasing the slot and admission (withholding admission after an
unverified lease-owned panic) before quarantine and outcome telemetry so a
panicking callback cannot release a possibly live tree, while `RunShared`
tracks lease ownership and verification for the outer panic handler;
`execute.rs` owns the staged setup, readiness and probe batches, publishing
each failure together with its aggregate batch outcome; `execute_progress.rs`
owns `BatchProgress`, which keeps an observed non-zero exit as `Failed` and
claims completion only after probe validation; `commands.rs` owns the fixed
staged command vocabulary; `lease.rs` owns exclusive lease identities and
directories; `rows.rs` converts staged rows into typed measurements and
outcomes; `cleanup.rs` owns one cleanup pass through `CleanupInputs` and
`CleanupReport`, ordering close, survivor verification and removal while
retaining the first failure and whether ownership was verified;
`cleanup_deadline.rs` owns `VerificationAllowance`, which selects one fresh
bounded survivor-scan allowance, allows one retry after a deadline-truncated
initial scan, and reuses it exactly; `close.rs` owns `CloseRequest` and the
cancellation-capped graceful close outcome; `termination.rs` owns shared
process signalling; `process.rs` and `process_streams.rs` own child
start/handoff and bounded streams; `process_deadline.rs` owns the `Deadline`
enum shared by staged measurement launches (an absolute case-deadline instant
computed before command encoding and spans so a delayed supervisor cannot spawn
a stage after expiry) and cleanup close (a budget measured from launch);
`process_wait.rs` polls child waits and stream drains in cancellation-bounded
slices; `process_streams.rs` also owns start-event emission and stream setup;
`process_launch.rs` owns the pre-spawn deadline and cancellation checks that
return the spawned child with its bounding deadline; `process_reap.rs` owns
bounded child teardown, retaining an unreaped `Child` inside the teardown
failure so its drop hands the handle to a detached reaper instead of abandoning
it; a refused reaper start recomputes remaining grace at the wait boundary, a
failed bounded deferred wait retains it rather than claiming an unconfirmed
reap, and `process_retention.rs` polls retained children through a retry worker
or a persistent process-wide reaping owner until reaped. The runner starts the
owner before launching a child, refusing the launch if it cannot start; and
`process.rs` catches a callback panic while emitting the start event so it
terminates and reaps the direct child before resuming the unwind, retaining
ownership through `process_reap.rs` when the reap grace expires or the wait
fails; `process_outcome.rs` resolves wait and collection outcomes and carries
the observed batch outcome with a process failure so a non-zero exit is not
lost when collection fails, including a pre-launch flag for rejected launches
that never spawned a child; `admission.rs` withholds process-wide admission
after unverified cleanup, where ownership verification comes from the survivor
rescan rather than a termination error; `drain.rs` tracks outstanding
supervisors so `AgentBrowserAdapter`'s `drain` and the `DrainGuard` returned by
`drain_guard` can wait for them before process exit or during unwinding; and the
`width_driver*.rs` test modules cover staging, prompt cancellation, admission
retention, delayed removal and quarantine, shared-launch-deadline rejection at
gated dispatch, lease acquisition and gated stage launch through the real
`SystemRunner` (`width_driver_launch_deadline.rs` with `ManualClock`,
`GatedAdmission`, and `LeaseGateClock` seams in
`width_driver_deadline_support.rs`, plus launch cancellation, pre-spawn expiry
and post-spawn wait-deadline regressions in
`width_driver_process_deadline.rs`), survivor-scan retry after deadline
truncation (`width_driver_scan_retry.rs`), blocked-telemetry snapshot evidence
(`width_driver_handoff_snapshot.rs`), drain-guard unwinding, one-shot telemetry
panics after unverified cleanup and before lease ownership, subscriber panics
while entering the inherited caller span (`width_driver_span_panic.rs`, whose
subscriber reports the entered caller span from `current_span` and panics only
for that span ID), a start-event subscriber (`width_driver_start_panic.rs`,
which proves the direct child is terminated and reaped, and with an injected
failing reap wait proves the child is retained and still reaped by the deferred
reaper), and oversized probe preparation with injected seams and a stand-in
CLI. The unit test module `process_reap_tests.rs` covers deferred reaping on a
failed wait and an expired grace. The unit test modules `cleanup_tests.rs`,
`execute_tests.rs`, `process_outcome_tests.rs` and `width_driver_clock.rs`
cover the cleanup allowance, progress aggregation, process outcomes and
injected-clock waits respectively.

`CaseResult` records the requested and observed viewport, rule line and span,
object and selector, selection count, presence and displayed state, measured
pixels and raw width, storage sentinel, and session evidence. Precedence is
`error`, then `inconclusive`, then `failed`, then `passed`: `choose_primary`
compares every applicable failure, and the unsuccessful alternatives survive in
`subordinate`. A confirmed violation therefore remains visible when cleanup
later fails. The domain never receives JSON, process handles or session names.

The Python extension is a separate package under `python/`. It depends on the
core crate through `gallus-core = { package = "gallus", ... }`, so PyO3 and the
extension-module flags never enter the core library's graph. The ordinary gates
format, check, and lint it, but they do not link or import Python. The binding
releases the interpreter during native work, checks pending signals afterwards,
and maps status to `LayoutViolation`, `InconclusiveCheck`, `RunError`, or
`RunCancelled`; contract and configuration failures are raised before any
browser starts. Inside the crate, `pool.rs` owns the exported resource scope,
`scratch.rs` owns scratch-root ownership through the injectable
`ScratchEnvironment` seam, `paths.rs` resolves executable, Chrome and
scratch-root paths, consulting the working directory only for relative values,
`cancellation.rs` owns pending-signal polling and exception mapping, `clock.rs`
owns the injected `Clock`, `SystemClock` and `SharedClock`, `pool_runs.rs`
waits for outstanding runs while retaining their cleanup outcomes and records
the first unverified cleanup detail through a callback before emitting warning
telemetry; a close propagates telemetry panics after retaining its state for a
retry, while a drop captures the first telemetry panic until every drained
supervisor has been awaited before resuming it. `pool_state.rs` records the
closed flag, outstanding supervised runs and any unverified cleanup across
register pruning and repeated close calls, retaining run handles through
`begin_close()` until `complete_close()` clears them after the wait returns, so
an unwind in close telemetry leaves ownership for a retry; `check()` rejects a
closed pool, `close()`/`__exit__` wait for verified cleanup before removing an
owned scratch root or raise `RunError` and retain the root when cleanup is
unverified, and `Drop` drains outstanding runs and logs unverified cleanup
while leaving the root in place. `pool.rs` captures the caller start before
dispatch and registration; `pool_panic_support.rs` and `pool_stranger_guard.rs`
share the isolated stand-in, subscriber and verified-pidfd stranger cleanup
used by `pool_panic_tests.rs`, `pool_close_panic_tests.rs` and
`pool_drop_panic_tests.rs`. The stranger cleanup opens a pidfd through the
`rustix` development dependency only while the recorded `/proc/<pid>/stat`
start time still matches and signals that handle rather than a raw PID.
`pool_panic_tests.rs` runs an isolated one-shot telemetry panic scenario
proving that `close()` retains the scratch root, reports the original
unverified cleanup failure, and leaves process-wide admission withheld;
`pool_close_panic_tests.rs` covers one-shot panics in wait telemetry and the
unverified-cleanup warning, gating cleanup until the retry wait is reached and
retrying `close()` to confirm pending cleanup and the retained unverified
result; `pool_drop_panic_tests.rs` proves a drop telemetry panic still waits
for every drained supervisor before propagating; `pool_expiry_tests.rs` proves
the Python boundary returns a pending-cleanup result with session evidence and
records the pending-expiry event when the whole-case budget expires;
`pool_panic_support.rs` provides a panic-fired handoff so the drop regression
does not assert its panic flag before the subscriber has run; `pool_tests.rs`
covers path resolution and close gating. `check()` starts the core `CaseRun`
supervisor, requests cancellation on a signal and returns `RunCancelled` with
the latest partial report when evidence exists and without one before lease
evidence; a non-`KeyboardInterrupt` signal-handler exception keeps its own type
and message, with the partial report attached when available. On deadline
expiry, the Python wait loop calls `CaseRun::expire_wait` with its measured
elapsed time. Cancellation returns without joining the supervisor; `close()`,
`__exit__`, and a destructor attached to Python wait with the GIL released,
while a Rust-only drop with no attached interpreter still waits directly. The
`pyo3` dependency omits the deprecated `extension-module` Cargo feature:
maturin 1.16 sets `PYO3_BUILD_EXTENSION_MODULE` for the extension build, while
`cargo test --manifest-path python/Cargo.toml --lib` links libpython so the
test binary can run the scratch-root, path-resolution and pool-construction
unit tests using fake environments and working directories.

The Python development dependencies are pinned in
`python/requirements-dev.txt`: maturin 1.16.0, pytest 9.2.0 and
`cyclopts>=4.3,<5`. `make width-extension` creates `target/python-venv` on
Python 3.14 and installs those packages before building the extension; nothing
is installed globally. `make width-python` runs the pytest suite in that
environment. The real-readiness acceptance test
(`tests/python/test_width_real_readiness.py` with the forwarding wrapper in
`tests/python/real_readiness.py`) forwards every batch to the pinned CLI, runs
the forwarded CLI under `strace` and requires the serialized `wait` request for
the requested selector to be written to the daemon socket before observing the
real CLI in that socket wait; it publishes both process identities and the
readiness log, and then writes a final ready marker. The test waits for that
marker, so its SIGINT interrupts a real in-flight readiness request only after
the complete handoff is visible. The handoff regressions wait for a complete
`REAL_READINESS` log entry; a gated publication test in the same module holds
the final marker back and proves it appears only after both identities and the
log exist, while an interrupted gated run never publishes it.

`make test-scripts` runs `python -m pytest tests/scripts -q` against the
development Python environment. It requires the pinned packages in
`python/requirements-dev.txt`, including pytest 9.2.0, to be available already;
the target does not install them. The suite covers
`scripts/render_width_proof.py`, `scripts/serve_width_fixtures.py`, and the
`scripts/width_correspondence*` modules, including reference-evidence loading
and recovery diagnostics.

The width development scripts under `scripts/` carry PEP 723 metadata and use
Cyclopts. `render_width_proof.py` renders the Verus entry point and is run by
`make verify-width`; `serve_width_fixtures.py` serves the committed fixtures
and is used by the Python tests and manual checks; `width_correspondence.py`
compares the Python and Selenium readings and is run by
`make width-correspondence`. The correspondence entry point imports the locally
built `gallus` extension, so it runs inside the project virtual environment
rather than an isolated `uv run --script` environment; that integration
exception is documented in the script. Its source and fixture constants live in
`width_correspondence_config.py` and its reference-evidence checks in
`width_correspondence_checks.py`. It starts the fixture server in-process and
launches no external commands.

## Consumer check

`[package.metadata.df12.consumer]` in `Cargo.toml` declares how the crate is
checked as a new dependant would use it: built from its packaged archive, at
`rust-version`, with freshly resolved dependencies. `consumer/canary.rs` is the
program the check builds and runs. It must use the public API and need no
network, credential or fixture.

The check is the `fresh-consumer` action in `leynos/shared-actions`; its README
describes every key. When a feature is added that enables an optional
dependency, or that holds `dependency/feature`, name it in the default set, in
a feature set or in `internal-features` with a reason.

CI runs the check in `.github/workflows/fresh-consumer.yml`, on every pull
request that changes more than documentation, and weekly, because a
dependency's release can break a consumer with no change here. A failed weekly
run raises an issue. The check is not required for merging.

## Release workflow

Application projects render `.github/workflows/release.yml`. A tag push matching
`v*.*.*` publishes that tag. A manual dispatch builds every matrix leg and
uploads its artefacts but creates no release by default: set the boolean
`dry-run` input to `false` on a tag ref to publish, so a branch dispatch can
never publish even when it asks to. The release job carries that guard
explicitly rather than relying on the trigger alone.

The matrix keeps `fail-fast` disabled so one broken leg does not hide whether
the others build. Linux, Windows, and FreeBSD targets build inside `cross`;
both macOS targets build natively with `cargo` on `macos-15-intel` and
`macos-latest`, because `cross` has no Apple image. Every leg clears the
nightly development flags, and every cross-built Linux leg overrides the
development `clang` configuration: the container has gcc and no clang. The
x86_64 leg links with `cc`, while `aarch64-*` legs use the image's
target-prefixed `aarch64-linux-gnu-gcc` driver, so the override is written per
matrix target because its variable name carries the target. The toolchain
follows the project's borrow-checker mode: a project that enables the analysis
releases on the dated nightly that `rust-toolchain.toml` pins, with
`RUSTFLAGS=-Zpolonius=next`, while every other project releases on stable with
an empty `RUSTFLAGS`. Each artefact gets a `shasum -a 256` checksum file beside
the binary.

## Spelling policy

Markdown uses en-GB-oxendict spelling enforced by the shared
`typos-config-builder` gate. Run `make spelling`.

`typos.toml` is generated output. The gate regenerates it on every run from the
live shared estate dictionary and the `typos.local.toml` overlay, so a word
added to the shared dictionary needs no change here. Because the dictionary is
live, `typos.toml` must never be drift checked in continuous integration. Add
narrow repository-specific identifier, API, proper-name, or fixture exceptions
to `typos.local.toml`; hand-editing `typos.toml` is not supported and any edits
are overwritten on the next run.

### Security audit ignores

Security audit jobs may set `CARGO_AUDIT_IGNORES` for narrowly scoped RustSec
advisories that affect unused or tooling-only dependency paths. Keep each
ignore tied to a documented runtime impact analysis, and remove it when the
affected dependency leaves the graph or the project starts using the advised
runtime path.

## Workflow pins and Dependabot

Dependabot owns the upgrade of GitHub Actions and reusable workflows, including
calls into `leynos/shared-actions`. The generated policy groups shared-action
callers into one pull request and routine GitHub Action minor and patch updates
into another; Cargo minor and patch updates share a pull request, and the pinned
`rust-toolchain` file is tracked as its own ecosystem. Fresh releases cool
down for seven days, and Cargo major updates for fourteen, so a withdrawn or
broken release is not adopted immediately.

Generated projects also render two pull-request automation callers.
`.github/workflows/dependabot-automerge.yml` delegates to the shared
`dependabot-automerge` reusable workflow, passes only the permissions that
workflow needs, and runs for `dependabot[bot]` or an explicit dispatch.
`.github/workflows/delayed-pr-comment.yml` calls the shared reusable delayed
comment workflow, which validates the numeric dispatch inputs and passes every
input to the shell only through the environment. Both call pinned full commit
SHAs.

Contract tests that assert a caller's exact commit SHA create a lockstep
dependency: every time Dependabot opens a bump PR, the test fails until a human
edits the pinned constant to match. That defeats the purpose of automated
dependency updates and turns a routine bump into a manual chore.

Generated projects keep their `setup-rust` pins in CI, coverage-main, and audit
together at one shared full commit SHA. Application projects also include the
release workflow in that set; library projects do not render the release
workflow. Tests check that the references are consistently full-SHA-pinned
without asserting a literal SHA, leaving routine pin bumps to Dependabot.

The narrow `RUSTFLAGS_PASSTHROUGH_REVISION` exception applies only while no
independent capability probe can establish that the shared `setup-rust` action
accepts the required `rustflags` input. In that case, assert the first revision
that provides the capability and document this boundary beside the test. Remove
the literal revision assertion once an independent capability probe is
available.

Contract tests may still verify the *shape* of a reusable-workflow caller. They
must not verify the specific SHA value.

- Do assert the workflow references the correct reusable workflow path.
- Do assert the ref is pinned to a full 40-character commit SHA, not a
  mutable branch such as `main` or `rolling`.
- Do assert the expected `on:` triggers, least-privilege `permissions:`, and
  the inputs the caller relies on.
- Do not hard-code the current SHA value as an expected string. Match it with
  a pattern instead.
- Do not fail a test purely because Dependabot bumped the pinned SHA.

```python
import re

SHA_RE = re.compile(r"^[0-9a-f]{40}$")

def test_uses_pinned_full_sha(caller_step):
    ref = caller_step["uses"].split("@")[-1]
    assert SHA_RE.match(ref), f"expected a 40-hex commit SHA, got {ref!r}"
```

If a workflow's behaviour genuinely depends on a feature only present from a
particular commit onwards, express that as a comment or a changelog note, not
as a test assertion on the SHA string. The sole exception is the
`RUSTFLAGS_PASSTHROUGH_REVISION` boundary above: until an independent probe can
confirm that `setup-rust` supports `rustflags`, document and assert the first
capable revision. Remove that literal revision assertion once the probe exists.
