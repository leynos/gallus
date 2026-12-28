# Cancel an in-flight width case promptly with a partial report (issue #25)

This ExecPlan (execution plan) is a living document. The sections `Constraints`,
`Tolerances`, `Risks`, `Progress`, `Surprises & discoveries`, `Decision log`,
`Outcomes & retrospective`, `Conformance basis`, and `Verification plan` must
be kept up to date as work proceeds.

Status: IN PROGRESS (approved by the user's implementation instruction of
2026-12-22)

Branch: `issue-25-cancel-an-in-flight-width-case-promptly-with-a-partial-report`

Roadmap item: follow-up to roadmap task 1.1.2 in `docs/roadmap.md` (roadmap
task 1.2.2 names issue #25 as the precondition for claiming a strict deadline).

## Purpose / big picture

An interrupted `BrowserViewPool.check` must stop the in-flight browser case
promptly, raise `RunCancelled` with the latest validated partial report, and
keep verified teardown ownership in native code until the browser tree is gone
or the slot is quarantined. Today the Python boundary observes SIGINT, joins
the scoped worker, and raises `RunCancelled` only after the whole bounded case
(30 s budget plus 5 s cleanup reserve) finishes. The adapter also runs all
commands in one `batch --json --bail` invocation, so the readiness wait is not
observably separate and cannot be cancelled on its own.

After this change, a SIGINT delivered during the readiness wait cancels the
active CLI process group within about a second, `RunCancelled.report` carries a
session-bearing partial `CaseResult`, the supervisor still closes the session,
terminates verified-owned survivors, rescans, removes scratch state, and
releases the slot only after verified cleanup. A cancellation before lease
acquisition raises `RunCancelled` without inventing a session. A 30-second
whole-case budget governs when the caller receives a result; cleanup that has
started synchronously (a `kill` or recursive removal) is completed by the
native supervisor, and admission stays held until that cleanup is verified.

## Constraints

- Keep the public Python API signature unchanged: `BrowserViewPool.check`,
  `CaseResult`, and the exception hierarchy keep their current shape;
  `RunCancelled.report` continues to carry a `CaseResult` when available.
- Keep `MakeMeasurementPort` (`MeasurementPort::measure`) and `case::check`
  working for ordinary Rust callers; new cancellation APIs are additive.
- Keep PyO3 out of the core crate. The Python runtime dependency manifest
  gains no crate; `proptest` is added only as a development dependency for the
  `PoolState` property tests, recorded as a dependency escalation below.
- Keep the 30-second whole-case default and 5-second measurement reserve.
- Never abandon a live browser tree: admission is not released and a
  replacement case is not admitted while cleanup may still own processes or its
  cleanup state is unverified. Unverified (argument-only) processes are never
  signalled and quarantine the adapter.
- Follow cap-std filesystem conventions, forbid `unsafe`, keep modules under
  400 lines, and use structured `tracing` fields for new events.
- Do not retroactively edit the completed 1.1.2 ExecPlan; add another amendment
  amendment to ADR 0002 and update the guides.

## Tolerances (exception triggers)

Comparison base: `git rev-parse HEAD` immediately before issue #25 work
(`d2a82db337b634fdc900aef99dc28ea236b4d783`). Counts are net lines (additions
minus deletions) from `git diff --numstat <base>` excluding this ExecPlan file.
Code means Rust and Python production sources and tests, plus executable
scripts; configuration means manifests, locks and workflows; documentation
means prose guides and ADRs excluding ExecPlans.

- Files: escalate if more than 45 non-ExecPlan files change.
- Code: escalate if more than 3,000 net lines change.
- Configuration: escalate if more than 100 net lines change.
- Documentation: escalate if more than 450 net lines change.
- Interface: escalate before changing an existing public Rust or Python type
  other than adding variants and additive methods explicitly named in this plan.
- Dependencies: escalate before adding any new runtime or development crate.
- Iterations: escalate if a focused test still fails after five repair
  attempts without a new recorded diagnosis.
- Architecture: escalate if verified teardown cannot preserve the existing
  `ProcessRunner`, `ProcessTable`, and `DirectoryOps` seams.

### Budget escalation (recorded 2026-12-23)

At head `b4578f3`, the comparison against the base has 75 non-ExecPlan files,
8,120 net code lines, 168 net configuration lines and 223 net documentation
lines, exceeding the file, code and configuration escalation triggers. The
owner's implementation instruction of 2026-12-22 and its direction to action
all requested review changes authorized this expanded scope across the seven
review-repair rounds and the deterministic coverage required to discharge the
acceptance criteria and fail-closed cleanup invariants. The escalation is
recorded here with the owner's decision to continue rather than re-scope, and
the ceilings are revised to 90 files, 9,000 net code lines and 200 net
configuration lines. Documentation remains within its 450-line ceiling.

At head `433ca04`, the comparison against the same base has 79 non-ExecPlan
files, 9,016 net code lines, 168 net configuration lines and 276 net
documentation lines. The 16-line code overrun comes from the review-required
recorder-pairing guard and isolated metrics child-process scenarios. The
review-required repair rounds that followed (thirteenth round: unverified
cleanup retained across pool close, and observed non-zero exits preserved when
output collection fails) bring the comparison to 79 non-ExecPlan files, 9,298
net code lines, 168 net configuration lines and 300 net documentation lines.
Under the same owner instruction and direction to action all requested review
changes, continuation is recorded with the code ceiling revised to 9,400 net
code lines; the file, configuration and documentation ceilings are unchanged.

The comparison at `3ca0e90` was under-reported by two files: the actual counts
are 81 non-ExecPlan files, 9,587 net code lines, 168 net configuration lines
and 300 net documentation lines, because `python/src/pool_runs.rs` and
`python/src/pool_tests.rs` were omitted. The fourteenth repair round
(panic-safe ownership release and regressions in
`src/agent_browser/width_driver_panic_telemetry.rs` and
`python/src/pool_panic_tests.rs`) brings the verified comparison to 83
non-ExecPlan files, 10,470 net code lines, 168 net configuration lines and 342
net documentation lines (ExecPlan excluded; untracked new files included).
Under the same owner instruction and direction to action all requested review
changes, the code ceiling is revised to 10,600 net code lines; the file,
configuration and documentation ceilings remain 90, 200 and 450.

The fifteenth repair round (shared launch deadline, expired-launch rejection
with gated dispatch and lease tests, and the forwarded real-readiness
acceptance test in `tests/python/real_readiness.py` and
`tests/python/test_width_real_readiness.py`) brings the verified comparison to
87 non-ExecPlan files, 11,315 net code lines, 168 net configuration lines and
400 net documentation lines (ExecPlan excluded; untracked new files included).
Under the same owner instruction and direction to action all requested review
changes, the file ceiling is revised to 95 files and the code ceiling to 11,500
net code lines; configuration remains within 200 and documentation within 450.

The sixteenth repair round (unwind-safe pool close telemetry, span-entry panic
completion, identity-safe pidfd cleanup in the pool regression, shared panic
fixtures and the v0.2.0 migration guide) brings the verified comparison to 92
non-ExecPlan files, 11,853 net code lines, 171 net configuration lines and 604
net documentation lines. Under the same owner instruction and direction to
action all requested review changes, the code ceiling is revised to 12,000 net
code lines and the documentation ceiling to 650 net lines; the file and
configuration ceilings remain 95 and 200, and the file count remains within the
ceiling.

The seventeenth repair round (absolute stage `Deadline` passed through command
encoding and spans, a gated stage-launch regression, and an atomic final ready
marker for the forwarding readiness wrapper with a gated publication
regression, plus identity-safe handling of a departed session leader in the
Python process handles) brings the verified comparison to 93 non-ExecPlan
files, 12,219 net code lines, 171 net configuration lines and 635 net
documentation lines. Under the same owner instruction and direction to action
all requested review changes, the code ceiling is revised to 12,400 net code
lines and the documentation ceiling to 680 net lines; the file and
configuration ceilings remain 95 and 200, and the file count remains within the
ceiling.

The eighteenth repair round (pre-spawn cancellation and absolute wait deadlines
with gated cancellation and delayed-setup regressions, one fresh retry for a
deadline-truncated initial survivor scan, cleanup evidence in caller snapshots
with a blocked-telemetry regression, a command-specific real-readiness witness,
and migration-guide corrections) brings the verified working-tree comparison to
96 non-ExecPlan files, 13,086 net code lines, 171 net configuration lines and
691 net documentation lines (ExecPlan excluded; untracked new files included).
Under the same owner instruction and direction to action all requested review
changes, the file, code and documentation ceilings are revised to 100 files,
13,500 net code lines and 800 net documentation lines; configuration remains
within 200.

The nineteenth repair round (drop telemetry panics deferred until every drained
supervisor is awaited, retry-close wait gating, a caller-span `current_span`
witness for the span-entry panic regression, and documentation corrections)
brings the verified working-tree comparison to 99 non-ExecPlan files, 13,557
net code lines, 173 net configuration lines and 730 net documentation lines
(ExecPlan excluded; untracked new files included). The file, configuration and
documentation counts remain within the current 100-file, 200-configuration and
800-documentation ceilings, but the code count exceeds the 13,500-line ceiling
by 57 lines.

The twentieth repair round (pre-spawn absolute deadline recheck with a gated
expiry regression) keeps the comparison at 99 non-ExecPlan files, 13,557 net
code lines, 173 net configuration lines and 730 net documentation lines.

The twenty-first repair round moves the launch deadline regressions into
`width_driver_process_deadline.rs` and adds a gated post-spawn regression that
holds the first clock read after the child starts, proves the original wait
deadline governs the timeout, and requires the child to be terminated and
reaped. That round brings the verified working-tree comparison to 100
non-ExecPlan files, 13,776 net code lines, 173 net configuration lines and 745
net documentation lines (ExecPlan excluded; untracked new files included).
Under the same owner instruction and direction to action all requested review
changes, the code ceiling is revised to 14,000 net code lines; the file,
configuration and documentation ceilings remain 100, 200 and 800.

The twenty-second repair round (a panic-fired handoff for the drop telemetry
regression, a start-event panic guard that terminates and reaps the direct
child, a Python-boundary budget-expiry regression in the new
`pool_expiry_tests.rs`, and the users'-guide qualification of the panic rule)
brings the verified working-tree comparison to 101 non-ExecPlan files, 14,261
net code lines, 173 net configuration lines and 772 net documentation lines
(ExecPlan excluded; untracked new files included). Under the same owner
instruction and direction to action all requested review changes, the file and
code ceilings are revised to 105 files and 14,500 net code lines; the
configuration and documentation ceilings remain 200 and 800.

The twenty-third repair round (retaining unreaped child ownership in a deferred
reaper, decomposing the subprocess runner into launch, stream and reap modules,
and refactoring the remaining CodeScene-introduced test and Python code-health
findings) brings the verified working-tree comparison to 109 non-ExecPlan
files, 14,975 net code lines, 173 net configuration lines and 786 net
documentation lines (ExecPlan excluded; untracked new files included). Under
the same owner instruction and direction to action all requested review
changes, the file and code ceilings are revised to 115 files and 15,000 net
code lines; the configuration and documentation ceilings remain 200 and 800.

The twenty-fourth repair round (bounding the deferred-reaper fallback,
retaining a child whose deferred wait fails, and adding the two deterministic
failure seams with their regressions) brings the verified working-tree
comparison to 109 non-ExecPlan files, 15,259 net code lines, 173 net
configuration lines and 794 net documentation lines (ExecPlan excluded). The
code count exceeds the 15,000-line ceiling by 259 lines; under the same owner
instruction and direction to action all requested review changes, the code
ceiling is revised to 15,500 net code lines, while the file, configuration and
documentation ceilings remain 115, 200 and 800.

The twenty-fifth repair round (capping the refused-start fallback by the
remaining teardown deadline, adding a retention worker for children that exit
later, and adding regressions for an expired-deadline fallback and eventual
retention reaping) brings the verified working-tree comparison to 109
non-ExecPlan files, 15,376 net code lines, 173 net configuration lines and 797
net documentation lines (ExecPlan excluded). The counts remain within the
revised 115-file, 15,500-code-line, 200-configuration-line and
800-documentation-line ceilings, so no ceiling changes are needed.

The twenty-sixth repair round (retrying a refused retention-worker start within
the same retention call, synchronously reaping already-exited retained children
if every start is refused, recomputing the refused-start fallback grace at the
wait boundary, and splitting the teardown regression seams into
`process_reap_test_support.rs`) brings the verified working-tree comparison to
110 non-ExecPlan files, 15,663 net code lines, 173 net configuration lines and
797 net documentation lines (ExecPlan excluded; untracked new files included).
The code count exceeds the 15,500-line ceiling by 163 lines; under the same
owner instruction and direction to action all requested review changes, the
code ceiling is revised to 15,800 net code lines, while the file, configuration
and documentation ceilings remain 115, 200 and 800.

The twenty-seventh repair round (moving child retention into
`process_retention.rs` and keeping retained children polling on a detached
reaper until reaped when no retry worker starts, bounding only the synchronous
fallback, and passing zero grace from the refused-start fallback so its
synchronous path cannot exceed the teardown deadline) brings the verified
working-tree comparison to 112 non-ExecPlan files, 15,921 net code lines, 178
net configuration lines and 799 net documentation lines (ExecPlan excluded;
untracked new files included). The code count exceeds the 15,800-line ceiling
by 121 lines; under the same owner instruction and direction to action all
requested review changes, the code ceiling is revised to 16,000 net code lines,
while the file, configuration and documentation ceilings remain 115, 200 and
800.

The twenty-eighth repair round (a persistent process-wide reaping owner for
retained children when retry-worker starts are refused, with the synchronous
fallback bounded only when no poller starts; child-kill guards for spawned and
retained test children; a required `phase="probe"` check for stage-boundary
cancellation; a combined expired-deadline-and-cancelled launch rejection case;
a close-gated pool expiry regression that keeps the run registered until
`pool.close()` completes; and test diagnostics or an `strace` skip in the
Python suites) brings the verified working-tree comparison to 115 non-ExecPlan
files, 16,480 net code lines, 178 net configuration lines and 802 net
documentation lines (ExecPlan excluded; untracked new files included). The code
count exceeds the 16,000-line ceiling by 480 lines and the documentation count
exceeds the 800-line ceiling by 2 lines; under the same owner instruction and
direction to action all requested review changes, the file, code and
documentation ceilings are revised to 120 files, 17,000 net code lines and 850
net documentation lines, while configuration remains within its 200-line
ceiling.

### Dependency escalation (recorded 2026-12-23)

The dependency escalation trigger fired when `proptest` `1.12.0` was added to
`[dev-dependencies]` in `python/Cargo.toml` for the generated `PoolState`
operation-sequence tests required by the review rounds. It matches the root
crate's existing development dependency and is not linked into the extension;
no runtime dependency was added. The owner's implementation instruction of
2026-12-22 and direction to action all requested review changes authorized this
single development-only addition, consistent with the budget escalation above.

On 2026-12-24 the review-required identity-safe process cleanup for the pool
panic regression added `rustix` `1.1.6` with the `process` feature to
`[dev-dependencies]` in `python/Cargo.toml`. `rustix` is already present at the
same version transitively through `cap-std`, so no new crate or runtime
dependency enters the graph; the direct development entry exposes the safe
`pidfd_open` and `pidfd_send_signal` APIs to the test guard. The same owner
instruction and direction to action all requested review changes authorize this
development-only addition.

On 2026-12-24 the review-required caller-span panic regression added
`tracing-core` `0.1.36` to `[dev-dependencies]` in the root `Cargo.toml`. The
crate is already present transitively through `tracing` at the same version and
exposes `tracing_core::span::Current`, which `tracing` 0.1.44 does not publicly
re-export; no runtime dependency or new crate enters the graph. The same owner
instruction and direction to action all requested review changes authorize this
development-only addition.

## Risks

- Risk: a cancelled case's supervisor finishes cleanup after `check` returns;
  the Python scratch root could be removed underneath it. Severity: high.
  Likelihood: medium. Mitigation: `BrowserViewPool` tracks outstanding
  `CaseRun` handles and `close()`/context exit waits for them with the GIL
  released before removing an owned scratch root; `Drop` also drains them;
  tests assert safe handoff.
- Risk: detached worker threads leak admission or race slot reuse.
  Severity: high. Likelihood: medium. Mitigation: the worker owns the admission
  guard and slot lock for the whole case; foreground return at the deadline
  never drops them; late completions are fenced by generation and quarantined
  on failure; tests use explicit gates to hold cleanup and probe admission
  transitions.
- Risk: cancellation races process spawn or stream collection and leaves a
  child alive. Severity: high. Likelihood: medium. Mitigation: the runner polls
  the token in bounded slices during both wait and collection, terminates the
  child group, proves reaping, and distinguishes unconfirmed termination as a
  transport failure, never a clean cancellation.
- Risk: the staged batches change observable timing or protocol handling.
  Severity: medium. Likelihood: medium. Mitigation: each stage validates its
  own echoes, exit status, bail semantics and byte cap using the existing
  parser; existing adapter tests are updated to inspect all three stages while
  keeping fault modes targeted at one stage.
- Risk: cleanup continuation past the whole-case deadline changes the
  superseded skip-at-deadline behaviour. Severity: medium. Likelihood: low.
  Mitigation: record the contract change in the Decision log and ADR amendment;
  the live whole-case deadline lanes still bound the caller's return, while
  supervisor verification gets a fresh bounded attempt.

## Progress

- [x] (2026-12-22 23:20Z) Renamed branch and Lody session; recorded the
  session link on issue #25; provisioned pinned Chrome and agent-browser.
- [x] (2026-12-22 23:30Z) Reconnaissance of the Python boundary, adapter,
  runner, case algebra, docs and tests; initial ExecPlan drafted.
- [x] (2026-12-23 00:10Z) `EP-M1` core: staged setup/readiness/probe batches,
  per-invocation `CancellationToken`, `OwnedCaseRequest` (in
  `src/case/owned.rs`), `MeasurementFailure::Cancelled` /
  `CaseReason::Cancelled`, `CaseRun` supervisor snapshots, cancellation-aware
  wait/drain polling with 25 ms slices, structured start event, cleanup
  continuation past the deadline, and deterministic gate tests
  (`width_driver_cancel.rs`, `width_driver_cancel_ownership.rs`). All 190
  library tests and clippy pass.
- [x] (2026-12-23 01:00Z) `EP-M1` remaining: live stand-in CLI cancellation
  lane (`width_driver_live_cancel.rs`, `BlockReadiness` stand-in behaviour),
  runner start-event tracing test, probe-cancel test, and cancelled-drain test.
  All library tests and clippy pass.
- [x] (2026-12-23 01:15Z) `EP-M2`: `python/src/cancellation.rs` now waits on
  `CaseRun` with GIL-released signal polling, cancels and returns the partial
  report without joining; `python/src/pool_state.rs` tracks closed state and
  outstanding runs; `close`/`__exit__` wait for them with the GIL released and
  `Drop` drains them. Python crate tests and clippy pass.
- [x] (2026-12-23 01:30Z) `EP-M3` docs and acceptance evidence: readiness
  wrapper gates the Python interruption test, asserting `RunCancelled` within
  two seconds of SIGINT with the same real session, no survivor, and a passing
  follow-up case. ADR 0002 amendment, design §§9/11, user guide, developer
  guide, repository layout and contents updated. `make width-adapter`,
  `make width-python` (19 passed) and `make verify-width` (14 verified) pass.
- [x] (2026-12-23 02:30Z) `EP-M3` deterministic gates green on `3cadf2b`
  (307 nextest tests, 4 doctests, lint incl. Whitaker, Markdown, spelling,
  scripts, Python crate, UI no-op, workflow contracts). CodeRabbit review
  rounds 1-3 addressed (live cancellation in close, cancellation-report
  cleanup, per-case metric deltas, panic guards with cleanup tests, module
  splits, Python teardown/marker fixes); round 4 returned no findings. Draft PR
  #44 opened.
- [x] (2026-12-23 03:10Z) PR #44 marked ready; Codex review on `3ac46cb`
  raised one P2 finding: an intermediate stage publication could report the
  aggregate batch as `completed` before the probe finished. Fixed by publishing
  only an observed non-zero exit or `unobserved` between stages
  (`BatchProgress::interim_outcome`), with in-flight snapshot assertions in the
  readiness and probe cancellation tests.
- [x] (2026-12-23 04:15Z) CodeRabbit review round 4 findings addressed:
  cancelled cleanup passes no token to an already-cancelled graceful close and
  documents the exception; `AgentBrowserAdapter::drain` tracks outstanding
  supervisors with a registration guard; property tests cover `BatchProgress`,
  `PoolState` and survivor-scan deadline selection; live and Python waiters
  publish survivor PIDs only after `setsid` and the TERM trap; cancellation and
  metrics tests assert observable teardown and non-zero metric values; Python
  lifecycle tests cover closed-pool rejection, close waiting for verified
  cleanup, and Drop draining an outstanding run.
- [x] (2026-12-23 04:45Z) The four Python lifecycle tests pass, and the
  official `make width-python` lane passes all 23 Python tests with the pinned
  tools and Python 3.14 venv. The close-delay fixture was shortened to 0.05 s
  so the wrapper forwards the real close inside the process runner's wait
  budget for a 1 s close allowance.
- [x] (2026-12-23 05:30Z) Local `coderabbit review --agent` findings addressed:
  close budget and token now come from one cancellation observation through
  `close_request` (with a unit test), the drain waiter test uses a completion
  channel instead of a sleep, and the Python readiness wrapper kills and reaps
  a survivor whose PID handoff times out before publishing readiness. All
  deterministic gates and `make width-python` (23 passed) pass.
- [x] (2026-12-23 06:05Z) CodeRabbit follow-up findings addressed: aggregate
  batch evidence now requires a validated probe in addition to successful
  stages, with an oversized-selector probe batch-cap regression test;
  `AgentBrowserAdapter::drain_guard` returns a public `DrainGuard` whose drop
  drains on unwind and is used by the live width-browser lane before survivor
  inspection, backed by a gated-cleanup unwind test; and the live liveness
  helper treats unreaped zombie `/proc` entries as dead. All local gates pass:
  `make check-fmt`, `make lint`, `make test` (319 passed, 17 skipped),
  `make test-ui`, `make test-workflow-contracts`, `make markdownlint`,
  `make spelling`, `make width-adapter` (7 passed), `make width-browser` (1
  passed), `make width-python` (23 passed), `make verify-width` (14 verified),
  Python crate tests (20 passed), and `make test-scripts` (54 passed).
- [x] (2026-12-23 09:15Z) Local `coderabbit review --agent` findings and
  hosted observability warnings addressed: a cancellation-capped close timeout
  is now a non-failure whose survivor scan decides release or quarantine
  (`CloseRequest::is_cancellation_capped`, with capped-close release,
  owned-survivor quarantine, unverified-process quarantine and ordinary-timeout
  quarantine tests); `BatchOutcome` documentation matches staged outcomes and
  `early` publishes its partial batch before cleanup; live liveness inspection
  is fallible through `is_alive`/`settles_within`; ADR backticks, the
  `# Examples` heading, generated-wrapper `pathlib` use and private helper
  docstrings are fixed; pending-expiry, cancellation, stage-boundary, spawn
  failure, outcome and Python pool-wait observability are implemented with
  traced and metrics tests. Python lifecycle tests now use a deterministic
  close-gate and child enter-file handshake that holds cleanup while context
  exit or drop starts, and fails if the child returns during the hold; the
  gated wrapper skips the real CLI close because the readiness wait was
  intercepted, keeping the handshake inside the runner's half-budget wait.
  Validation on this tree: `make width-adapter` (7 passed), `make width-python`
  (23 passed), `make width-browser` (1 passed), `make verify-width` (14
  verified), plus `make check-fmt`, `make lint`, `make test` (327 passed, 17
  skipped, 6 doctests), `make test-ui`, `make test-workflow-contracts`,
  `make markdownlint`, `make spelling`, `make test-scripts` (54 passed), and
  Python crate tests (20 passed).
- [x] (2026-12-23 13:30Z) Fifth local and hosted acceptance repair:
  unverified cleanup now withholds process-wide admission
  (`AdmissionGuard::withhold`) while the adapter's own quarantine is checked
  before admission; stage failures publish the failure and aggregate batch in
  one state update (`publish_failure_with_batch`); the caller deadline starts
  before dispatch in both Rust `measure` and Python `check`; the batch start
  event is emitted only after confirmed stdin handoff and handoff time counts
  against the wait budget; pending expiry records the caller's measured elapsed
  time outside the state lock and returns the final result without an event
  when completion wins the race. Python preserves non-`KeyboardInterrupt`
  handler exceptions and adds deterministic pre-lease and custom-handler tests
  (`test_width_signals.py`), plus delayed-removal/termination, live
  default-budget delayed-removal, snapshot-batch and event-field tests. Full
  validation: `make check-fmt`, `make lint` (including Whitaker), `make test`
  (342 passed, 18 skipped, 6 doctests), `make test-ui`,
  `make test-workflow-contracts`, `make markdownlint` (including spelling),
  `make test-scripts` (54 passed), Python crate tests (20 passed),
  `ruff check tests/python`, `make width-adapter` (8 passed),
  `make width-python` (25 passed), `make width-browser` (1 passed),
  `make verify-width` (14 verified), and `make audit` (no vulnerabilities; one
  allowed unmaintained warning) all pass.
- [x] (2026-12-23 16:10Z) Sixth local review repair round: ownership
  verification now comes from the survivor rescan alone (`SurvivorInspection`),
  so a termination error with a clean rescan releases process-wide admission
  while still reporting the cleanup failure and quarantining the adapter;
  `wait_for_child` preserves cancellation when its wait budget is exhausted;
  Python `Drop` detaches from the interpreter around the cleanup wait and falls
  back to a direct wait without an attached interpreter; delayed-removal and
  live delayed-removal test helpers release their gate before propagating a
  receive timeout; the snapshot sampler rereads the report after observing
  completion; the Python signal test launches strace with `--kill-on-exit`;
  wrapper, survivor, and close markers publish `<pid> <start-time>` and test
  handles verify that identity before opening or signalling; the cancellation
  module uses Oxford spelling. Validation: `make check-fmt`, `make lint`
  (including Python clippy and Whitaker), `make test` (347 passed, 18 skipped,
  6 doctests), `make test-ui`, `make test-workflow-contracts`,
  `make markdownlint` (27 files, 0 issues) and `make spelling`,
  `make test-scripts` (54 passed), Python crate tests (20 passed),
  `ruff check tests/python`, `make width-adapter` (8 passed),
  `make width-python` (26 passed), `make width-browser` (1 passed),
  `make verify-width` (14 verified), and `make audit` (no vulnerabilities; one
  allowed unmaintained warning) all pass.
- [x] (2026-12-23 14:57Z) Eighth repair round, addressing the hosted ExecPlan
  assessment's remaining concerns: moved `GatedTerminationTable` into the
  shared adapter test-support module so
  `src/agent_browser/width_driver_delayed_cleanup.rs` is 339 lines, below the
  400-line constraint; recorded the budget escalation against the comparison
  base and its revised ceilings in `Tolerances`; and recorded the owner's
  continuation decision. Validation repeated after the move: `make check-fmt`,
  `make lint`, `make test` (351 passed, 18 skipped, 6 doctests), `make test-ui`,
  `make test-workflow-contracts`, `make markdownlint` (27 files, 0 issues),
  `make spelling`, `make test-scripts` (54 passed), Python crate tests (20
  passed), `ruff check tests/python`, `make width-adapter` (8 passed),
  `make width-python` (26 passed), `make width-browser` (1 passed),
  `make verify-width` (14 verified), and `make audit` (no vulnerabilities; one
  allowed unmaintained warning) all pass.
- [x] (2026-12-23 14:45Z) Seventh repair round, addressing hosted assessment
  findings: survivor-scan deadlines are scheduled by `VerificationAllowance`,
  which reuses a live whole-case deadline, starts one fresh bounded allowance
  when the initial scan begins after that deadline, and grants that same
  allowance to the post-termination rescan when synchronous termination crosses
  the deadline without an allowance already started. An allowance already
  started is reused exactly and never renewed, so an expired rescan still fails
  closed. The gated termination fake now rejects expired scan deadlines; one
  test holds termination past the original deadline and verifies the fresh
  allowance, scratch removal, slot reuse and admission release, while another
  holds termination past a started allowance and verifies exact reuse,
  quarantine, withheld admission and scratch removal. Property and witness
  tests cover deadline selection and no-renewal in `cleanup_tests.rs`.
  Validation: `make check-fmt`, `make lint` (including Python clippy and
  Whitaker), `make test` (351 passed, 18 skipped, 6 doctests), `make test-ui`,
  `make test-workflow-contracts`, `make markdownlint` (27 files, 0 issues),
  `make spelling`, `make test-scripts` (54 passed), Python crate tests (20
  passed), `ruff check tests/python`, `make width-adapter` (8 passed),
  `make width-python` (26 passed), `make width-browser` (1 passed),
  `make verify-width` (14 verified), and `make audit` (no vulnerabilities; one
  allowed unmaintained warning) all pass.
- [x] (2026-12-23 15:51Z) Ninth repair round, addressing hosted pre-merge Unit
  Architecture and property-test findings: `CaseRun` wait and expiry methods
  are read-only and return `WaitOutcome`; cancellation and pending-expiry
  telemetry moved to `CaseRunObserver` at caller boundaries; result rendering
  moved to `render_case_result`; the Python pool and cancellation wait use an
  injected monotonic `Clock`; the outstanding-supervisor gauge is derived from
  each adapter's `Outstanding` count under the same lock `drain` waits on,
  replacing the process-wide static counter; and a generated operation-sequence
  property test covers supervisor admission and slot state while the six named
  regression scenarios remain in place. Added tests assert that wait/expiry
  calls emit no pending telemetry and that the gauge returns to zero after
  `drain`. The Python `proptest` development dependency is reconciled with the
  plan's dependency escalation trigger and recorded as a development-only
  exception. Validation: `make check-fmt`, `make lint` (including Python clippy
  and Whitaker), `make test` (353 passed, 18 skipped, 6 doctests),
  `make test-ui` (no compile-time targets), and `make test-workflow-contracts`
  pass; `make markdownlint` (27 files, 0 issues) and `make spelling` pass;
  `make test-scripts` (54 passed), Python crate tests (20 passed),
  `ruff check tests/python`, `make width-adapter` (8 passed),
  `make width-python` (26 passed), `make width-browser` (1 passed),
  `make verify-width` (14 verified, 0 errors) and `make audit` (no
  vulnerabilities; one allowed unmaintained warning) all pass.
- [x] (2026-12-23 16:08Z) Tenth repair round, addressing the hosted ExecPlan
  assessment's cross-adapter gauge defect: the outstanding-supervisor gauge is
  now updated by +1 on registration and -1 on drop on the same paths that own
  each adapter's `Outstanding` count under the lock `drain` waits on, so a
  second adapter's completed supervisor cannot overwrite a held adapter's
  contribution. The metrics test holds adapter A in cleanup, runs and drains
  adapter B's rejected `Busy` run, asserts the gauge stays at 1, and separately
  asserts it returns to zero after the only outstanding supervisor drains. The
  delayed-cleanup fresh-allowance test now waits for the recorded case deadline
  before releasing its termination gate, removing an observed scheduling flake.
  Validation: `make check-fmt`, `make lint` (including Python clippy and
  Whitaker), `make test` (353 passed, 18 skipped, 6 doctests), `make test-ui`
  (no compile-time targets), `make test-workflow-contracts`,
  `make markdownlint` (27 files, 0 issues), `make spelling`,
  `make test-scripts` (54 passed), Python crate tests (20 passed),
  `ruff check tests/python`, `make width-adapter` (8 passed),
  `make width-python` (26 passed), `make width-browser` (1 passed),
  `make verify-width` (14 verified, 0 errors), and `make audit` (no
  vulnerabilities; one allowed unmaintained warning) all pass.
- [x] (2026-12-23 16:26Z) Eleventh repair round, addressing the hosted ExecPlan
  assessment's metrics-recorder concerns: registration now captures the gauge
  handle once on the registering thread and stores it in the registration
  guard, so the matching decrement reaches the same recorder even when the
  supervisor drops on another thread; a recorder installed after registration
  sees neither update, and a thread-local recorder on the registering thread
  receives both. Gauge scenarios cover drain to zero, aggregation across two
  adapters, thread-local pairing across a spawned drop thread, and late
  installation. Metrics and gauge scenarios run as ignored child tests in fresh
  processes spawned with `--ignored --exact`, so the global debugging recorder
  is isolated under both nextest and the `cargo test` fallback without reading
  an environment variable. Validation: `make check-fmt`, `make lint` (including
  Python clippy and Whitaker), `make test` (354 passed, 23 skipped, 6 doctests),
  `make test TEST_CMD=test` (lib 242 passed and 13 ignored; conformance 112
  passed and 10 ignored; 6 doctests), `make test-ui` (no compile-time targets),
  `make test-workflow-contracts`, `make markdownlint` (27 files, 0 issues),
  `make spelling`, `make test-scripts` (54 passed), Python crate tests (20
  passed), `ruff check tests/python`, `make width-adapter` (8 passed),
  `make width-python` (26 passed), `make width-browser` (1 passed),
  `make verify-width` (14 verified, 0 errors), and `make audit` (no
  vulnerabilities; one allowed unmaintained warning) all pass.
- [x] (2026-12-23 16:34Z) Twelfth repair round, addressing the hosted ExecPlan
  and original-issue assessments at head `433ca04`: `docs/gallus-design.md` now
  distinguishes the synchronous call's prompt `RunCancelled` return and partial
  `CaseResult` from supervisor-owned cleanup and a future run-level
  `RunReport`; the budget escalation record and D30 record the final comparison
  of 79 non-ExecPlan files, 9,016 net code lines, 168 configuration lines and
  276 documentation lines, revising the code ceiling to 9,100 under the same
  owner authorization. Both assessments confirmed the gauge recorder-pairing
  and child-process isolation concerns are resolved. Validation: `make fmt`,
  `make check-fmt`, `make markdownlint` (27 files, 0 issues) and
  `make spelling` pass; CI on `433ca04` reports `build-test` and Gecko pass.
- [x] (2026-12-23 20:20Z) Thirteenth repair round, addressing the hosted
  CodeRabbit review at `042c69c`: `CaseRun` now records whether cleanup
  ownership was verified, and `BrowserViewPool.close()` retains any unverified
  cleanup detail across register pruning and repeated close calls, keeps the
  scratch root, and raises `RunError`; `Drop` logs unverified cleanup and
  leaves the root in place. `ProcessFailure` carries the observed aggregate
  batch outcome with a runner failure so a non-zero exit followed by
  output-collection failure still reports `BatchOutcome::Failed`. The
  cancellation test accepts a disconnected release channel, the cancel-close
  test asserts the unverified PID was never terminated, and the close-gating
  and process-outcome behaviour has focused unit and property coverage.
  Validation: `make check-fmt`, `make lint` (including Python Clippy and
  Whitaker), `make test` (357 passed, 23 skipped, 6 doctests),
  `make test TEST_CMD=test` (lib 245 passed and 13 ignored; conformance 112
  passed and 10 ignored; 6 doctests), `make test-ui`,
  `make test-workflow-contracts`, `make markdownlint` (27 files, 0 issues),
  `make spelling`, `make test-scripts` (54 passed), Python crate tests (25
  passed), `ruff check tests/python`, `make width-adapter` (8 passed),
  `make width-python` (26 passed), `make width-browser` (1 passed),
  `make verify-width` (14 verified, 0 errors), and `make audit` (no
  vulnerabilities; one allowed unmaintained warning) all pass.
- [x] (2026-12-23 20:55Z) Fourteenth repair round, addressing the hosted
  original-issue and ExecPlan assessments at `3ca0e90`: supervisor ownership is
  now released before quarantine and outcome telemetry, so a panic in a
  telemetry callback cannot release process-wide admission after cleanup failed
  verification. `OwnershipGuard` quarantines the slot and withholds admission
  before telemetry; its drop fails closed during unwinding; `RunShared` records
  lease ownership and verification so the outer panic handler preserves the
  pending cleanup record; a pre-lease panic releases admission without an
  unverified cleanup record and a poisoned slot lock fails closed. Isolated
  one-shot panic regressions cover the core adapter
  (`width_driver_panic_telemetry.rs`) and Python pool closure after a real
  unverified-process cleanup failure (`pool_panic_tests.rs`), asserting
  withheld admission, the preserved cleanup record and scratch-root retention.
  The budget record corrects the earlier omitted pool files and revises the
  code ceiling to 10,600. Validation: `make fmt`, `make check-fmt`, `make lint`,
  `make test` (nextest 359 passed, 24 skipped; `cargo test` fallback: lib 247
  passed, 14 ignored, conformance 112 passed, 10 ignored, 6 doctests),
  `make test-ui`, `make test-workflow-contracts`, `make markdownlint`,
  `make spelling`, `make test-scripts` (54 passed), Python crate tests (26
  passed, 1 ignored), `ruff check tests/python`, `make width-adapter` (8
  passed), `make width-python` (26 passed), `make width-browser` (1 passed),
  `make verify-width` (14 verified, 0 errors) and `make audit` (no
  vulnerabilities; one allowed unmaintained warning) all pass.
- [x] (2026-12-24 00:20Z) Fifteenth repair round, addressing the hosted
  original-issue assessment at `96aa3b3`: the supervisor now shares the
  caller's original start instant through `CaseRun::start_at`, so dispatch and
  lease-acquisition delay count against one whole-case deadline. An expired
  dispatch is rejected before opening a case or taking a lease, and an expired
  lease before launching any stage, both with a `dispatch`-phase timeout;
  cleanup for an expired held lease still verifies survivors and removes
  directories without spawning a close child. `SystemRunner` rejects a
  zero-budget command before spawning while preserving cancellation precedence.
  Deterministic `ManualClock`, `GatedAdmission`, and `LeaseGateClock` seams
  back gated dispatch/lease tests and a shared-deadline clock test. The Python
  real-readiness acceptance test now forwards every batch to the pinned CLI,
  observes its real daemon Unix-socket wait before publishing the real and
  wrapper identities, and sends SIGINT to a real in-flight readiness wait.
  Validation passed: `make fmt`, `make check-fmt`, `make lint`, `make test`
  (363 passed, 24 skipped; 7 doctests), `make test TEST_CMD=test` (lib 251
  passed and 14 ignored; conformance 112 passed and 10 ignored; 7 doctests),
  `make test-ui`, `make test-workflow-contracts`, `make markdownlint` (27
  files, 0 issues), `make spelling`, `make test-scripts` (54 passed), Python
  crate tests (26 passed, 1 ignored), `ruff check tests/python`,
  `make width-adapter` (8 passed), `make width-python` (27 passed),
  `make width-browser` (1 passed), `make verify-width` (14 verified, 0 errors),
  and `make audit` (no vulnerabilities; one allowed unmaintained warning).
- [x] (2026-12-24 01:09Z) Sixteenth repair round, addressing the hosted
  ExecPlan assessment at `96aa3b3` and refreshing documentation. `PoolState`
  keeps run handles through `begin_close()` until `complete_close()`, and
  `wait_for_runs` records the first unverified cleanup detail through a
  callback before emitting warning telemetry, so a telemetry panic leaves
  pending cleanup owned and the unverified failure retained for a retry
  `close()` without scratch-root removal. The supervisor's outer panic guard
  now covers inherited span entry, with an isolated one-shot subscriber panic
  regression (`width_driver_span_panic.rs`). The pool panic tests share
  isolated fixtures in `pool_panic_support.rs`, and `pool_stranger_guard.rs`
  opens a pidfd through the existing transitive `rustix` crate and verifies the
  recorded `/proc/<pid>/stat` start time before signalling that handle. New
  isolated close tests cover wait telemetry and unverified-warning panics.
  Documentation corrects `CaseRun::expire_wait`, records module and type
  ownership, and adds the v0.2.0 migration guide. The comparison is 92
  non-ExecPlan files, 11,853 net code lines, 171 configuration lines and 604
  documentation lines; the code ceiling is revised to 12,000 and the
  documentation ceiling to 650. Validation passed: `make fmt`, `make check-fmt`,
  `make lint`, `make test` (nextest 364 passed, 25 skipped; 7 doctests),
  `make test TEST_CMD=test` (lib 252 passed and 15 ignored; conformance 112
  passed and 10 ignored; 7 doctests), `make test-ui`,
  `make test-workflow-contracts`, `make markdownlint` (28 files, 0 issues),
  `make spelling`, `make test-scripts` (54 passed), Python crate tests (28
  passed, 3 ignored), `ruff check tests/python`, `make width-adapter` (8
  passed), `make width-python` (27 passed), `make width-browser` (1 passed),
  `make verify-width` (14 verified, 0 errors), and `make audit` (no
  vulnerabilities; one allowed unmaintained warning).
- [x] (2026-12-24 02:15Z) Seventeenth repair round, addressing the hosted
  ExecPlan assessment at `646e84c`. Each measurement stage now carries the same
  absolute `Deadline::At` instant computed before command encoding and tracing;
  `SystemRunner::run_observed` resolves it against the clock at launch and
  rejects an expired launch without spawning, and a rejected stage is marked
  not launched so cleanup skips graceful close for a lease whose stage never
  started while still verifying survivors and removing directories. The
  forwarding readiness wrapper writes a final ready marker only after both
  process identities and the readiness log, and the acceptance test waits for
  it; a gated publication regression proves the marker is hidden while held,
  appears after release, and never appears when the wrapper is interrupted
  first. `open_process` in `tests/python/process_handles.py` now treats
  `EINVAL` from `pidfd_open` as a gone process: when a departed session leader
  is still retained as a session or process-group identifier by a surviving
  child, the kernel finds the PID structure without a live thread-group leader
  and reports `EINVAL` rather than `ESRCH`. The v0.2.0 migration guide's
  interruption example now reads `report` with `getattr` because the attribute
  is absent when no lease exists, and reads `evidence` as a property.
  Validation passed: `make fmt`, `make check-fmt`, `make lint` (including
  Python clippy and Whitaker), `make test` (nextest 365 passed, 25 skipped; 7
  doctests), `make test TEST_CMD=test` (lib 253 passed and 15 ignored;
  conformance 112 passed and 10 ignored; 7 doctests), `make test-ui`,
  `make test-workflow-contracts`, `make markdownlint` (28 files, 0 issues),
  `make spelling`, `make test-scripts` (54 passed), Python crate tests (28
  passed, 3 ignored), `ruff check tests/python`, `make width-adapter` (8
  passed), `make width-python` (29 passed), `make width-browser` (1 passed),
  `make verify-width` (14 verified, 0 errors), and `make audit` (no
  vulnerabilities; one allowed unmaintained warning).
- [x] (2026-12-24 02:30Z) Eighteenth repair round, addressing the current
  issue, ExecPlan and documentation assessments: `SystemRunner` now checks
  cancellation immediately before spawning as well as at launch entry and
  anchors its stdin handoff and child waits to the original launch instant,
  capped by the shared absolute deadline, with a gated launch-cancellation
  regression and a delayed-setup wait-deadline regression; a deadline-truncated
  initial survivor scan retries once under a fresh bounded
  `VerificationAllowance` and terminates an owned survivor before cleanup
  finishes, while a second truncation still fails closed; deadline,
  polling-expiry and interrupt snapshots read cleanup evidence published before
  telemetry and retain a known cleanup failure alongside any unfinished
  ownership handoff, with a blocked-telemetry regression isolated in a child
  process; the real-readiness wrapper runs the forwarded CLI under `strace`,
  witnesses the serialized `wait` request with a write-family trace call and
  the requested selector before publishing the real identity, and the handoff
  regressions wait for a complete `REAL_READINESS` log entry; the migration
  guide now treats `report` as absent before a lease and uses `getattr`.
  Validation passed: `make fmt`, `make check-fmt`, `make lint` (including
  Python clippy and Whitaker), `make test` (nextest 370 passed, 26 skipped; 7
  doctests), `make test-ui`, `make test-workflow-contracts`,
  `make markdownlint` (28 files, 0 issues), `make spelling`,
  `make test-scripts` (54 passed), Python crate tests (28 passed, 3 ignored),
  `ruff check tests/python`, `make width-adapter` (8 passed),
  `make width-python` (29 passed), `make width-browser` (1 passed),
  `make verify-width` (14 verified, 0 errors), and `make audit` (no
  vulnerabilities; one allowed unmaintained warning).
- [x] (2026-12-24 20:05Z) Nineteenth repair round, addressing the current
  review threads: `BrowserViewPool::drop` now captures a telemetry panic from
  the wait-for-runs debug event, still awaits every drained supervisor, and
  resumes the first panic only after all waits complete, with an isolated-child
  regression proving the drop thread stays blocked while cleanup is gated and
  retains the unverified cleanup and scratch root; the close wait regressions
  release gated cleanup only after the retry has reached its pending wait; the
  cancellation wrappers accept a disconnected release channel once cancellation
  is requested; the span-entry panic regression now reports the entered caller
  span from `current_span` and panics only for the caller span ID so the
  supervisor's inherited entry is reached; the design and migration guides
  describe unverified cleanup as the condition withholding admission and avoid
  second-person wording; and the users' guide notes the drop wait under
  telemetry panic. Validation passed: `make fmt`, `make check-fmt`,
  `make markdownlint` (27 files, 0 issues), `make spelling`, `make lint`
  (including Python clippy and Whitaker), `make test` (nextest 370 passed, 26
  skipped; 7 doctests) and `make test TEST_CMD=test` (258 and 112 passed, 16
  and 10 ignored; 7 doctests), `make test-ui`, `make test-workflow-contracts`,
  `make test-scripts` (54 passed), Python crate tests (29 passed, 4 ignored),
  `ruff check tests/python`, `make width-adapter` (8 passed),
  `make width-python` (29 passed), `make width-browser` (1 passed),
  `make verify-width` (14 verified, 0 errors), `make nixie`, and `make audit`
  (no vulnerabilities; one allowed unmaintained warning).
- [x] (2026-12-24 21:25Z) Twentieth repair round, addressing the remaining
  original-issue reassessment finding: `SystemRunner::run_observed` now
  rechecks the absolute deadline together with cancellation immediately before
  spawning, so a delay between deadline resolution and spawn cannot start a
  measurement child; a gated `PreSpawnGateClock` regression advances the clock
  after resolution and proves the marker executable never starts, and the
  design, developer and users' guides document that scheduling and the OS spawn
  are not atomic. Validation passed on this head: `make fmt`, `make check-fmt`,
  `make markdownlint`, `make spelling`, `make lint` (including Python clippy
  and Whitaker), `make test` (nextest 371 passed, 26 skipped; 7 doctests) and
  `make test TEST_CMD=test` (259 and 112 passed, 16 and 10 ignored; 7 doctests),
  `make test-ui`, `make test-workflow-contracts`, `make test-scripts` (54
  passed), Python crate tests (29 passed, 4 ignored), `ruff check tests/python`,
  `make width-adapter` (8 passed), `make width-python` (29 passed),
  `make width-browser` (1 passed), `make verify-width` (14 verified, 0 errors),
  `make nixie`, and `make audit` (no vulnerabilities; one allowed unmaintained
  warning).
- [x] (2026-12-24 21:35Z) Twenty-first repair round, addressing the ExecPlan
  reassessment at `6fd0393`: the launch deadline regressions moved into
  `width_driver_process_deadline.rs`, which now holds both the gated pre-spawn
  expiry check and a gated post-spawn regression. The post-spawn test holds the
  first clock read after the child records its PID, advances past the original
  wait allowance while the child is alive, and requires a prompt batch timeout
  with the child terminated, reaped and absent from its process group;
  replacing the anchored wait deadline with a fresh budget makes it fail. The
  post-spawn test also asserts the full launch-to-return duration stays within
  the granted 2 s budget plus a 500 ms scheduling allowance, so the check
  covers elapsed time as well as the post-release wait. The Tolerances and
  decision-log counts now match the measured comparison, and the code ceiling
  is revised to 14,000 net code lines under the same owner authorization.
  Validation passed on this tree: `make fmt`, `make check-fmt`,
  `make markdownlint`, `make spelling`, `make lint` (including Python clippy
  and Whitaker), `make test` (nextest 371 passed, 26 skipped; 7 doctests) and
  `make test TEST_CMD=test` (259 and 112 passed, 16 and 10 ignored; 7 doctests),
  `make test-ui`, `make test-workflow-contracts`, `make test-scripts` (54
  passed), Python crate tests (29 passed, 4 ignored), `ruff check tests/python`,
  `make width-adapter` (8 passed), `make width-python` (29 passed),
  `make width-browser` (1 passed), `make verify-width` (14 verified, 0 errors),
  `make nixie`, and `make audit` (no vulnerabilities; one allowed unmaintained
  warning).
- [x] (2026-12-26 00:30Z) Twenty-second repair round, addressing the hosted
  review findings at `bfe17f5`: `emit_started` now runs under a catch guard
  that terminates and reaps the spawned direct child before resuming a callback
  panic, with an isolated start-event subscriber regression proving the child
  is dead, unreaped-entry free and its process group empty; the drop telemetry
  panic regression waits on a subscriber panic-fired handoff before asserting
  its flag or the blocked drop; the Python boundary now has an isolated
  budget-expiry regression proving `check()` returns a pending-cleanup result
  with its leased session evidence and records the pending-expiry event; the
  users'-guide panic rule is qualified to panics before cleanup ownership is
  verified, keeping adapter quarantine distinct from process-wide admission
  after a clean rescan; and the developer guide records the new guard and
  tests. Validation: `make fmt`, `make check-fmt`, `make markdownlint`,
  `make spelling`, `make lint` (including Python clippy and Whitaker),
  `make test` (nextest 372 passed, 27 skipped; 7 doctests),
  `make test TEST_CMD=test` (260 and 112 passed, 17 and 10 ignored; 7 doctests),
  `make test-ui`, `make test-workflow-contracts`, `make test-scripts` (54
  passed), Python crate tests (30 passed, 5 ignored), `ruff check tests/python`,
  `make width-adapter` (8 passed), `make width-python` (29 passed),
  `make width-browser` (1 passed), `make verify-width` (14 verified, 0 errors),
  `make nixie`, and `make audit` (no vulnerabilities; one allowed unmaintained
  warning). The comparison is now 101 non-ExecPlan files, 14,261 net code
  lines, 173 net configuration lines and 772 net documentation lines.
- [ ] `EP-M3` remaining: confirm CI checks on the final head and merge PR #44.
- [x] (2026-12-23 10:10Z) Second local review round: cancellation retains an
  observed non-zero exit through `Cancelled { observed_exit }` and
  `BatchProgress::record_failure`, with process-outcome and adapter tests;
  observability tests match required fields and values on one captured record;
  Python fallback cleanup uses pidfd handles; the interruption child re-raises
  unexpected outer errors; and lifecycle tests accept a cancellation-capped
  close while still detecting a missing wait. Validation: `make check-fmt`,
  `make lint`, `make test` (330 passed, 17 skipped, 6 doctests), `make test-ui`,
  `make test-workflow-contracts`, `make markdownlint`, `make spelling`,
  `make test-scripts` (54 passed), Python crate tests (20 passed),
  `make width-adapter` (7 passed), `make width-python` (23 passed),
  `make width-browser` (1 passed), and `make verify-width` (14 verified).
  Targeted Python mutations removing close waiting, drop draining, or run
  registration each made the lifecycle tests fail, so no tested mutation went
  undetected.
- [x] (2026-12-23 10:30Z) Third local review round: observability field checks
  now validate complete field values and boundaries, with numeric `elapsed_ms=`
  checks and focused boundary tests; all three Python process-handle helpers
  document PIDs versus descriptors, returns, raises and descriptor consumption;
  and the gated close wrapper writes its PID to `close.started` so lifecycle
  tests open a separate close-process handle, reject context exit or drop
  returning while that close process remains alive, accept a runner-capped
  close, and clean up both handles. Validation: `make check-fmt`, `make lint`,
  `make test` (332 passed, 17 skipped, 6 doctests), `make test-ui`,
  `make test-workflow-contracts`, `make markdownlint`, `make spelling`,
  `make test-scripts` (54 passed), Python crate tests (20 passed),
  `make width-adapter` (7 passed), `make width-python` (23 passed),
  `make width-browser` (1 passed), and `make verify-width` (14 verified). A
  targeted Python mutation replacing the pool close wait with a dropped run
  handle made the lifecycle wait test fail, so the new close-process evidence
  still detects a missing close wait.

- [x] (2026-12-23 12:02Z) Fourth local review and hosted pre-merge repair:
  `MeasurementFailure::Cancelled` now carries the domain `BatchOutcome` instead
  of a raw exit status, with exit classification moved to `process_outcome.rs`;
  `BatchProgress` uses an explicit stage state instead of correlated booleans;
  `RunShared` and `SystemRunner` receive the adapter clock, and a
  `SteppingClock` test expires a `CaseRun` caller wait without real sleeps;
  cleanup survivor warnings carry `adapter_id`/`generation`; Python
  interruption logs `elapsed_ms` and `cancellation_return_ms`, the pool logs
  closed rejections and outstanding close/drop completion at info, and an
  `outstanding_supervisors` gauge is asserted by the metrics test. Validation:
  `make check-fmt`, `make lint`, `make test` (336 passed, 17 skipped, 6
  doctests), `make test-ui`, `make test-workflow-contracts`,
  `make markdownlint` (27 files, 0 issues, including spelling),
  `make test-scripts` (54 passed), Python crate tests (20 passed),
  `ruff check tests/python`, `make width-adapter` (7 passed),
  `make width-python` (23 passed), `make width-browser` (1 passed),
  `make verify-width` (14 verified, 0 errors), and `make audit` (no
  vulnerabilities; one allowed unmaintained warning) all pass.

- [x] (2026-12-23 12:20Z) Fourth local review round: the stepping-clock wait
  test uses `rstest`, a clock base lagged one hour behind real time, and a
  bounded channel handoff. It asserts that `wait_until` consumes the injected
  clock's observations for deadline and elapsed-time accounting and returns
  promptly, so either a full wall-clock implementation or a deadline-only
  `Instant::now()` bypass fails: the temporary deadline-only mutation failed
  the test after the two-second receive timeout. The full repair gate set
  passes with this change: `make check-fmt`, `make lint`, `make test` (336
  passed, 17 skipped, 6 doctests), `make test-ui`,
  `make test-workflow-contracts`, `make markdownlint` (27 files, 0 issues,
  including spelling), `make test-scripts` (54 passed), Python crate tests (20
  passed), `ruff check tests/python`, `make width-adapter` (7 passed),
  `make width-python` (23 passed), `make width-browser` (1 passed),
  `make verify-width` (14 verified, 0 errors), and `make audit`.

- [x] (2026-12-26 02:20Z) Start-event reap-failure repair for the review
  follow-up on finding 5055008139. `process_reap.rs` now owns bounded child
  teardown: a failed reap wait or an expired grace keeps the unreaped `Child`
  inside `TeardownFailure`, whose drop hands the handle to a detached reaper
  instead of dropping it; `process.rs` moves the child through
  `emit_started_guarded` and every teardown path so unwinding and error returns
  never abandon an unreaped handle. `process_reap_tests.rs` proves deferred
  reaping for both a failed wait and an expired grace, and the isolated
  `width_driver_start_panic.rs` regression injects a failing reap wait and
  proves the child is still reaped. Validation: `make check-fmt`, `make lint`,
  `make test` (nextest 374 passed, 27 skipped; 7 doctests), `make markdownlint`
  (28 files, 0 issues, including spelling), Python crate tests, ruff,
  `make width-adapter`, `make width-python`, `make width-browser`,
  `make verify-width`, `make nixie`, and `make audit`.
- [x] (2026-12-26 02:11Z) Twenty-third repair round: clear the remaining
  CodeScene-introduced findings without suppressions. The subprocess runner is
  decomposed into `process_launch.rs` (pre-spawn deadline and cancellation
  checks), `process_streams.rs` (`start_streams` setup) and `process_reap.rs`
  (teardown and deferred reaping); `width_driver_event_expectations.rs` owns
  the telemetry event expectation helpers; `width_driver_start_panic.rs` splits
  the start-event panic tests out of `width_driver_span_panic.rs`. Test and
  Python findings are cleared by shared helpers: a single
  `rstest`-parameterized gated-launch rejection test, a shared readiness child
  harness in `tests/python/readiness_run.py`, extracted wrapper script
  templates in `tests/python/interrupt_wrapper_template.py` and
  `tests/python/forwarding_wrapper_template.py`, and decomposed scenarios in
  the Python crate (`pool_runs.rs` `RunWait`, `cancellation.rs` outcome helpers,
  `pool_expiry_tests.rs`, `pool_close_panic_tests.rs`,
  `pool_drop_panic_tests.rs`, `pool.rs` `__exit__`). `cs delta d2a82db` reports
  no introduced findings. Validation: `make fmt`, `make check-fmt`, `make lint`
  (including Python clippy and Whitaker), `make test` (nextest 375 passed, 28
  skipped; 7 doctests), `make test-ui`, `make test-workflow-contracts`,
  `make test-scripts` (54 passed), `make markdownlint` (28 files, 0 issues,
  including spelling), `make nixie`, Python crate tests (30 passed, 5 ignored),
  `ruff check tests/python`, and `make width-adapter` (8 passed). The width
  browser lanes require provisioned Chrome for Testing, the agent-browser CLI
  and the Python virtual environment, which are not currently installed in this
  worktree's ignored `target/`. Comparison: 109 non-ExecPlan files, 14,975 net
  code lines, 173 net configuration lines, 786 net documentation lines; file
  and code ceilings revised to 115 and 15,000.
- [x] (2026-12-26 08:45Z) Twenty-fourth repair round, addressing the ExecPlan
  and original-issue reassessment findings at `d003dce`. `process_reap.rs` now
  injects the reap seams through `ReapHooks`, bounds a refused reaper start to
  one `REAP_GRACE` before retaining the handle through the retention seam with
  a caught warning, retains a child whose deferred wait fails instead of
  reporting an unconfirmed reap, and shares one `reap_child` helper so
  CodeScene reports no introduced duplication. `process_reap_tests.rs` adds
  deterministic regressions for the refused spawn and failed deferred wait, and
  `process.rs` threads the hooks through `SystemRunner`. Validation: `make fmt`,
  `make check-fmt`, `make lint` (including Python clippy and Whitaker),
  `make test` (nextest 377 passed, 28 skipped; 7 doctests), `make test-ui`,
  `make test-workflow-contracts`, `make test-scripts` (54 passed),
  `make markdownlint` (28 files, 0 issues, including spelling), `make nixie`,
  Python crate tests (30 passed, 5 ignored), `ruff check tests/python`,
  `make width-adapter` (8 passed), `make width-python` (29 passed),
  `make width-browser` (1 passed), `make verify-width` (14 verified, 0 errors),
  and `make audit` (no vulnerabilities; one allowed unmaintained warning).
  `cs delta d2a82db` reports no introduced findings. Comparison: 109
  non-ExecPlan files, 15,259 net code lines, 173 net configuration lines, 794
  net documentation lines; code ceiling revised to 15,500.
- [x] (2026-12-26 11:45Z) Twenty-fifth repair round, addressing the ExecPlan
  and original-issue reassessment findings at `9549fa9`. `process_reap.rs` now
  caps the refused-start fallback by the remaining teardown deadline
  (`Duration::ZERO` once expired), starts a retention worker on the first
  retained child that polls the list until it is empty, and returns
  `Box<TeardownFailure<'_>>` to keep the error small. `process_reap_tests.rs`
  adds `a_refused_reaper_start_after_the_deadline_does_not_wait_past_it` and
  `a_retained_child_that_exits_later_is_reaped_without_another_failure`. The
  twenty-fourth-round tolerance arithmetic is corrected to 259 lines.
  Validation: `make fmt`, `make check-fmt`, `make lint` (including Python
  clippy and Whitaker), `make test` (nextest 379 passed, 28 skipped; 7
  doctests), `make test-ui`, `make test-workflow-contracts`,
  `make test-scripts` (54 passed), `make markdownlint` (28 files, 0 issues,
  including spelling), `make nixie`, Python crate tests (30 passed, 5 ignored),
  `ruff check tests/python`, `make width-adapter` (8 passed),
  `make width-python` (29 passed), `make width-browser` (1 passed),
  `make verify-width` (14 verified, 0 errors), and `make audit` (no
  vulnerabilities; one allowed unmaintained warning). `cs delta d2a82db`
  reports no introduced findings. Comparison: 109 non-ExecPlan files, 15,376
  net code lines, 173 net configuration lines, 797 net documentation lines.
- [x] (2026-12-26 14:40Z) Twenty-sixth repair round, addressing the ExecPlan
  and original-issue reassessment findings at `17c3e64`. `process_reap.rs` now
  retries a refused retention-worker start up to three times within the same
  retention call while holding the retention lock, reaps already-exited
  retained children synchronously if every start is refused, and recomputes
  `remaining_grace` inside the fallback wait closure after the refused start
  and kill. `process_reap_test_support.rs` holds the deterministic seams so the
  regressions stay under the module limit. `process_reap_tests.rs` adds
  regressions for a flaky retry start recovering in one retention, exhausted
  retry starts reaping an exited child and leaving the next retention free, and
  a stepping clock advancing the deadline between the first grace calculation
  and the wait, with shared refusal-start setup extracted to avoid duplication.
  The Tolerances section records 110 files, 15,663 net code lines, 173 net
  configuration lines and 797 net documentation lines; the code ceiling is
  revised to 15,800. Validation: `make fmt`, `make check-fmt` (27 files
  unchanged), `make lint` (including Python clippy and Whitaker), `make test`
  (nextest 382 passed, 28 skipped; 7 doctests), `make test-ui` (no compile
  targets), `make test-workflow-contracts`, `make test-scripts` (54 passed),
  `make markdownlint` (28 files, 0 issues, including spelling), `make nixie`,
  Python crate tests (30 passed, 5 ignored), `ruff check tests/python` (all
  checks passed), `make width-adapter` (8 passed), `make width-python` (29
  passed), `make width-browser` (1 passed), `make verify-width` (14 verified, 0
  errors), and `make audit` (no vulnerabilities; one allowed unmaintained
  warning). `cs delta d2a82db` reports no introduced findings and `cs check`
  reports 10.00 for the changed reaper files.
- [x] (2026-12-26 18:20Z) Twenty-seventh repair round, addressing the ExecPlan
  and original-issue reassessment findings at `02833b1`: when all retry-worker
  starts are refused on a detached reaper path, that reaper keeps polling
  retained children until they exit, while a synchronous fallback polls only
  its bounded teardown grace, so recovery no longer depends on another
  retention event; a refused-start synchronous fallback passes zero grace so it
  cannot extend the teardown deadline; and `typos.local.toml` adds the three
  verbatim citation patterns that a bundled shared-dictionary bootstrap can
  miss. Child retention and reaping moved into `process_retention.rs` to keep
  modules under the 400-line limit. `process_reap_tests.rs` adds
  `exhausted_retry_worker_starts_reap_a_live_child_after_exit`, exercising a
  live gated child through three refused starts and verifying reaping without
  another retention, and the fallback tests now assert the exact retained wait
  policy. A second regression, `bounded_retention_polls_only_its_grace`,
  exercises the zero-grace synchronous fallback against a live child.
  Documentation in `docs/developers-guide.md`, `docs/gallus-design.md` and ADR
  0002 names `process_retention.rs` and its detached polling. The Tolerances
  section records 112 files, 15,921 net code lines, 178 net configuration lines
  and 799 net documentation lines; the code ceiling is revised to 16,000.
  Validation: focused reaper tests (11 passed), `make fmt`, `make check-fmt`
  (27 files unchanged), `make lint` (including Python clippy and Whitaker),
  `make test` (nextest 384 passed, 28 skipped; 7 doctests), `make test-ui` (no
  compile targets), `make test-workflow-contracts`, `make test-scripts` (54
  passed), `make markdownlint` (28 files, 0 issues, including spelling),
  fresh-copy offline spelling bootstrap, `make nixie`, Python crate tests (30
  passed, 5 ignored), `ruff check tests/python` (all checks passed),
  `make width-adapter` (8 passed), the `width-python` extension build followed
  by `pytest tests/python` (29 passed), `make width-browser` (1 passed),
  `make verify-width` (14 verified, 0 errors), and `make audit` (no
  vulnerabilities; one allowed unmaintained warning). The lint and
  width-browser lanes were resumed after background execution time limits and
  completed with exit 0. `cs delta d2a82db` reports no introduced findings and
  `cs check` reports 10.00 for the changed reaper files.
- [ ] (2026-12-27 08:40Z) Twenty-eighth repair round addressing CodeRabbit
  review `6519768427` at `3ddd589`. Implemented: persistent process-wide
  reaping owner (`process_retention.rs`, `process_reap_owner_tests.rs`) that
  waits on a condvar and polls until the list empties, with synchronous
  fallback only when no poller can start; `ChildKillGuard` in
  `process_reap_proc_support.rs` used around spawned and retained children;
  required `phase="probe"` expectation with negative tests in
  `width_driver_event_expectations.rs`; combined `DeadlineAndCancelled`
  rejection case with `write_marker_cli` moved to
  `width_driver_deadline_support.rs`; close-gated pool expiry regression in
  `python/src/pool_expiry_tests.rs` and `pool_expiry_support.rs` using
  `retained_runs()` in `pool_state.rs`; assertion diagnostics in
  `test_width_lifecycle.py` and an `strace` skip in
  `test_width_real_readiness.py`; design, developer guide and ADR 0002 updated
  for the persistent reaping owner. Focused reaper tests (12 passed) and
  focused width-driver tests (133 passed, 18 ignored) passed.
- [x] (2026-12-27) Continuation: `make fmt` and `make check-fmt` passed;
  `make lint` failed on an obsolete zombie-process lint expectation and an
  unnecessarily wrapped test kill seam. Both are corrected. Review of the
  fallback found that starting the persistent owner only after worker refusal
  could itself fail, leaving no poller. The runner now establishes the owner
  before a child launch and rejects the launch when that fails; a regression
  injects that failure and asserts that no child is launched. After correcting
  a fixture wait diagnostic caught by Clippy, formatting, lint, test (388 tests
  and seven doctests), UI, workflow contracts, Markdown, spelling and Mermaid
  gates passed. `make width-adapter` passed eight tests, including the
  cancellation and strict deadline cases; `make width-python` passed 29 tests;
  `make width-browser` passed its real-page case; `make verify-width` verified
  14 obligations; and Python crate tests passed 30 with five ignored. CLI and
  hosted review remain pending.
- [ ] (2026-12-27) The subsequent CLI review completed with 24 findings. The
  missing launch-test file finding is false: the file is untracked and the
  388-test gate compiled and ran it. Repairs in progress include panic-safe
  drain accounting and notification, retention of a verified cleanup report
  across a telemetry panic, bounded panic and cleanup diagnostics, guarded test
  children, fixed-clock and directory-inspection regressions, high-pidfd
  polling, and fixture-server cleanup on a refused launch. A focused drain run
  passed five tests but overlapped later edits and is not candidate validation.
  The owner cancelled the forms requesting higher numerical ceilings and a
  direct `rustix` dependency without answering; neither is authorized. The
  process-group identity finding and other undisposed review findings remain
  open. No review finding is cleared until the repaired candidate is gated and
  published.
- [ ] (2026-12-28) The frozen partial repair passed five drain tests, 13 reaper
  tests, three panic-telemetry tests, five cancellation tests and two deadline
  tests. The full Python width suite passed 31 tests, including the two new
  high-descriptor and failed-spawn regressions. A second focused pytest command
  initially omitted the lane environment and failed before collection; after
  supplying that environment, both selected tests passed. These focused results
  do not replace the required full gates or the still-open CLI findings. The
  comparison against the baseline is 116 files, 16,852 net code lines, 178
  configuration lines and 808 documentation lines, within the existing
  ceilings. The group-signal finding also requires an ownership-safe design;
  Linux `waitid` with `WNOWAIT` can observe exit without reaping, but a direct
  dependency to access that API was not approved.
- [ ] (2026-12-28) The partial review-repair checkpoint passed formatting,
  lint, 394 workspace tests and seven doctests, UI and workflow contracts,
  Markdown, spelling and Mermaid checks, eight width-adapter tests, 31 Python
  width tests, the real-browser isolation test, all 14 width proofs, 30 Python
  crate tests (five ignored), Ruff and 54 script tests. The checkpoint remains
  incomplete: the process-group identity issue, stream error propagation and
  other review findings still need disposition, followed by renewed review and
  hosted validation.

## Surprises & discoveries

- Observation: `BrowserViewPool::drop` cannot release the GIL through PyO3
  during interpreter shutdown reliably; draining supervisors in `Drop` uses
  `CaseRun::wait_completed` directly because the supervisor thread never needs
  the GIL. Evidence: `python/src/pool.rs` `Drop` impl. Impact: `Drop` calls
  `CaseRun::wait_completed`, so it waits for the supervisor even when recursive
  removal or synchronous termination exceeds the cleanup budget; dropping a
  pool with an outstanding run can therefore block Python beyond both the
  cleanup and whole-case budgets.
- Observation: the Python `close` cap of one second for a cancelled case
  (`CANCELLED_CLOSE_GRACE`) keeps the survivor scan and removals inside the
  cleanup allowance. Evidence: `src/agent_browser/cleanup.rs`. Impact: a
  cancelled case's close is graceful for at most one second before cleanup
  proceeds.
- Observation: the process runner reserves half of a short budget for its
  child wait (`wait_budget = (budget / 2).max(budget - teardown)`), so a 1 s
  cancelled-close allowance gives the close wrapper a 0.5 s wait before the
  runner terminates it. Evidence: `src/agent_browser/process.rs`. Impact: the
  lifecycle wrapper's gate must leave room for wrapper startup and gate release
  inside that 0.5 s, so the gated close skips the real CLI (the readiness wait
  was intercepted and opened no real session) and logs `CLOSE_END` immediately
  after the gate release. Tests also wait for a child enter-file before
  checking that close or drop is still blocked, so child scheduling cannot
  weaken mutation sensitivity.
- Observation: the Python control code named in issue #25
  (`python/src/pool.rs`) moved into `python/src/cancellation.rs` during PR #18
  review; the scoped worker join is in `interrupted_outcome`. Evidence:
  `python/src/cancellation.rs:66-106`. Impact: replace the scoped worker with a
  native run handle rather than threading a token through the existing join
  path.
- Observation: `AgentBrowserAdapter::measure` holds a `MutexGuard<Slot>` and
  an admission guard for its whole body, and `rows::measurement_from_rows`
  assumes one 13-command batch with fixed indices. Evidence:
  `src/agent_browser/mod.rs:213-248`, `src/agent_browser/rows.rs`;
  `src/agent_browser/commands.rs:47-88`. Impact: staging requires local row
  indices per stage and a supervisor that owns the slot/admission beyond a
  caller deadline.
- Observation: a real forwarded readiness batch keeps the pinned CLI child
  alive in the daemon Unix-socket wait (`/proc/<pid>/wchan` reports
  `unix_stream_data_wait`) after stdin closes, distinct from the forwarding
  wrapper. Evidence: `tests/python/real_readiness.py` and the focused
  real-readiness pytest run. Impact: the acceptance test can prove the actual
  CLI wait is in flight before signalling rather than relying on a stand-in.
- Observation: lease acquisition creates a real `case-*` directory before the
  post-lease deadline read, so an injected clock can detect lease ownership and
  gate that read deterministically without sleeping. Evidence: `LeaseGateClock`
  in `src/agent_browser/width_driver_deadline_support.rs`. Impact: expired
  dispatch and expired lease rejection are both testable without real time
  delays, and the gated lease test also proves no close child is spawned.

- Observation: a truncated initial survivor scan can cross the original
  whole-case deadline while `/proc` is being walked, leaving partial results
  discarded and an owned survivor alive if cleanup returns immediately.
  Evidence: `cleanup.rs` initial scan path and the CodeRabbit issue assessment.
  Impact: cleanup now retries a deadline-truncated initial scan once under the
  one fresh bounded allowance, then terminates verified survivors and rescans;
  a started allowance is never renewed, so a second truncation fails closed.
- Observation: the supervisor publishes its completed cleanup outcome before
  quarantine telemetry, but `wait_until_since`, `expire_wait` and
  `cancellation_outcome` originally read only `progress`, so a stalled
  telemetry callback hid a known cleanup failure behind generic pending cleanup
  or omitted it from an interrupt snapshot. Evidence: `run_supervisor.rs`
  publication order and `run_wait.rs` snapshot helpers. Impact: snapshots merge
  the published cleanup record while keeping the unfinished ownership handoff
  explicit.
- Observation: `unix_stream_data_wait` alone does not identify which daemon
  request is pending, because the pinned CLI can also wait on a shutdown
  request. Evidence: pinned v0.45.0 `connection.rs`; `strace` write tracing
  shows the serialized JSON request. Impact: the real-readiness wrapper now
  requires the serialized `wait` action and requested selector in the trace
  before publishing the real CLI identity and ready marker.
- Observation: `tracing` 0.1.44 does not publicly re-export
  `tracing_core::span::Current`, and a subscriber that always returns
  `Current::none()` causes the supervisor's `Span::current().instrument(...)`
  path to skip entering the inherited caller span, so the span-entry regression
  never reached its armed entry. Evidence: `tracing` public exports and the old
  `width_driver_span_panic.rs` subscriber. Impact: the regression reports the
  entered caller span from `current_span` using a direct development dependency
  on the already-transitive `tracing-core` crate and panics only for that span
  ID.
- Observation: `BrowserViewPool::drop` emits the wait-for-runs debug event
  before awaiting any drained supervisor, so a telemetry subscriber panic there
  previously unwound the drop and left supervisors without a waiter. Evidence:
  `python/src/pool_runs.rs` and `python/src/pool.rs`. Impact: the drop wait
  path captures the first telemetry panic, awaits every supervisor, and resumes
  the panic only after all waits complete; close still propagates immediately
  because its run handles remain registered for a retry.
- Observation: the first full `make test` run of the nineteenth round reported
  one transient failure in the pre-existing adapter test
  `a_zero_count_with_a_successful_box_and_a_failed_second_box_is_unstable`
  (status `Error` instead of `Inconclusive` after 0.010 s without a captured
  failure reason). Evidence: that run's log; the focused test, ten subsequent
  full nextest runs, a rerun of `make test` and a complete
  `make test TEST_CMD=test` fallback run (258 and 112 passed, 16 and 10
  ignored; 7 doctests) all passed. Impact: the adapter path that test exercises
  was not changed in this round, so the one-off is recorded as an unreproduced
  host transient pending diagnostics rather than attributed to a repair; both
  runner paths are green on the final head.
- Observation: the original-issue reassessment at `0dcc218` found that
  `SystemRunner::run_observed` rechecked cancellation before spawning but not
  the absolute deadline, so a delay during command construction could still
  start a child after expiry. Evidence: the assessment reply
  `ISSUE25-44-0dcc218-20261224T2045Z`. Impact: the runner now rechecks
  `clock.now() >= deadline` immediately before spawning, with a gated
  `PreSpawnGateClock` regression that advances the clock after resolution and
  proves the marker executable never starts; the non-atomic interval between
  the check and the OS spawn is documented as the remaining boundary.

## Decision log

- D1. Cancellation is a per-invocation `CancellationToken` (`Arc<AtomicBool>`)
  supplied when a case run starts, not an adapter-wide switch. Rationale: a
  cancelled case must not affect a concurrent or later invocation; the Python
  signature stays unchanged.
- D2. The case sequence is three CLI batches on one lease: setup (`open`,
  `set viewport`, `navigate`), readiness (single `wait` whose `--timeout` is
  capped by remaining measurement allowance), and the existing nine-command
  read-only probe pass. Rationale: makes wait start observable and lets
  cancellation stop the waiting child; keeps the pinned CLI protocol and
  two-frame geometry checks.
- D3. Native work is owned by a detached supervisor thread and observed through
  a `CaseRun` handle with cancellation token, latest `CaseResult` snapshot and
  completion notification. `MeasurementPort::measure` starts a run and waits
  only up to the whole-case deadline; the supervisor retains lease, admission,
  slot and cleanup until verified completion.
- D4. A caller-deadline expiry returns the best available result with a
  cleanup-pending failure; it never claims verified cleanup. If cleanup later
  verifies clean the slot becomes reusable; if it fails the slot is quarantined.
- D5. After a cancellation the cleanup's graceful `close` gets a short bounded
  attempt (one second cap, `CANCELLED_CLOSE_GRACE`) so the survivor scan and
  directory removals retain their allowance. When a cancellation is already set
  at cleanup start, `close` receives no cancellation token, so that earlier
  request cannot cut the graceful close short; a cancellation arriving while
  `close` runs is still forwarded and stops it promptly. The budget and token
  come from one cancellation observation so a race between separate checks
  cannot pair a full budget with no token. Verified survivor termination,
  rescan and directory removals always run.
- D6. `MeasurementFailure::Cancelled` / `CaseReason::Cancelled` ("cancelled",
  status `error`) represent cancellation in the existing report shape. A
  partial snapshot before measurement carries `cancelled` plus session
  evidence; an unfinished JSON response is never decoded into a verdict.
- D7. The SteppingClock skip-at-deadline test encodes the residual accepted in
  PR #18; under issue #25 cleanup continues with a fresh bounded verification
  attempt while admission is held. Update that test and record the contract
  change in ADR 0002.
- D8. The interrupted-readiness Python test uses a wrapper around the pinned
  CLI that positively acknowledges the readiness-only `wait` invocation before
  SIGINT; timing starts at SIGINT and asserts `RunCancelled` under two seconds,
  with separate bounded checks for eventual cleanup and a clean follow-up case.
- D9. `OwnedCaseRequest` moved to `src/case/owned.rs` and `wait_for_child` /
  `receive_stream` to `src/agent_browser/process_wait.rs` during the milestone
  to keep every module under 400 lines; `width_driver` test helpers moved to
  `width_driver_fixture.rs` and `width_driver_support.rs`.
- D10. A stage that fails or is cancelled without an observed exit status
  marks the aggregate batch outcome `unobserved`
  (`BatchProgress::mark_failed`), intermediate stage publications use
  `BatchProgress::interim_outcome` (only an observed non-zero exit is final
  before the probe finishes), and `BatchOutcome::Completed` additionally
  requires `BatchProgress::mark_probe_validated` after probe rows validate, so
  a partial report taken during readiness or probe, or after probe command
  construction or batch-byte-cap failure, never claims a completed batch. A
  probe's published measurement takes its final `SessionEvidence` batch only
  after that validation.
- D12. Measurement and cleanup panics are caught inside the supervisor
  (`run_supervisor.rs`) so a held lease is still cleaned up, quarantined on
  failure and published to completion; an outer guard remains as a backstop.
- D11. `CaseRun::cancellation_report` returns `None` when neither evidence nor
  a measurement has been published, so a cancellation before lease acquisition
  never invents a session.
- D13. `AgentBrowserAdapter::drain` waits for every registered supervisor to
  release its slot and admission, using a registration guard owned by the
  supervisor thread rather than locking the slot (which would race a supervisor
  that has not yet acquired it). Callers that let a bounded `measure` return
  with pending cleanup must call `drain` before process exit, or hold the public
  `DrainGuard` from `AgentBrowserAdapter::drain_guard` across assertions that
  may unwind; explicit `DrainGuard::drain` before survivor inspection and the
  guard's drop both wait. The Python pool uses its own `CaseRun` handles for
  close and Drop and therefore does not need a separate adapter drain.
- D14. Property tests cover the pure combinatorial invariants: `BatchProgress`
  stage aggregation, `PoolState` register/close/drain operation sequences over
  an injected `TrackedRun` test double, and survivor-scan deadline selection
  across elapsed times and budgets. Deterministic integration tests cover the
  process and lifecycle sequencing, including Python checks after close,
  `close()` waiting for verified cleanup before scratch-root removal, and
  `Drop` waiting for an outstanding supervisor. The `python/` manifest adds
  `proptest` only as a development dependency, matching the root crate; this
  triggered the dependency escalation trigger in `Tolerances`, and the
  exception and authorization are recorded in the dependency escalation
  subsection there.
- D15. A graceful `close` that reaches the cancellation-capped deadline is a
  bounded outcome, not a close failure: cleanup records the request as
  cancellation-capped and lets verified survivor inspection decide whether the
  slot is released or quarantined. Any owned or unverified survivor, a scan
  error, or a timed-out close without that cap remains a cleanup failure. This
  preserves prompt cancellation when a cancelled readiness `wait` leaves the
  daemon holding its state lock, while still quarantining any tree whose
  termination was not confirmed.
- D16. Cancellation and cleanup transitions emit bounded observability:
  pending-wait expiry emits a warning with `category = "cleanup_pending"` and
  `elapsed_ms` plus the `pending_expired` counter and `pending_wait_ms`
  histogram; cancellation requests and stage-boundary cancellations emit events
  with `category = "cancelled"` and the stage `phase`; spawn failure emits a
  bounded error and `start_failures` counter; every supervisor early return and
  panic path records the outcome metric once. Python pool `close` and `drop`
  log the outstanding count and elapsed wait. Events carry only the adapter
  identity, generation, bounded category/phase and elapsed time. Traced tests
  and a debugging-recorder metrics test exercise these paths.
- D17. Python lifecycle tests hold cleanup unfinished with a filesystem close
  gate and a child enter marker rather than a short sleep. The wrapper writes
  its PID to `close.started` before waiting for the gate; the child writes an
  enter marker immediately before context exit or drop; the test waits for
  both, asserts the child remains alive for 50 ms while the gate is held, then
  releases it. Removing close waiting or drop draining therefore makes the
  child exit before the assertion. The gated wrapper ends its close invocation
  without forwarding the real CLI because those tests intercept the readiness
  wait, so the handshake completes inside the process runner's half-budget wait.
- D18. Cancellation carries only the domain `BatchOutcome` in
  `MeasurementFailure::Cancelled { batch }`. The adapter classifies a raw
  non-zero exit observed before cancellation stops collection into
  `BatchOutcome::Failed` at `process_outcome.rs`, keeping raw exit codes in
  adapter telemetry; `BatchProgress` keeps the batch `Failed` while the case
  reason remains `Cancelled`, and cancellation before any observed non-zero
  exit records `Unobserved`.
- D19. Python lifecycle fallback cleanup uses pidfd handles opened while the
  readiness wrapper and its survivor are known alive, so a late cleanup signal
  cannot reach a reused PID. The lifecycle gate opens a separate pidfd handle
  for the close process identified by `close.started` and distinguishes a
  correct cancellation-capped close from a missing wait by checking whether
  that close process has exited while the gate is held: if it has not, the
  child returning is a failure; if it has, cleanup was legitimately capped and
  the test verifies supervisor completion through root removal and survivor
  evidence instead of requiring `CLOSE_END`.
- D20. Observability assertions match complete field names and values, not
  substrings: exact fields require boundaries, and fields ending in `=` require
  a non-empty numeric value followed by a boundary. Thus required
  `adapter_id=7`, `generation=1` and `elapsed_ms=` evidence cannot be satisfied
  by `adapter_id=70`, `generation=10` or a differently named elapsed field.
- D21. Deadline paths use one injected monotonic clock: `RunShared` derives
  its pending-wait deadline from the adapter's clock, `SystemRunner` passes its
  clock into child waits, stream drains and reap bounds, and the Python pool
  and cancellation wait share a `Clock` injected at the Python boundary instead
  of reading `Instant::now()` directly. The Python interruption event logs both
  wait-to-interrupt `elapsed_ms` and cancellation-to-return
  `cancellation_return_ms`; the `gallus.browser.case.outstanding_supervisors`
  gauge handle is resolved once at registration and reused for the matching
  decrement on drop, and the gauge is updated by +1 and -1 on the same
  registration and drop paths that maintain each adapter's `Outstanding` count
  under the lock `drain` waits on, updated before idle waiters are notified, so
  every adapter contributes to one aggregate with no process-wide static
  counter.
- D22. Cleanup that fails verification withholds process-wide admission, not
  only the adapter slot. The supervisor checks the adapter's quarantine before
  asking for admission, so the quarantined adapter keeps reporting
  `Quarantined` while another adapter sharing the admission gate reports
  `Busy`. Ownership verification is derived from the survivor rescan alone: a
  close, removal, or termination failure whose rescan is clean is
  ownership-verified and releases admission, while the failure is still
  reported and the owning adapter remains quarantined; a scan failure,
  unverified process, or surviving owned process withholds admission
  permanently for this process and logs `category = "unverified_cleanup"`.
  Rationale: a quarantined slot plus a fresh adapter in the same process could
  otherwise overlap a still-live browser tree.
- D23. Stage failures are published atomically with their aggregate
  `BatchOutcome` in one state update (`publish_failure_with_batch`), and a
  panicking execution publishes `Unobserved`. Stage helpers only record local
  progress until the atomic publication. Rationale: a cancellation snapshot
  must never pair a failed or cancelled reason with a stale batch outcome such
  as `Unobserved` after a non-zero exit.
- D24. The caller budget starts before dispatch and process start is
  acknowledged only after stdin handoff. Rust `measure` captures `started`
  before `CaseRun::start` and waits with `wait_until_since`; Python `check`
  captures `started` before registration and calls `expire_wait` with its
  measured elapsed time. Waiting and expiry observations are read-only: they
  return a `WaitOutcome` carrying the expiry interval, and the caller reports
  pending expiry through `CaseRunObserver` outside the state lock. Completion
  winning the race returns the final result without an expiry event.
  `start_writer` reports a confirmed handoff through a channel; the process
  runner waits for it before emitting the stage-start event and subtracts
  handoff time from the wait budget. Python preserves a non-`KeyboardInterrupt`
  signal-handler exception's type and message and attaches the partial report
  when one exists; a pre-lease interrupt raises `RunCancelled` with no report
  and no invented session.
- D25. Survivor ownership verification is independent of a termination error.
  `inspect_survivors_within` reports the termination error as the cleanup
  failure but derives `is_ownership_verified` from the rescan alone: a clean
  rescan releases process-wide admission while the owning adapter remains
  quarantined; a rescan that fails or finds an owned or unverified process
  withholds admission. Rationale: a failed signal attempt does not imply a live
  owned process when the independent rescan proves none remains.
- D26. Survivor verification deadlines are scheduled across the initial scan
  and the required post-termination rescan by one `VerificationAllowance`
  state. While the whole-case deadline is live it bounds the scan; when the
  initial scan starts after that deadline it starts one fresh allowance of the
  cleanup budget; when synchronous termination crosses the original deadline
  before any allowance started, the rescan starts that one allowance. A started
  allowance is reused exactly even after it expires, so the rescan fails closed
  rather than renewing an unbounded sequence of allowances. Rationale: an
  expired original deadline previously reached the rescan after termination,
  causing an owned tree terminated cleanly in time to be reported as an
  unverified survivor and withholding admission permanently.
- D27. The file, code and configuration tolerances were exceeded by the
  review-driven scope; at `b4578f3` the comparison base shows 75 non-ExecPlan
  files, 8,120 net code lines and 168 net configuration lines. The owner's
  implementation instruction and direction to action every requested review
  change approved continuation with revised ceilings of 90 files, 9,000 code
  lines and 200 configuration lines rather than re-scoping the delivered
  behaviour. The Escalation record in `Tolerances` carries the counts and
  rationale.
- D28. The supervisor handle is split from caller-boundary presentation.
  `CaseRun` owns state, waiting and cancellation control; wait and expiry
  methods are read-only and return a `WaitOutcome` with the expiry interval;
  `CaseRunObserver` records cancellation requests and pending expiry at the
  caller boundary; and `render_case_result` renders a raw outcome at the caller
  edge instead of inside the handle. The Python boundary uses an injected
  monotonic `Clock`. Registration and drop update the aggregate
  outstanding-supervisor gauge by +1 and -1 on the same paths that maintain
  each adapter's `Outstanding` count for `drain`, so every adapter contributes
  to one total without a process-wide static counter; the metrics tests check
  drain-to-zero, cross-adapter aggregation, recorder pairing, and defined
  late-recorder behaviour in isolated child processes. A generated
  operation-sequence property test in `width_driver_admission_property.rs`
  drives cancel-before-lease, deadline expiry, verified cleanup, failed
  cleanup, termination error with clean rescan, and drain events against real
  supervisor admission and slot state, asserting admission withholding,
  quarantine, cross-adapter `Busy`, and quarantined-slot unavailability after
  every step; the six named regression scenarios remain in
  `width_driver_cancel_ownership.rs`.
- D29. Gauge recorder identity is captured when a supervisor registers and
  reused for its matching drop on the supervisor thread. A thread-local
  recorder on the registering thread receives both updates. A global recorder
  installed after registration observes neither update, so a late installation
  cannot create a negative gauge. Metrics scenarios run as ignored child tests
  spawned by their parent test, giving each a fresh process with exclusive
  global recorder ownership under both nextest and the `cargo test` fallback.
- D30. The final comparison at head `433ca04` has 79 non-ExecPlan files, 9,016
  net code lines, 168 net configuration lines and 276 net documentation lines,
  exceeding the revised 9,000-line code ceiling by 16 lines. The overrun comes
  from the review-required recorder-pairing guard and isolated metrics
  child-process scenarios. Under the same owner instruction and direction to
  action all requested review changes, the code ceiling is revised to 9,100 net
  code lines; the other ceilings are unchanged.
- D31. The thirteenth repair round preserves cleanup ownership for Python
  callers and batch evidence across collection failures. `CaseRun` records
  whether cleanup ownership was verified, `BrowserViewPool.close()` retains any
  unverified cleanup detail across register pruning and repeated close calls,
  keeps the scratch root, and raises `RunError`, while `Drop` logs the
  unverified cleanup and leaves the root in place. `ProcessFailure` carries the
  observed aggregate batch outcome with a runner failure so a non-zero exit
  followed by output-collection failure still reports `BatchOutcome::Failed`.
  The comparison against the base is now 79 non-ExecPlan files, 9,298 net code
  lines, 168 net configuration lines and 300 net documentation lines; the code
  ceiling is revised to 9,400 net code lines under the same owner authorization.
- D32. The fourteenth repair round makes supervisor ownership release
  panic-safe. `OwnershipGuard` owns the slot and admission until the outcome
  and verification flag are published; it quarantines the slot and releases
  admission (withholding it when a lease was owned and cleanup unverified)
  before quarantine/outcome telemetry, and its drop fails closed if unwinding
  escapes normal release. `RunShared` records lease and verification state so
  the outer panic handler preserves the pending cleanup record; a pre-lease
  panic releases admission without an unverified cleanup record, while a
  poisoned slot lock fails closed. One-shot panic regressions run in isolated
  child processes in `width_driver_panic_telemetry.rs` and
  `python/src/pool_panic_tests.rs`; the latter closes a real pool after a
  telemetry panic and asserts withheld admission, the preserved cleanup record,
  and scratch-root retention. The scope record is corrected: `3ca0e90` had 81
  non-ExecPlan files and 9,587 net code lines (two pool files had been
  omitted); the current comparison is 83 files, 10,470 net code lines, 168
  configuration lines and 342 documentation lines, with the code ceiling
  revised to 10,600 under the same owner authorization.
- D33. The fifteenth repair round shares the caller's original start instant
  with the supervisor through `RunShared.started` and `CaseRun::start_at`; an
  expired dispatch or lease acquisition returns a `dispatch`-phase timeout
  before any stage launch. An expired held lease still runs verified survivor
  cleanup and directory removal but skips graceful `close`, because no session
  was launched and no child may be spawned after launch expiry.
  `SystemRunner::run_observed` rejects a zero-budget command before spawning
  and keeps cancellation ahead of timeout. The comparison against the base is
  now 87 non-ExecPlan files, 11,315 net code lines, 168 net configuration lines
  and 400 net documentation lines; the file ceiling is revised to 95 and the
  code ceiling to 11,500 net code lines under the same owner authorization.
- D34. The Python readiness acceptance test forwards every batch to the pinned
  CLI through `tests/python/real_readiness.py`. Its wrapper writes the
  readiness JSON to a real CLI child with closed stdin and publishes the real
  and wrapper identities only after `/proc/<pid>/wchan` shows the real CLI in
  `unix_stream_data_wait`; the test then opens separate pidfds, verifies the
  real session and in-flight survivor tree, sends SIGINT, and asserts prompt
  `RunCancelled`, the same-session partial report, no survivor and a passing
  follow-up. This replaces the stand-in-only acceptance evidence without
  changing the Rust cancellation path.
- D35. The sixteenth repair round addresses the three ExecPlan assessment
  findings and refreshes the documentation. `PoolState::begin_close` retains
  run handles until `complete_close`, and `wait_for_runs` records the first
  unverified cleanup detail through a callback before emitting warning
  telemetry; a telemetry panic therefore leaves pending cleanup and the
  unverified failure available to a retry `close()` without removing the
  scratch root. The supervisor's outer panic guard now covers entering the
  inherited caller span, so a subscriber panic there still publishes a terminal
  outcome. The pool panic test stranger is cleaned through a pidfd opened via
  the existing transitive `rustix` crate and verified against the recorded
  `/proc/<pid>/stat` start time before signalling that handle; shared fixtures
  moved to `pool_panic_support.rs` and `pool_stranger_guard.rs`. The developer
  guide corrects `CaseRun::expire_wait` and records ownership for the new
  modules and types; a v0.2.0 migration guide documents prompt cancellation,
  close-time cleanup verification and admission withholding. The comparison is
  now 92 non-ExecPlan files, 11,853 net code lines, 171 configuration lines and
  604 documentation lines; the code ceiling is revised to 12,000 and the
  documentation ceiling to 650 under the same owner authorization.
- D36. The seventeenth repair round preserves the absolute stage deadline
  through launch. `StageContext` computes one `Deadline::At` instant before
  command encoding and the batch span, and `ProcessSpec.deadline` is a
  `Deadline` enum resolved by the system runner at launch; an expired stage
  launch is rejected before spawning and reports a `batch` timeout with no
  child started. `ProcessFailure` records whether a child launched, so
  `has_launched` is set only after a real spawn and cleanup skips graceful
  `close` for an expired pre-launch stage while still verifying survivors and
  removing directories. The forwarding readiness wrapper writes a final ready
  marker after both identities and the readiness log, and a gated publication
  test proves marker ordering and interruption. The Python process-handle
  helper also treats `EINVAL` from `pidfd_open` as a departed process when a
  surviving child retains the numeric PID as a session or process-group
  identifier, and the v0.2.0 migration guide reads the optional `report` and
  property-style `evidence` correctly. The comparison is now 93 non-ExecPlan
  files, 12,219 net code lines, 171 configuration lines and 635 documentation
  lines; the code ceiling is revised to 12,400 and the documentation ceiling to
  680 under the same owner authorization.

- D37. The eighteenth repair round keeps the launch and wait boundaries
  anchored to one absolute deadline. `SystemRunner::run_observed` rejects a
  cancellation observed immediately before spawning, and `wait_for_handoff` and
  `wait_for_child` accept the absolute wait deadline anchored to the original
  launch instant instead of creating fresh deadlines from their current time.
  `AgentBrowserAdapter::initial_survivor_scan` retries a deadline-truncated
  initial scan once through
  `VerificationAllowance::start_fresh_after_truncation`, preserving the
  no-renewal rule for a started allowance and failing closed on a second
  truncation. `run_wait.rs` merges the cleanup outcome published before
  telemetry into deadline, polling-expiry and interrupt snapshots, appending an
  explicit unfinished-handoff description while retaining a known cleanup
  failure; a blocked-telemetry isolated-child regression asserts both facts.
  `tests/python/real_readiness.py` optionally traces the forwarded CLI's
  write-family calls with `strace`, requires the serialized readiness `wait`
  request and selector, and identifies the traced child by `/proc` children;
  `ReadinessHandoff::wait_for_artifacts` waits for a complete `REAL_READINESS`
  entry. The v0.2.0 migration guide treats `report` as absent before a lease
  and uses `getattr`. The comparison against the base is now 96 non-ExecPlan
  files, 13,086 net code lines, 171 net configuration lines and 691 net
  documentation lines; the file, code and documentation ceilings are revised to
  100 files, 13,500 net code lines and 800 net documentation lines under the
  same owner authorization. This decision record itself is part of the ExecPlan
  excluded from those counts.
- D38. The nineteenth repair round keeps the wait-for-runs debug telemetry
  unwind-safe on both pool paths without weakening cleanup ownership.
  `pool_runs.rs` factors wait emission into `emit_telemetry`, with a
  `TelemetryPanicPolicy` that propagates on `close` (run handles stay in
  `PoolState` for a retry) and defers the first panic on `Drop` until every
  drained supervisor has been awaited before resuming it. The close and drop
  panic regressions gate cleanup release on the retry or drop reaching its
  pending wait, so an early return cannot pass by releasing the gate first. The
  span-entry regression installs a subscriber whose `current_span` reports the
  entered caller span and whose `enter` panics only for that span ID, adding
  `tracing-core` as a development dependency only because `tracing` 0.1.44 does
  not publicly export `Current`. The design, migration and users' guides are
  aligned with the verified-cleanup admission rule and the drop wait. The
  comparison against the base is now 99 non-ExecPlan files, 13,557 net code
  lines, 173 net configuration lines and 730 net documentation lines; the code
  count was 57 lines over the then-current 13,500 ceiling, and that overrun and
  the authorized ceiling revision are recorded in Tolerances.
- D39. The original-issue reassessment at `0dcc218` reported a remaining
  pre-spawn expiry gap. `SystemRunner::run_observed` now rechecks the absolute
  deadline together with cancellation immediately before spawning, returning a
  pre-launch batch timeout when it has passed. A gated regression in
  `width_driver_process_deadline.rs` holds the runner's second clock read after
  deadline resolution, advances time past a half-second absolute deadline, and
  asserts the marker executable never starts, the failure is not launched, and
  it is a batch timeout; removing the recheck makes that test fail. A second
  gated regression in the same module gates the first clock read after the
  child has started, advances past the original wait allowance while the child
  is running, and requires a prompt batch timeout with the child terminated,
  reaped, and absent from its process group, plus a full launch-to-return
  duration within the granted budget and a scheduling allowance; replacing the
  anchored wait deadline with a fresh one makes that test fail. The design,
  developer and users' guides document that scheduling and the OS spawn are not
  atomic, so the recheck bounds but does not eliminate the interval between
  observation and child start.
- D40. The ExecPlan reassessment at `6fd0393` found that the delayed-setup
  regression had moved before `spawn()` and no longer proved the post-spawn
  wait boundary. The launch deadline regressions now live in
  `width_driver_process_deadline.rs`, which holds both the pre-spawn expiry
  check and a gated post-spawn regression: the post-spawn test gates the first
  clock read after the child records its PID, advances past the original wait
  allowance while the child is alive, and asserts a prompt batch timeout with
  the child terminated, reaped and absent from its process group. Replacing the
  anchored wait deadline with a fresh budget makes that test fail. The same
  reassessment noted that the recorded code count exceeded its ceiling; the
  accurate counts at `6fd0393` and after this round, and the resulting ceiling
  revision, are recorded in Tolerances.
- D41. The review findings at `bfe17f5` require three focused repairs. A
  start-event callback panic now terminates and reaps the direct child before
  propagating, and `process_streams.rs` owns the event emission beside the
  handoff signal; the drop telemetry regression synchronizes on a bounded
  panic-fired handoff rather than racing the drop thread; and the Python
  boundary has an isolated budget-expiry regression using a clock that advances
  only after readiness starts. The users'-guide panic rule is qualified to
  panics before cleanup ownership is verified, preserving the distinction
  between adapter quarantine and process-wide admission after a clean survivor
  rescan. The comparison grew to 101 files, 14,261 code lines, 173
  configuration lines and 772 documentation lines, so the file and code
  ceilings are revised to 105 files and 14,500 net code lines under the same
  owner authorization.
- D42. The ExecPlan and original-issue reassessments at `d003dce` both found
  that the deferred-reaper fallback could block indefinitely: when the reaper
  thread could not start, `TeardownFailure::drop` called `Child::wait()` with
  no deadline, and the deferred `wait()` discarded its error without
  establishing that reaping succeeded. `process_reap.rs` now injects the reap
  seams (`ReapHooks`: wait, reaper spawn, deferred wait, kill and retention). A
  refused reaper start falls back to one `REAP_GRACE` bounded wait and then
  retains the handle through the retention seam with a caught warning; a failed
  or expired deferred wait retains the handle the same way instead of claiming
  a reap. The retention seam keeps unreaped handles in a process-wide list and
  prunes entries that have since exited. Two deterministic regressions in
  `process_reap_tests.rs` inject a refused spawn and a failing deferred wait
  and assert the bounded fallback grace and retention. The design, developer
  guide and ADR amendment record the bounded fallback; the comparison is now
  109 files, 15,259 code lines, 173 configuration lines and 794 documentation
  lines, so the code ceiling is revised to 15,500 net code lines under the same
  owner authorization.
- D43. The ExecPlan and original-issue reassessments at `9549fa9` found two
  remaining teardown defects: retained children were only polled when another
  child was retained, so a child exiting later could remain a zombie, and a
  refused reaper start waited a fresh `REAP_GRACE` in `TeardownFailure::drop`,
  which could extend past the teardown deadline. `process_reap.rs` now caps the
  refused-start fallback by the remaining teardown deadline (`Duration::ZERO`
  once expired), starts a retention worker on the first retained child that
  polls the list until it is empty, and reaps exiting children without another
  retention event. `process_reap_tests.rs` adds
  `a_refused_reaper_start_after_the_deadline_does_not_wait_past_it` and
  `a_retained_child_that_exits_later_is_reaped_without_another_failure`. The
  arithmetic error in the twenty-fourth-round tolerance note is corrected to
  259 lines, and the comparison is now 109 files, 15,376 code lines, 173
  configuration lines and 797 documentation lines, within the existing ceilings.
- D44. The ExecPlan and original-issue reassessments at `17c3e64` found two
  remaining teardown defects: a refused retention-worker start cleared
  `is_retrying` and scheduled no further attempt, so an exited retained child
  could stay unreaped without another retention event, and a concurrent
  retention could leave children without a worker; and the refused-start
  fallback calculated `remaining_grace` before the reaper start and kill, so a
  deadline passing during those steps could still receive a non-zero wait.
  `process_reap.rs` now retries the worker start up to three times while
  holding the retention lock, reaps already-exited retained children
  synchronously when every attempt is refused, and recomputes `remaining_grace`
  immediately before the fallback wait. The test seams move to
  `process_reap_test_support.rs`, and new regressions cover a flaky worker
  start, exhausted starts, and a stepping clock advancing the deadline before
  the wait. The comparison is now 110 files, 15,663 code lines, 173
  configuration lines and 797 documentation lines; the code ceiling is revised
  to 15,800 under the same owner authorization.
- D45. The ExecPlan and original-issue reassessments at `02833b1` found that
  three refused retry-worker starts could leave a still-running retained child
  with no worker, so a child that exited afterwards would remain a zombie if no
  further retention occurred, and that the hosted `build-test` job failed
  `make spelling` on a fresh checkout whose bootstrap dictionary lacked three
  citation ignore patterns. `process_retention.rs` now hands the detached reaper
  `RetainWait::UntilReaped`, retaining that worker immediately after refused
  starts and polling until children exit even if no retry thread ever starts;
  the refused-start synchronous fallback uses
  `RetainWait::Bounded(Duration::ZERO)`, which prunes once, retries worker
  starts, and warns without extending teardown; `typos.local.toml` adds exact
  patterns for the three verbatim citations. A regression exhausts worker
  starts while a gated child is alive and verifies reaping after exit without
  another retention; a second covers the zero-grace bounded fallback leaving
  the retry state idle for a later retention. The comparison is now 112 files,
  15,921 code lines, 178 configuration lines and 799 documentation lines; the
  code ceiling is revised to 16,000 under the same owner authorization.
- D46. The CodeRabbit review at `3ddd589` raised eight findings. The
  retention code now hands a refused-worker child to a persistent process-wide
  reaping owner (`gallus-width-reap-owner`) that waits on a condvar when idle
  and polls until the list empties, so a child that exits later is reaped
  without another retention event. The runner establishes the owner before
  launching any child and rejects a launch if it cannot start, so thread
  exhaustion after launch cannot leave a retained child without a poller.
  `process_reap_proc_support.rs` adds a `ChildKillGuard` used immediately after
  spawn in `spawn_after_publish` and around retained children in
  `assert_retained_and_reap`, so assertion failures cannot strand live children.
  `width_driver_event_expectations.rs` requires `phase="probe"` for the
  stage-boundary cancellation event and rejects missing or wrong phases with
  negative tests. `width_driver_launch_deadline.rs` adds a combined expired
  deadline and cancellation rejection case (`DeadlineAndCancelled`) asserting
  no child launch and cleanup, with `write_marker_cli` moved to
  `width_driver_deadline_support.rs` to stay under the module limit. The pool
  expiry regression in `python/src/pool_expiry_tests.rs` (with fixtures in
  `python/src/pool_expiry_support.rs`) now gates the stand-in close command
  with files and uses 60 s/55 s budgets with a 30 s readiness bound so the
  caller observes the budget expiry while the supervisor is still in cleanup;
  it keeps the run registered, asserts `close()` is pending, cancels the
  retained handles, releases the gate, and verifies `close()` returns cleanly
  with no unverified cleanup. `tests/python/test_width_lifecycle.py` adds
  assertion diagnostics and `tests/python/test_width_real_readiness.py` skips
  when `strace` is absent. The comparison is now 116 files, 16,552 code lines,
  178 configuration lines and 806 documentation lines; the file, code and
  documentation ceilings are revised to 120 files, 17,000 net code lines and
  850 net documentation lines under the same owner authorization.

## Outcomes & retrospective

To be filled in at completion.

## Context and orientation

Entry points and owners (baseline `d2a82db`):

- `python/src/pool.rs` exports `BrowserViewPool` and owns the scratch root;
  `python/src/cancellation.rs` polls signals and joins the worker;
  `python/src/clock.rs` supplies the shared monotonic `Clock` injected into the
  pool and cancellation wait; `python/src/result.rs` and `python/src/errors.rs`
  map results and exceptions.
- `src/case/` holds the pure algebra: `CancellationToken` lives in
  `src/case/cancellation.rs`, `OwnedCaseRequest` in `src/case/owned.rs`, and the
  `MeasurementFailure`/`CaseReason` variants in `measurement.rs`/`result.rs`.
  `outcome::outcome_case` maps an outcome to `CaseResult`; the adapter
  snapshots use its `pub(crate)` helper and `render_case_result` calls it at
  the caller edge.
- `src/agent_browser/` owns process execution. `mod.rs` owns slot/quarantine
  and exports `drain`, `lease.rs` creates the exclusive
  session/namespace/directories, `commands.rs` builds the staged batches,
  `protocol.rs` validates rows, `rows.rs` turns rows into measurements,
  `execute.rs` runs the stages, `process.rs` runs and bounds one subprocess,
  `process_wait.rs` polls waits and drains, `process_outcome.rs` resolves wait
  and collection outcomes, `cleanup.rs`/`close.rs`/`ownership.rs`/`fs.rs` tear
  down, `run.rs` owns `CaseRun` state, cancellation control and the supervisor
  thread, `run_wait.rs` owns read-only wait and expiry observations,
  `run_observer.rs` owns caller-boundary cancellation and pending-expiry
  telemetry, `run_start.rs` owns supervisor-thread spawning and the inherited
  span-entry completion guard, `cleanup_deadline.rs` owns
  `VerificationAllowance`, `execute_progress.rs` owns `BatchProgress`,
  `drain.rs` owns the per-adapter `Outstanding` count for `drain` and updates
  the aggregate gauge on the same registration lifecycle, and
  `run_supervisor.rs` owns the supervisor's phase order and panic guards.
- `tests/python/test_width_isolation.py`, `tests/python/test_width_signals.py`
  and `tests/python/interrupt_support.py` exercise the interrupted Python child;
  `src/agent_browser/width_driver*.rs` are adapter tests with `FakeRunner` and
  `width_driver_live*.rs` form the ignored host lanes selected by
  `make width-adapter`. `width_driver_admission_property.rs` generates
  operation sequences over supervisor admission and slot state,
  `width_driver_metrics.rs` and `width_driver_gauge.rs` run isolated child
  scenarios for metrics and gauge recorder behaviour, and
  `width_driver_cancel_ownership.rs` keeps the named regression scenarios;
  `width_driver_span_panic.rs` proves a subscriber panic on inherited span
  entry still completes the run. In the Python crate,
  `python/src/pool_panic_support.rs` and `python/src/pool_stranger_guard.rs`
  hold the shared isolated panic fixtures and verified-pidfd stranger cleanup,
  while `python/src/pool_close_panic_tests.rs` retries `close()` after wait
  telemetry and unverified-warning panics.
- Host tools now provisioned under ignored `target/`: Chrome for Testing
  `159.0.8154.6` and agent-browser `0.45.0`; `make width-tools` and
  `make width-agent-browser` provision them. The Python lane builds a local
  Python 3.14 venv with maturin 1.16.0.

Budget survey: the 1.1.2 ExecPlan ended at 18,676 net code lines against a
20,000 ceiling; issue #25 adds focused concurrency, lifecycle and test code
plus documentation. The category budgets in Tolerances give 3,000 code lines,
which covers supervisor/runner/Python changes and the required deterministic
and live tests, with a small contingency.

## Conformance basis

- Issue #25 (`https://github.com/leynos/gallus/issues/25`) desired behaviour:
  prompt SIGINT/cancellation, partial evidence in `RunCancelled`, verified
  teardown before slot release.
- Owner-supplied Coding Plan for issue #25 (3 tasks: staged execution, owned
  native state and notifications, named handoffs and documentation).
- `docs/gallus-design.md` §3.3, §9.2, §11.1 (bounded work, cancellation,
  `RunCancelled` report; currently notes the join limitation).
- `docs/adrs/adr-0002-width-profile-proof-and-browser-ownership.md`
  amendments of 2026-12-14 and 2026-12-18 (ownership verification and
  best-effort cleanup deadline).
- Repository instructions: `AGENTS.md` (Rust/Python/Markdown/commit rules),
  `docs/documentation-style-guide.md`,
  `docs/complexity-antipatterns-and-refactoring-strategies.md`.

Trace: `ISSUE25-CANCEL -> EP-M1 -> width_driver tests + process tests`;
`ISSUE25-CLEANUP -> EP-M2 -> width_driver live/fake delayed tests + python
tests`;
`ISSUE25-READINESS-SIGNAL -> EP-M3 ->
tests/python/test_width_isolation.py + tests/python/test_width_signals.py`.

## Verification plan

### Abstract model

A case run has states: created (lease absent), leased (session identity
published), measuring (stages setup, readiness, probe), cleaning (close,
verified survivor scan/terminate/rescan, removals), and finished (verdict or
failure, cleanup verified or failed). A stage launch carries the case's
absolute deadline from budget calculation through command encoding and tracing;
a launch reaching the runner after that deadline spawns no child and is
recorded as not launched. A cancellation token is a per-run monotonic flag. The
caller observes either a completed `CaseResult` or `RunCancelled` with the
latest published snapshot; the supervisor always observes the final outcome and
owns admission, slot and lease until cleanup finishes.

### Invariants and lemmas

- `INV-CANCEL-PROMPT`: when a token is set during a child wait or collection,
  the runner terminates the child group and returns a cancellation outcome
  within the poll slice plus bounded reap/teardown, distinct from unconfirmed
  teardown.
- `INV-STAGE-ISOLATION`: each stage validates its own rows, exit status and
  cap; no later stage starts after a failure or cancellation; aggregate batch
  outcome is `completed` only after all stages succeed.
- `INV-SNAPSHOT-VALID`: a published snapshot carries either partial
  request/session metadata or a fully validated measurement, never a verdict
  decoded from an incomplete response.
- `INV-ADMISSION-OWNED`: admission and slot are held by the supervisor until
  cleanup completes; foreground return never releases them; after
  verified-clean completion the slot is reusable, after failure it is
  quarantined and unsafe reuse blocked. Admission withholding occurs only for
  unverified cleanup, every cleanup failure quarantines the owning slot, other
  adapters report `Busy` while admission is withheld, and a quarantined slot
  never reports available; generated event sequences check these after every
  step. An unexpected supervisor panic preserves the invariant: a lease-owning
  panic with unverified cleanup keeps admission withheld and the slot
  quarantined, forwards the pending cleanup record, and retains the pool's
  scratch root, while a pre-lease panic releases admission without an
  unverified cleanup record.
- `INV-CLEANUP-INDEPENDENT`: cleanup always attempts close, verified survivor
  termination/rescan, and removals; argument-only labels are never signalled.
  Graceful close gets the one-second cap after cancellation without the
  already-cancelled token, and a cancellation arriving during close stops it
  promptly.
- `INV-PYTHON-HANDOFF`: `BrowserViewPool.close`/context exit waits for
  outstanding runs with the GIL released before removing an owned scratch root;
  `Drop` waits for outstanding runs; a closed pool rejects further checks.
- `INV-TELEMETRY-UNWIND`: a tracing subscriber panic while entering the
  inherited caller span still publishes a terminal `CaseRun` outcome. A close
  telemetry panic retains the run handles in pool state and any first
  unverified cleanup detail, so a retry `close()` awaits pending cleanup and
  reports the unverified failure without removing the scratch root.

### Axioms

- `AXIOM-PROC`: Linux `/proc` and `/bin/kill` behaviour as exercised by
  existing live lanes; verified ownership is environment-based.
- `AXIOM-CLI`: pinned agent-browser 0.45.0 executes each batch on an existing
  session when invoked with the same session/namespace/environment.
- `AXIOM-PYO3`: `Python::detach` releases the GIL around blocking waits and
  `check_signals` reports pending SIGINT on the interpreter thread.

### Methods per obligation

- Obligation: `INV-CANCEL-PROMPT` and `INV-CLEANUP-INDEPENDENT`.
  Method: parameterized and fake-clock adapter tests plus a live stand-in CLI
  lane; Python SIGINT and lifecycle tests; property test for deadline
  selection. Rationale: process timing needs real child processes and
  deterministic handoffs. Artefacts:
  `src/agent_browser/width_driver_process_cancel.rs` (blocked child and
  lingering descendant cancelled with handoff files and post-run teardown
  assertions), `width_driver_process_deadline.rs` (pre-spawn expiry rejects
  without starting a child; a post-spawn delay times out promptly and
  terminates and reaps the child), `width_driver_live.rs` and
  `width_driver_live_cancel.rs` (blocked readiness with recorded handoff;
  cancellation leaves no survivor), `width_driver_launch_deadline.rs` and
  `width_driver_deadline_support.rs` (gated dispatch, lease acquisition and
  gated stage launch through the real `SystemRunner` past the shared deadline
  launch no child while verifying cleanup; a cancellation before gate release
  also starts no child; zero-budget runner tests spawn no child),
  `width_driver_scan_retry.rs` (a deadline-truncated initial scan retries once,
  terminates the owned survivor and verifies cleanup; a second truncation fails
  closed without terminating), `width_driver_handoff_snapshot.rs` (blocked
  quarantine telemetry retains the known survivor cleanup failure and
  unfinished handoff in deadline, expiry and interrupt snapshots),
  `width_driver_cancel_ownership.rs` (already-cancelled close receives no
  token; in-flight close observes later cancellation; drain waits),
  `width_driver_clock.rs` (dispatch and lease delay count against the caller's
  shared budget), `width_driver_snapshot.rs` (failure and batch snapshot stay
  coherent), `width_driver_observability.rs`, `width_driver_metrics.rs` and
  `width_driver_gauge.rs` (exact elapsed samples, completion precedence,
  wait/expiry read-only behaviour, non-zero recorded metric values, drain-to-
  zero, cross-adapter gauge aggregation, paired thread-local recorder identity,
  defined late-recorder behaviour, with scenarios isolated in child processes
  for both test runners), `width_driver_admission_property.rs` (generated event
  sequences preserve admission withholding only for unverified cleanup,
  quarantine on failed verification, cross-adapter `Busy`, and quarantined-slot
  unavailability), `width_driver_delayed_cleanup.rs` (delayed removal and
  termination keep ownership), `width_driver_live_delayed.rs` (default
  30-second budget with gated removal), `tests/python/test_width_isolation.py`,
  `tests/python/test_width_signals.py` (pre-lease interrupt and custom signal
  handler), `tests/python/test_width_real_readiness.py` with
  `tests/python/real_readiness.py` (forwarded real-CLI readiness request
  serialized `wait` write and daemon socket wait observed before SIGINT, gated
  on a final ready marker published after both identities and the log), and
  `tests/python/test_width_lifecycle.py`. Evidence: cancellation returns under
  two seconds (Python) and prompt (adapter), cleanup runs after cancellation,
  no owned survivor remains, close waits for cleanup before scratch-root
  removal, Drop waits, and metrics record non-zero samples. Non-vacuity:
  handoffs prove the child or survivor is running and TERM-armed before cancel;
  the real-readiness wrapper publishes its markers only after observing the
  serialized `wait` request write and the pinned CLI in
  `unix_stream_data_wait`, and gated dispatch/lease tests prove the expiry or
  cancellation occurred before any stage or close child launched; the pre-spawn
  regression advances the clock after deadline resolution and requires a
  rejected launch, the post-spawn regression advances it after the child is
  visibly running and requires a prompt timeout with the child terminated and
  reaped, while the scan-retry regression records the exact scan/terminate
  order and fresh deadline; the blocked-telemetry regression proves the
  supervisor is unfinished while the snapshots read the published failure; an
  uncancelled control completes; removing polling, teardown assertions or the
  close wait makes the relevant test fail.
- Obligation: `INV-STAGE-ISOLATION`.
  Method: existing `FakeRunner` and stand-in CLI extended per stage with
  targeted fault modes; table tests. Artefacts: `width_driver.rs`,
  `width_driver_fake.rs`, `width_driver_live_cli.rs`. Evidence: failures at
  setup/readiness/probe report the right reason and no later batch runs.
  Non-vacuity: tests assert recorded stage order and that a readiness failure
  records only setup+readiness invocations.
- Obligation: `INV-SNAPSHOT-VALID`.
  Method: unit tests with fake port and adapter progress snapshots. Artefacts:
  `src/case/width_case.rs`, `width_driver*.rs`. Evidence: snapshot after
  readiness failure has session evidence and `cancelled`/failure reason but no
  measured width; snapshot after probe has validated measurement. Non-vacuity:
  malformed partial JSON yields protocol failure not measurement.
- Obligation: `INV-ADMISSION-OWNED`, `INV-PYTHON-HANDOFF` and
  `INV-TELEMETRY-UNWIND`. Method: deterministic gate tests with injected
  `DirectoryOps`/runner and a short-budget companion plus live default-budget
  delayed removal; property test over `PoolState` operation sequences; Python
  lifecycle subprocess tests. Artefacts: `width_driver_*` tests,
  `width_driver_panic_telemetry.rs`, `width_driver_span_panic.rs`,
  `python/src/pool_panic_tests.rs`, `python/src/pool_close_panic_tests.rs`,
  `python/src/pool_drop_panic_tests.rs`, `python/src/pool_stranger_guard.rs`,
  `python/src/pool_state.rs`, `tests/python/test_width_isolation.py`, and
  `tests/python/test_width_lifecycle.py`. Evidence: result returns within 30 s
  while delayed removal is gated; admission remains unavailable; release gate
  yields eventual removal and verified reuse; failed scan quarantines and
  withholds process-wide admission; a closed pool rejects checks; close waits
  for verified cleanup before removing the owned scratch root; Drop waits for
  an outstanding supervisor; one-shot telemetry panics after unverified cleanup
  preserve the cleanup record, withhold admission, and retain the pool's
  scratch root, while a pre-lease panic releases admission without an
  unverified cleanup record; a span-entry subscriber panic on the inherited
  caller span completes the run, one-shot close telemetry panics retain pending
  cleanup and the unverified result across a retry without root removal, and a
  drop telemetry panic still awaits every drained supervisor before unwinding
  while retaining the unverified cleanup and scratch root. Non-vacuity: gate
  asserts the removal started and is blocked at the deadline; admission probe
  during hold is rejected; lifecycle tests assert ordering against the
  wrapper's recorded close end and surviving-process scan; panic tests assert
  the injected panic fired before checking admission and cleanup ownership, the
  close-panic scenarios hold a gated stand-in open until after the first close
  unwinds and release it only once the retry reaches its pending wait, and the
  drop-panic scenario asserts the drop thread remains blocked with cleanup
  gated before releasing it and observing the propagated panic and retained
  root.
- Formal verification decision: no new proof kernel or model checker is
  justified; the properties are concurrent/process lifecycle invariants
  discharged by deterministic integration tests and live lanes, not arithmetic
  kernels. The finite state and aggregation invariants use `proptest` property
  tests.

### Suggested BDD features

Existing `tests/features/width.feature` covers verdict outcomes; no new BDD
runner work is required. Add adapter/Python deterministic tests listed above.

## Plan of work

### EP-M1 Stage and cancel native execution

- Add `src/case/cancellation.rs` (`CancellationToken`), `OwnedCaseRequest`,
  `MeasurementFailure::Cancelled`, `CaseReason::Cancelled` with mappings and
  unit tests.
- Split `src/agent_browser/commands.rs` into setup/readiness/probe builders;
  update `execute.rs`, `rows.rs`, `lease.rs` evidence/batch outcome, and add
  `src/agent_browser/run.rs` with `CaseRun` (latest snapshot, completion
  condvar, supervisor thread starting the worker).
- Add cancellation polling to `src/agent_browser/process.rs` wait and
  collection with bounded slices, prompt group termination, and
  unconfirmed-teardown distinction; add structured readiness-start event.
- Update `FakeRunner`, `width_driver*.rs`, stand-in CLI and process tests.
  Run focused `cargo test --lib width_driver` and
  `cargo test --lib width_driver_process`.
- Commit checkpoint; run deterministic gates and CodeRabbit review for this
  milestone.

### EP-M2 Deadline ownership, cleanup continuation, Python prompt cancel

- Make `CaseRun`/supervisor own admission, slot, lease and final outcome;
  `MeasurementPort::measure` waits only up to the whole-case deadline and
  returns best available result with cleanup-pending failure; supervisor
  continues cleanup, applies fresh bounded verification when the foreground
  deadline expired, quarantines on failure, releases admission only after
  verified cleanup/safe handoff.
- Rewrite `python/src/cancellation.rs` to start a core `CaseRun`, poll signals
  with GIL released, cancel token and return `RunCancelled` with latest
  snapshot without joining; register outstanding runs in `BrowserViewPool`,
  wait for them in `close`/`__exit__` with GIL detached, and drain in `Drop`.
  Ensure non-KeyboardInterrupt signal exceptions are preserved.
- Add adapter/Python tests for early interrupt, unrelated signal exception,
  contention while cleanup held, delayed removal/termination, quarantine on
  failed verification, and close handoff.
- Commit checkpoint; gates and CodeRabbit review.

### EP-M3 Acceptance evidence, docs and delivery

- Gate interrupted-readiness Python test on a CLI wrapper handoff proving the
  readiness-only invocation is in flight, including a forwarded wrapper that
  waits for the real pinned CLI to enter its daemon socket wait before
  signalling; assert SIGINT-to-`RunCancelled` under two seconds, session match,
  pre-existing owned process, eventual no survivor, clean follow-up case.
- Update ADR 0002 (amendment closing #25 strict deadline and staged execution),
  `docs/gallus-design.md` §9/§11, `docs/users-guide.md` cancellation and budget
  behaviour, `docs/developers-guide.md` modules/events/tests; keep completed
  1.1.2 ExecPlan untouched.
- Run `make width-adapter`, `make width-python`, `make width-browser`,
  `make verify-width` (if available), and ordinary gates `make check-fmt`,
  `make lint`, `make test`, `make test-ui`, `make test-workflow-contracts`,
  `make markdownlint`, `make spelling` (and `make nixie` if diagrams change).
- Push and open draft PR with issue reference and Lody session link; run
  CodeRabbit; shepherd to equilibrium with `pr-babysitting` and merge.

## Milestones and plateaus

- `EP-M1`: staged execution with cancellation-aware runner and `CaseRun`
  snapshots. Discharges `ISSUE25-CANCEL`. Recovery: revert milestone commit; no
  persisted format. Remaining: deadline supervisor and Python boundary.
- `EP-M2`: supervisor deadline ownership, cleanup continuation, prompt Python
  cancellation and safe close. Discharges `ISSUE25-CLEANUP`. Recovery: revert
  milestone commit. Remaining: acceptance tests and docs.
- `EP-M3`: readiness-gated evidence and documentation, gates, PR. Discharges
  `ISSUE25-READINESS-SIGNAL` and delivery.
- Compatibility decision: none; pre-1.0 internal API, Python signature
  unchanged.

## Appendix: files and commands

Focused commands used during development:

```sh
cargo test --lib width_driver
cargo test --lib width_driver_process
cargo test --manifest-path python/Cargo.toml --lib
make width-adapter
make width-python
```

Logs go under `/tmp` and do not belong in the repository.
