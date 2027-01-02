# Gallus user guide

Gallus checks responsive layout contracts against a real Chromium page from
Python. This version delivers the first width slice of roadmap task 1.1.2: one
Galen-compatible width contract, one scenario, one viewport, and one actionable
result. Callers upgrading from v0.1.0 should read the
[migration guide](v0-2-0-migration-guide.md) for the prompt-cancellation and
cleanup-verification changes.

## Supported Rust version

A project that depends on the `gallus` library needs Rust 1.91 or newer, as
`rust-version` in `Cargo.toml` declares. Building this repository itself uses
the toolchain that `rust-toolchain.toml` pins.

## Supported subset

The `galen-core-v1` profile admits:

- one `@objects` declaration for one CSS id selector, such as
  `checkout css #checkout` or `checkout css #-checkout`; the admitted subset is
  one unescaped identifier starting with an ASCII letter or `_`, or a `-`
  followed by an ASCII letter, `_`, or another `-`, with later characters
  limited to ASCII letters, digits, `_`, and `-`;
- one named section and one object block;
- one `width` assertion written as `width L to U px` or `width L px`;
- inclusive whole-pixel bounds in `0..=2,147,483,647`;
- exact (singleton) and between ranges;
- a fresh Chromium session per check with a requested layout width, height, and
  device pixel ratio (DPR).

The profile rejects, before any browser starts:

- `height`, `visible`, comparison (`>`, `>=`, `<`, `<=`), approximate (`~`),
  percentage, and fractional forms;
- reversed bounds, bounds above 2,147,483,647, and malformed integers;
- nested sections, several object declarations, several object blocks, several
  assertions, and unknown objects;
- escaped CSS identifiers (such as `#\31`), compound selectors, and any other
  selector form outside the admitted unescaped id subset;
- malformed indentation, tabs, trailing input, and unknown predicates.

A rejected form carries a source line and byte span. The conformance corpus
records the forms Galen accepts but this profile does not, such as reversed
bounds and duplicate declarations.

## Prerequisites

To use an installed build:

- Python 3.14 or later for the development lanes. The extension uses the
  stable ABI and supports Python 3.12 or later at runtime.
- `agent-browser` 0.45.0 and a Chromium build it can drive. The repository pins
  Chrome for Testing 159.0.8154.6 and its matching driver for the development
  lanes.
- No Java runtime. Java and Maven are development-only dependencies of the
  Galen oracle.

Building from source also requires the Rust toolchain pinned by
`rust-toolchain.toml` and maturin 1.16.0. The extension is built from
`python/Cargo.toml`; the core library is `gallus`.

## Build and install from source

From the repository root:

```sh
make width-extension
```

The target creates `target/python-venv` with Python 3.14, installs maturin
1.16.0, pytest 9.2.0 and Cyclopts, and builds the extension into the local
virtual environment. Nothing is installed globally and nothing in this build
uses Java or the Galen oracle. To use a different environment, run:

```sh
uv venv --python 3.14 target/python-venv
uv pip install --python target/python-venv/bin/python \
  -r python/requirements-dev.txt
CARGO_TARGET_DIR="$PWD/target/python" \
  VIRTUAL_ENV="$PWD/target/python-venv" \
  target/python-venv/bin/maturin develop --manifest-path python/Cargo.toml
```

## Check one page

The fixture server is the caller's responsibility; constructing `Scenario` does
not start one. The following example assumes a page at the given URL that
exposes `[data-test-ready]` and a displayed `#checkout` element.

```python
from gallus import BrowserViewPool, Contract, Scenario, Viewport

source = """@objects
    checkout css #checkout

= Checkout =
    checkout:
        width 240 to 720 px
"""

contract = Contract.from_galen(source, profile="galen-core-v1")
scenario = Scenario(
    url="http://127.0.0.1:8000/checkout",
    ready_selector="[data-test-ready]",
    fixture_id="checkout-empty-v1",
    app_revision="demo-v1",
)

with BrowserViewPool(engine="chromium", workers=1) as pool:
    result = pool.check(
        scenario=scenario,
        contract=contract,
        viewport=Viewport(width=1280, height=800, dpr=1.0),
    )
    result.assert_passed()
```

The default `agent-browser` executable is resolved from `PATH`. Pass
`executable_path=` to `BrowserViewPool` to select a different installation, and
`chrome_path=` to select a browser binary explicitly. `scratch_root=` selects
where owned per-case directories are created; relative values are resolved
against the working directory when the pool is constructed, and the working
directory is consulted only when a supplied path is relative. Omitting
`scratch_root=` defaults to a directory under the system temporary directory.

## Results

`CaseResult` carries:

- `status`: `passed`, `failed`, `inconclusive`, or `error`;
- `fixture_id`, `app_revision`, and `url`;
- `requested_viewport` and `observed_viewport`;
- `rule_span` and `rule_line`;
- `object` and `selector`;
- `expected`: the inclusive lower and upper bounds;
- `measured_pixels` and `raw_width`;
- `observed_rect`, `selection_count`, `present`, and `displayed`;
- `reason`, `distance`, and `detail`;
- `subordinate`: retained reasons when more than one applies;
- `evidence`: the owned session, namespace, generation, and batch outcome
  (`completed`, `failed`, or `unobserved`);
- `storage_sentinel`: the observed sentinel value, when one was read.

`assert_passed()` returns only when every required predicate passed on valid
evidence. Otherwise it raises one of the result exceptions:

| Exception           | Raised when                                        |
| ------------------- | -------------------------------------------------- |
| `LayoutViolation`   | A valid measurement establishes a violation.       |
| `InconclusiveCheck` | Required evidence or a capability is unavailable.  |
| `RunError`          | Readiness, transport, protocol, or cleanup failed. |

Table 1: Exceptions raised by `assert_passed()` for a completed check.

These exceptions carry the result in their `result` attribute.

`BrowserViewPool.check()` itself raises `RunCancelled`, a `KeyboardInterrupt`
subclass carrying a partial result in `report`, when a pending interrupt stops
the check. The interrupt cancels the in-flight native case: the readiness wait
or probe process group is terminated promptly, and `check()` raises
`RunCancelled` within a second or two with a partial `CaseResult` naming the
owned session, or with no `report` attribute when the interrupt arrived before
a session was leased; use `getattr(error, "report", None)` rather than assuming
`None`. If cleanup evidence was published before a stalled telemetry callback,
the partial report retains that known cleanup failure alongside the unfinished
ownership handoff. A signal handler that raises an exception other than
`KeyboardInterrupt` keeps its own exception type and message, with the partial
report attached when one is available. Cleanup continues in the native
supervisor after `RunCancelled` is raised, and `BrowserViewPool.close()` (or
leaving the `with` block) waits for that verified cleanup before removing an
owned scratch root. If an outstanding case's cleanup cannot be verified,
`close()` retains the scratch root and raises `RunError`; repeated `close()`
calls keep reporting the unverified cleanup without removing the root. Dropping
a pool with an outstanding run waits for the supervisor's cleanup even when
telemetry panics during the drain, but does not remove an owned scratch root;
close the pool or leave its scope for root removal. A closed pool rejects
further `check()` calls with `RunError`. A follow-up case is admitted only
after verified-clean completion; failed verification quarantines the adapter
and rejects further checks, and withholds process-wide browser admission so
other pools in the same process report a busy rejection until the process ends.
A close, removal, or termination failure whose survivor rescan is clean remains
ownership-verified: the owning adapter still reports quarantine, but another
pool is not blocked by the process-wide gate. An unexpected internal panic
after a lease is acquired but before cleanup ownership is verified follows the
fail-closed rule: the adapter is quarantined, process-wide admission stays
withheld, and `close()` retains the scratch root and reports the cleanup
failure rather than removing it. A panic before lease acquisition releases
admission without a cleanup failure. Once a clean survivor rescan has verified
ownership, a later panic in telemetry preserves that verified outcome and does
not withhold process-wide admission for other pools; adapter quarantine still
reflects any recorded cleanup failure.

A whole-case budget of 30 seconds (5 seconds reserved for cleanup) bounds how
long `check()` waits for an ordinary result; the budget starts before dispatch
and registration, and the native supervisor shares that original start instant
rather than restarting its budget. Dispatch or lease acquisition that completes
after the budget expires is rejected with a dispatch-phase timeout without
starting a measurement stage, and a stage launch whose runner observes the
deadline or a cancellation after command construction is rejected without
spawning a child (scheduling and the OS spawn are not atomic, so the check is
made immediately before spawning); a lease already acquired still gets verified
survivor cleanup and directory removal without launching a close process. If
the budget expires during an active case, the returned result reports pending
cleanup while the supervisor keeps ownership; an interrupted or overdue cleanup
that later fails quarantines the adapter and blocks reuse. Recursive directory
removal and synchronous termination commands still have no interruptible form,
so a cleanup already started can finish after the deadline.

Compilation and configuration fail before a result exists:

| Exception            | Raised when                                                                       |
| -------------------- | --------------------------------------------------------------------------------- |
| `UnsupportedFeature` | A recognized Galen form is outside the profile, or a pool setting is unsupported. |
| `InvalidContract`    | The source is not in the admitted grammar.                                        |
| `ConfigurationError` | A scenario, viewport, or pool setting is invalid.                                 |

Table 2: Exceptions raised before a check produces a result.

Contract exceptions carry `line` and `span`.

## Interpret a failure

A failed width result names the violated endpoint and the positive distance.
For example, a 721-pixel element against `width 240 to 720 px` reports
`reason="above_upper"`, `distance=1`, `measured_pixels=721`, and an expected
range of 240 to 720. The `rule_line` identifies the assertion in the original
source.

An absent element and a hidden element are measured failures with the `absent`
and `not_visible` reasons; they are not infrastructure errors. A viewport or
DPR that differs from the request, unstable geometry, a fractional width, or an
ambiguous selector is inconclusive. A missing readiness marker, a failed
transport, a malformed backend response, or a failed cleanup is an error.

A case reuses no browser state. Ownership is established when the case starts
and verified after it closes: agent-browser's daemon detaches into its own
session, so cleanup proves a process belongs to the case from the lease-scoped
environment it inherited rather than from its process group or a session name
in its arguments. A process that merely mentions the session is left alone and
blocks reuse, because a label is not authority to terminate. This is why a
cleanup error means the slot is quarantined rather than silently reused.

## Development lanes

The repository exposes host-only targets for the reproducible evidence:

- `make width-tools` provisions the pinned Chrome for Testing browser and
  driver.
- `make width-agent-browser` provisions the pinned agent-browser CLI under
  `target/`.
- `make width-reference` drives the independent Selenium/Galen reader.
- `make width-browser` drives the production adapter through fresh cases,
  storage isolation, a missing marker, and the session-reuse negative control.
- `make verify-width` runs the Verus kernel proof.
- `make width-python` builds the extension and runs the Python tests.
- `make width-correspondence` compares the Python and Selenium readings for the
  same served bytes and browser build.

These targets are development and acceptance lanes; ordinary `make test`,
`make lint`, `make check-fmt`, and `make typecheck` never require Java, a
browser, Verus, or a Python interpreter.

## Project automation

The generated CI, coverage, Dependabot, delayed-comment, and scheduled mutation
workflows are described in the [developer guide](developers-guide.md). The
documentation index is [contents](contents.md).
