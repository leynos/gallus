# 1.1.2. Check a real page's width from Python

Status: COMPLETE 2026-12-20. M0–M4 are delivered, roadmap task 1.1.2 is ticked,
and all review rounds through the seventh are repaired: the
`make width-adapter` lane proves ownership, quarantine and the best-effort
30-second whole-case bound through the adapter (see the accepted residual
below), the correspondence lane asserts cross-path process distinctness, and
the current-head completeness assessment found no concrete implementation
defect beyond the code-line budget overrun. The owner authorized budget
exceptions on 2026-12-14 and 2026-12-20 that raised the code-line ceiling from
8,000 to 16,000 and then 20,000, lifting the original 8,000-line BLOCKED
status. Owner-accepted residuals, the CodeScene corpus exclusion and the
cooperative-cancellation follow-up (issue #25) are recorded in Blockers.

## Purpose / big picture

A developer should be able to run one Python check on a controlled page, see a
720 CSS pixel box pass and locate a 721 pixel violation in the source. The same
call must report what the browser measured and what Galen expected. This is the
first step towards finding responsive layout regressions.

## Constraints

Only this plan changes during planning. Leave both roadmap boxes alone. Before
implementation, obtain explicit approval of this plan and establish 1.1.1
acceptance as described below. Keep Java in development tooling, browser
effects outside the pure core and one fresh Chromium case per check. No ambient
imports, script inputs, shared profiles or implicit retries.

Limit admission to one named CSS ID, one named section and one absolute
inclusive integer width range. The example in design §3 also uses `visible`.
Omit that line. Leave height and `visible` to 1.2.1, the full outcome and
lifecycle matrix to 1.2.2, distribution and published walkthrough to
1.3.1–1.3.2. Defer imports, tags, expansion, decimal and approximate ranges,
general selectors, transforms, frames, occlusion, other engines, warm reuse,
parallel scheduling, breakpoint search, overlap, content generation, shrinking
and replay. No claim about all viewports or closure of the whole first slice.

## Context and orientation

Baseline `origin/main` at `a162df5e4c15541a0864eaddea4250f275cc06ee`. Start at
[contents](../contents.md) and [layout](../repository-layout.md). The
[roadmap](../roadmap.md) still describes an empty scaffold and shows 1.1.1 open.
[PR 12](https://github.com/leynos/gallus/pull/12) merged the harness. Reuse
it. The [previous plan][previous] records 65 cases, 59 comparable, and a live
run. These figures describe historical evidence only.
[ADR 0001](../adrs/adr-0001-galen-oracle-harness.md) remains proposed.

The owner must confirm the CodeScene project exclusion
`tests/conformance/corpus/**` and supply the first post-landing analysis
showing no such files, keeping CodeRabbit coverage. Obtain the owner's
disposition of the prior code and file overruns and missing milestone red/green
records. Check for intervening closure evidence first. If still open, record
acceptance or required remediation in the 1.1.1 workstream. Wait for that
prerequisite before M0. Do not repeat or silently waive it. Only the owner can
accept decision records or change the approved scope.

The Rust entry is `src/lib.rs`. The integration harness in `tests/conformance/`
owns recorded and live oracle adapters, classification and prediction-backed
candidates. Its [corpus guide][corpus] separates authored predictions from
sealed answers. The test-only model cannot stand in for production. The Java
runner under `tools/galen-oracle/` answers questions about supplied
observations. A real WebDriver reading is a new requirement. Keep the existing
wire format out of product types.

[previous]: 1-1-1-galen-core-v1-oracle-harness-and-corpus.md
[corpus]: ../../tests/conformance/corpus/galen-core-v1/README.md

## Conformance basis

Use the drafts at the baseline above.
[Terms of reference](../terms-of-reference.md) and
[technical design](../gallus-design.md) are v0.1 dated 2026-12-06.
[Domain context](../context.md) defines a case and the observation boundary. No
accepted ADR supersedes these drafts. Trace roadmap 1.1.2 as follows.

- G1, R1, S1 and S5 → design §§3–6 → M1 compilation and M4 Python result.
- G3, R3, S3 → §§5–7 and 12.1 → M0 reference, M1 syntax (V1),
  M2 normalized meaning (V2), M3–M4 browser correspondence (V3).
- G5, R5, S5 → §§9–11 → M3 isolation and M4 failure evidence. These give
  partial evidence for GAP1 within the admitted width subset.

Use `rust-router`, `codegraph-mcp`, `hexagonal-architecture` and `execplans`.
Use `firecrawl-mcp` to recheck external pins. Follow
[complexity guidance](../complexity-antipatterns-and-refactoring-strategies.md)
for small orchestration steps,
[fixtures](../rust-testing-with-rstest-fixtures.md) for shared setup and
[doctests](../rust-doctest-dry-guide.md) for executable examples. Follow
[documentation style](../documentation-style-guide.md).

## Verification plan

### Abstract model and provisional proof obligations

A source denotes exactly one object, selector, section and width predicate.
Each span is a half-open byte interval in the original UTF-8 source. Parsing
must consume the whole source. A valid observation identifies that object in
the requested case and measurement epoch, present and displayed with a finite
integral CSS border-box width. Absent and hidden objects have distinct Galen
failure reasons. Neither supplies a zero measurement. Unavailable or invalid
evidence cannot witness success.

For natural numbers L, U and m in 0 through 2,147,483,647 with L ≤ U, the
acceptable set is the closed integer interval [L, U]. Success means membership.
An outside witness records the violated endpoint and positive distance. Propose
checked non-negative signed 32-bit values mapping to mathematical integers,
with both precision fields zero. Under design §12.1.1, scaling by one leaves
these exactly representable binary64 values unchanged and truncation fits a
Java integer. Confirm the domain against Galen in M0 before relying on this
argument. Keep raw browser values. Exclude fractional widths from compatibility
evaluation without rounding. Reject reversed bounds before execution even if
Galen parses them, recording the profile distinction. Stop if Galen contradicts
an admitted case.

The provisional lemmas are that below, inside and above partition this domain,
that the classifier returns the correct witness without overflow, and that
replacing inclusive upper comparison with exclusive changes the answer exactly
at U, including L = U. No unchecked construction may enter the classifier. Keep
observation validity separate from arithmetic. General truncation and
approximate-range lemmas await broader admission.

Use Verus for the production classifier over every admitted triple. Require a
refinement from executable branch results and witness distances to the
independent set specification. Verify the same function Cargo runs, with a
checked boundary enforcing its premises. Reject a duplicated proof model,
vacuous premises, `assume`, `admit`, external bodies and trusted shortcuts.
Defer solver mechanics until the verification conditions exist. No proof of
Galen, floating browser layout, parsing, formatting, subprocesses or Python
bindings is implied. Test these boundaries against their real interfaces. Use
`proptest` for conversion and composition. Kani adds little to this small
proved kernel and cannot establish external browser behaviour.

## Plan of work and acceptance

All paths and commands for new tests, proof and host targets below are
proposals. Work from the repository root. Start each milestone with the
ordinary gates below on the preceding state. Add a failing test first, record
the expected failure, implement the smallest change, rerun it and refactor
under green tests. Missing tools and empty filters never count as red or green.
At each checkpoint inspect the whole diff, reconcile the trace above, update
this plan with evidence and run all ordinary gates again before an atomic
commit. Keep each checkpoint usable on its own.

### M0. Establish the width reference and host feasibility (V1–V3)

Run `make oracle-build` then `make oracle-verify` with JDK 21, Maven 3.9 and
first-use Maven Central access. Require the pinned dependency checks and zero
drift. Reuse Galen 2.4.4 at the design §7 pin and the sealed
`dim-width-range-720` family. Keep the existing mutant and quirk controls. The
page example with `visible` cannot establish width-only admission.

Use this exact source, including the final newline, for both readers.

```plaintext
@objects
    checkout css #checkout

= Checkout =
    checkout:
        width 240 to 720 px
```

Add missing questions under `tests/conformance/corpus/galen-core-v1/cases/`
with unique IDs, origin, licence, predictions and matching section filter. Ask
for the page structure, malformed indentation and trailing input, singleton
ranges, zero and maximum bounds, reversed bounds, overflow and non-integral
syntax. Separate Galen rejection from accepted out-of-scope syntax. Require at
least one confirmed whole-page rejection before M1. If both mutations parse,
add an invalid spec and confirm the rejection. Confirm shared integer
measurements at both endpoints and adjacent values, including the maximum with
a zero origin. Inspect the normalized answers. Use `make oracle-record` only
for intentional additions, review the seal and every change, then rerun
`make test` and `make oracle-verify`. Require the new IDs in the report. Never
edit expected answers by hand.

Create `tests/fixtures/width/` with static control and seeded HTML served on
ephemeral loopback HTTP ports. Use identical markup with a ready marker and a
single displayed `#checkout`, margin and origin zero, height 100, no animation,
external assets or transforms. Set border-box sizing and a non-zero border.
Vary only the declared width. Keep a digest per variant. Add a separate
test-only real WebDriver path under `tools/galen-oracle/`. Reuse configuration
and pin checks, preserving the sealed mock-page lane. Run Galen's page reader
and validation on the actual Selenium page, recording its selected object,
displayed state, rectangle and structured verdict. Do not derive these from CSS
literals or Gallus output.

Introduce `make width-reference` to serve both pages, drive local Chromium
through matching ChromeDriver and stop all owned resources even on failure.
Require independent 720/pass and 721/fail at inner 1280 × 800 and device pixel
ratio (DPR) 1. Capture exact browser, driver, fonts, OS, Java and fixture
identities. A missing driver or failed navigation must fail the target with no
verdict. Check `agent-browser --version` against 0.45.0, `verus --version` and
`python3 --version` on the intended Linux host. Record compatible pins and
provisioning in the developers' guide. Stop on incompatible Selenium, browser
or proof tooling. This checkpoint establishes reference data only.

### M1. Compile the admitted source (R1, V1)

Enforce 64 KiB before tokenization. Test UTF-8 at exactly the byte cap and one
byte over, distinguishing lexical errors from oversized input. Add
`src/contract/` through `src/lib.rs`. Use Logos tokens, explicit indentation
transitions and Chumsky full-input parsing. Keep the selector as a lexical
island so the hash survives. Bind the object once and lower only a complete
tree into typed intermediate representation (IR) with source identity, object,
section, selector, width axis, CSS units, ordered bounds, precision, inclusion
flags and rule span. Preserve original bytes across line endings. Reject
unknown names, duplicates, partial recovery, empty selection, overflow and
malformed indentation with a located error. Recognized unsupported forms raise
`UnsupportedFeature` before allocation.

In `tests/conformance/` add a production candidate for eligible page cases.
Independently compare accepted structure and rejection classes with recorded
answers. List eligible and excluded IDs with reasons. Require non-empty
coverage of both acceptance and rejection. Keep the broader historical model
for excluded cases and negative controls. Never read predictions in the
product. Use `cargo test --lib width_parse` and `make test`. Require `rstest`
rows for the source above, alternate names and bounds, CRLF, multibyte error
offsets, trailing garbage, bad references and unsupported `visible`. Assert
slicing the original bytes returns the exact rule. A parser ignoring the suffix
must fail. This checkpoint needs no browser.

### M2. Decide width from valid evidence (R3, V2)

Add the pure classifier in `src/width.rs` and a typed observation boundary.
Route admitted validation queries through the production evaluator in the
harness. Preserve the independent reference, excluding unrelated variants
explicitly. Compare normalized structures and reasons before rendering. Use
`cargo test --lib width_eval`, `make test` and `make oracle-verify`. Require
239, 240, 720 and 721 to yield below by one, inside, inside and above by one.
Cover singleton, zero, maximum, missing and hidden cases. Generate ordered
endpoints directly and deliberately sample inside, below, above and equality.
Record class counts, seeds and shrunk failures. Compare with a wider integer
reference. Exercise non-finite, fractional and out-of-range conversions
separately. Test the actual constructor at every precondition boundary. Reject
wrong-axis and exclusive mutants.

Add a host-only `make verify-width` invoking
`verus --crate-type lib src/width.rs` with the selected matching libraries and
flags documented. Keep this kernel standalone and share its executable body
with ordinary Rust, using compatible proof annotations. Require nonzero
verified obligations, zero errors and an inspected dependency list. Test that
changing the production endpoint comparison locally breaks both proof and the
720 check. Separately corrupt only the distance and require proof and witness
assertions to fail. Restore and rerun both. A disconnected copy or a skipped
module blocks M3. No solver is required at runtime.

### M3. Measure one fresh case (R1, R5, V3)

Keep case orchestration in `src/case.rs`. A narrow core-owned measurement port
consumes a validated request and returns typed evidence or a classified
failure. Inject a fake for orchestration tests. Implement the process adapter in
`src/agent_browser/`. Only the composition root selects the executable,
environment and adapter. Use injected environment access and capability paths.
Keep JSON, process handles, Python and Java out of the domain.

Use the [pinned commands][commands] via argument vectors and
`batch --json --bail` with arrays of arguments on standard input. Check every
expected response, order, success flag and exit status. A failed prefix has
effects. Never interpolate caller text into executable scripts. Use a fixed
script with validated data. Give each check an exclusive new session, profile
and owned process tree. Disable inherited restore, profile and shared browser
attachment. Set viewport and scale before navigation. Wait for the marker and
stable geometry across two frames. In one read-only pass check unique
selection, presence, displayed assumptions, viewport, DPR, desktop mode, zero
scroll and border-box rectangle. Reject mismatched epochs and unsupported
geometry. Preserve raw subpixels and case identity.

[commands]: https://github.com/vercel-labs/agent-browser/blob/f5457eab66a1f086deb6a0052bad0df7003a9b96/docs/content/docs/commands.mdx

Propose one active case shared across pools in the process, no queue, immediate
busy rejection and no retries. Serialize live test processes. Limit source and
each input or output stream to 64 KiB, retained evidence to 256 KiB and elapsed
time to 30 seconds including five reserved for cleanup. Drain both streams
concurrently within caps. On ambiguity quarantine the lease, close or terminate
only its owned tree, reap and remove its profile. Fence late completions by
generation. Report cleanup failure and block reuse. Context exit is bounded,
drop is best effort. Preserve a confirmed violation on later failure. Exercise
interruption during readiness.

Run `cargo test --lib width_driver` with fake partial, malformed, oversized,
late and non-zero responses, missing marker, concurrent calls, crash and
teardown failure. Add `make width-browser` to run the real Rust adapter on the
M0 pages. Require 720 then 721 then 720, distinct sessions and no surviving
owned processes. In a separate same-origin isolation test write a storage
sentinel and verify absence on the next fresh case. An intentionally reused
profile must expose it. Verify a missing marker times out within budget and a
wrong DPR cannot pass. Python remains unwired.

### M4. Exercise the Python call and compare live results (R1, R3, R5)

Expose owned immutable inputs and bounded results through PyO3. Put binding
code in `src/python/` or a thin workspace extension if required to isolate
linking. Decide that boundary at M0 and document it. Detach during long native
work, avoid callbacks, and map typed failures at the boundary. Build from
source in a dedicated local virtual environment under `target/` using a pinned
maturin development build. Keep the executable test in
`tests/python/test_width.py`. Use the M0 source as `source`.

```python
from gallus import BrowserViewPool, Contract, Scenario, Viewport

contract = Contract.from_galen(source, profile="galen-core-v1")

def check(pool, url, variant):
    scenario = Scenario(url=url, ready_selector="[data-test-ready]",
                        fixture_id=variant, app_revision="width-v1")
    return pool.check(scenario=scenario, contract=contract,
                      viewport=Viewport(width=1280, height=800, dpr=1.0))

with BrowserViewPool(engine="chromium", workers=1) as pool:
    control = check(pool, control_url, "control")
    seeded = check(pool, seeded_url, "seeded")
    control.assert_passed()
```

Add `make width-python` to rebuild the local extension, start the fixtures and
run the Python tests without Java. Require `CaseResult` to carry status, case
and fixture identity, requested and observed viewport, rule span, object,
selector, expected inclusive range, measured CSS pixels, reason and evidence
reference. Assert control passes and seeded fails at line 6 with 721 against
240–720 and a one-pixel excess. Assert `seeded.assert_passed()` raises
`LayoutViolation` carrying that evidence. Repeat the control. Test unsupported
features and invalid configuration before browser start. Require unavailable
measurement to raise `InconclusiveCheck` on assertion and transport failure to
raise `RunError`. Preserve subordinate evidence with error taking precedence
over inconclusive, failed and passed in order. Interrupt a child Python test
during confirmed readiness waiting. Require bounded cleanup, no surviving owned
processes and `RunCancelled` carrying a partial report as in design §11.1.

Add `make width-correspondence` to run both fresh paths serially against the
same served bytes, settings and browser build. Capture the actual Python
`CaseResult`. Require a fresh run ID and one row per path per variant. Match
source and fixture hashes but require distinct sessions and processes. Compare
selection, readiness, presence, displayed state, geometry and verdict as
separate assertions for each variant. Keep comparison inside the harness.
Require a deliberately perturbed Gallus reading of 722 for the seeded page to
fail geometry comparison even though both verdicts still fail. Reject stale
records, missing rows, harness errors and skipped live runs.

Use `rstest-bdd` in `tests/features/width.feature` with Rust bindings for a
valid control, an excessive width and a driver failure using injected
observations. Pair `googletest` matchers with `rstest` fixtures and
`pretty_assertions` for structured diffs. Use focused `insta` snapshots for
stable diagnostic variants alongside semantic checks. Normalize ports, paths,
IDs and timing only. Review each diff before acceptance. The real Python
workflow remains mandatory even if all fake scenarios pass.

## Interfaces and dependencies

Extend `Candidate` in `tests/conformance/candidate.rs` by implementing it for
the product adapter. Keep `Oracle` in `tests/conformance/answer.rs`
independent. Keep expected-file parsing and classification inside this harness.
Reuse its live verification without copying serialization into the domain.
Before adding any shared interface, check existing modules and approved
dependencies for equivalents and document callers and composition. Use caret
requirements in `Cargo.toml`, test-only dependencies for tests and reviewed
lock changes. Preserve ordinary test linking and Java-free checks. Introduce
only the named parser, binding, proof, protocol and test tools required by
these milestones. Escalate new runtime dependencies.

Update [design](../gallus-design.md) at each boundary, including the numeric
domain, proof linkage, ports, adapter protocol and isolation. Propose a linked
ADR for durable profile, process ownership and host decisions under
`docs/adrs/` following the style guide. Index it in `docs/contents.md`. Keep it
proposed pending owner acceptance. Update the
[developers' guide](../developers-guide.md) with reuse limits, test lanes,
toolchain pins, inherited flags, backend and linker differences and recovery.
Update the [users' guide](../users-guide.md) with the working source-build
example, prerequisites, supported subset and failure interpretation.
Synchronize maintained copies and layout references. Only after accepted
evidence and final gates may the implementer tick 1.1.2 and record closure.

## Concrete steps, validation and evidence

Run this Bash sequence at each milestone. Stage only reviewed paths before
Git-aware checks. Repeat after any formatting or evidence edits. Use unique
logs outside the checkout. Record the base, candidate, staged tree, commands,
tool versions, expected and actual exit codes, failed assertions and final
summaries. Preserve the same evidence for focused and host commands via
`record_gate make width-reference`, for example.

```bash
set -euo pipefail
logs=$(mktemp -d /tmp/gallus-width.XXXXXXXX)
record_gate() {
    local log
    log=$(mktemp "$logs/gate.XXXXXXXX")
    printf '%s ' "$@" | tee "$log"
    printf '\n' | tee -a "$log"
    local status=0
    "$@" 2>&1 | tee -a "$log" || status=$?
    printf 'exit %d\n' "$status" | tee -a "$log"
    return "$status"
}
for gate in fmt check-fmt lint test typecheck test-ui test-workflow-contracts markdownlint nixie spelling
do
    record_gate make "$gate"
done
git diff --cached --check
git write-tree
```

Require zero exits. Formatting covers Rust and Markdown. Lint covers YAML,
actions, shell, Rustdoc, Clippy and Whitaker. Tests use Nextest or Cargo plus
doctests. Typecheck runs Cargo check on all targets and features, with no
Python typing guarantee. UI covers compile contracts or reports none. Workflow
contracts run CV-005. Check Markdown, diagrams and spelling. For deliberate
failures use an explicit `if record_gate ...` branch to reject unexpected
success and inspect the captured failure before continuing.

Run host lanes separately, cumulatively from their introduction on each
candidate. Require M0 oracle and browser evidence, M2 proof, M3 adapter and M4
Python and paired results on the final tree. No hosted pass replaces these. A
provisioned implementer can run them. If only the owner has that host, run the
exact milestone commands there and attach logs with matching tree IDs and
expected results. Keep secrets and raw page data out of logs.

## Tolerances (exception triggers)

The previous plan's 2,700 net code lines became roughly 6,300 Rust and 730 Java
lines plus automation. Tests and module splits pushed 55 files to 56. Those
exceptions were recorded without automatic increases. The new slice reuses the
harness but adds a compiler, proof, two browser paths and Python. Budget 2,000
lines for parsing and evaluation, 2,500 for adapters, 2,500 for integration and
tests and 1,000 contingency. Stop above 8,000 code lines (raised to 16,000 and
then 20,000 by the authorized budget exceptions below). Allow 600 configuration
lines plus 1,400 for lock resolution, 500 documentation lines plus 200 for
decision records, and 600 fixture lines plus 600 for sealed data. These are
independent proposed ceilings.

### Budget exception (authorized 2026-12-14)

The owner authorized raising the code-line ceiling from 8,000 to **16,000**
with no other budget or scope change. The ceiling applies to code as defined
below (tests, proof, scripts, Makefile, production sources and the
development-only Java probe); the configuration, documentation, fixture and
sealed-data ceilings are unchanged.

Measured with
`git diff --cached --numstat 14698894da8ba462363d13ee6b3634699a9f2297` on the
complete candidate, excluding the ExecPlan:

| Category                    | Additions  | Deletions | Net        |
| --------------------------- | ---------: | --------: | ---------: |
| Parsing and evaluation      | 3,669      | 5         | 3,664      |
| Browser and Python adapters | 4,090      | 0         | 4,090      |
| Integration, tests, scripts | 3,463      | 1         | 3,462      |
| Java reference probe        | 584        | 1         | 583        |
| **Code total**              | **11,806** | **7**     | **11,799** |
| Configuration (incl. locks) | 1,340      | 17        | 1,323      |
| Documentation               | 618        | 276       | 342        |
| Fixtures, snapshots, sealed | 947        | 29        | 918        |
| ExecPlan (excluded)         | 673        | 0         | 673        |

Table 1: Code-line budget spend against the authorized 16,000-line ceiling.

At that measurement, the code total was 74% of the 16,000 ceiling, leaving
4,201 lines of headroom for review repairs; later repairs exceeded that
headroom and the owner authorized the further exception below. The previous
plan's experience, where a 2,700-line estimate became roughly 6,300 Rust and
730 Java lines, was a similar multi-path underestimate; a 2× margin over that
estimate is more realistic than the original 8,000.

How the 2026-12-14 code budget was spent:

- **Parsing and evaluation (3,664).** A Logos/Chumsky compiler over the
  admitted Galen surface with located errors (`src/contract/`, 1,847 lines
  including the 48-line `props.rs` property suite), the width kernel
  (`src/width.rs`, 300), the case algebra and precedence (`src/case/`, 1,520)
  and the crate root (7). These are the slice's three distinct behaviours:
  compile, classify, evaluate.
- **Adapters (4,090).** The agent-browser process adapter (`src/agent_browser/`,
  3,348, of which 1,407 lines are adapter tests) and the PyO3 extension
  (`python/src/`, 742). The adapter owns process control, leases, protocol,
  cleanup, quarantine and bounded telemetry; each is a documented seam
  (`ProcessRunner`, `ProcessTable`, `DirectoryOps`).
- **Integration, tests, scripts (3,462).** The conformance and live lanes
  (`tests/`, 3,368), the Verus obligations (53), the three development scripts
  (813) and the Makefile targets (136). These are the acceptance evidence the
  plan requires: recorded oracle, live Selenium, live browser, Python,
  correspondence and proof lanes.
- **Java probe (583).** The development-only Selenium/Galen adapter. The
  existing orchestrator, normalizer and validator were reused; only the
  real-page request, probe and main were added (583 of 1,300+ Java lines).

Reduction of duplication, not-invented-here (NIH) and unnecessary code during
the initial implementation:

- **Shared helpers replaced near-duplicate blocks.** `exactly_one` in
  `src/contract/lower.rs` replaced three structurally identical single-item
  checks; `validate_exit`/`require_complete_success` in
  `src/agent_browser/protocol.rs` hold one exit-status policy; the
  `CleanupEvent` value merges two event helpers; `as_json`/`batch_input` and
  `termination.rs` each have one owner used from two call sites.
- **Parameterized tables replaced duplicated tests.** The three
  viewport-mismatch tests, three cleanup-precedence tests, three survivor
  cleanup tests and the duplicated width-classification tests became `rstest`
  tables. Commits `8804425` and `69d968e` deleted more lines than they added in
  those files (27 added / 69 deleted and 29 added / 26 deleted).
- **The proof and tests reuse production code.** `scripts/render_width_proof.py`
  copies the production bodies verbatim instead of restating them; the live and
  correspondence lanes reuse the production adapter rather than re-implementing
  a browser path; the correspondence lane runs the fixture server in-process
  instead of spawning a second server.
- **Established crates instead of hand-rolled code.** The parser uses Logos
  and Chumsky, errors use `thiserror`, files use `cap-std`, subprocess bounds
  use `wait-timeout`, JSON uses `serde_json`, telemetry uses `tracing` and
  `metrics`, and waits use the standard library. No parser, JSON codec, error
  enum macro or metrics registry was written by hand.
- **Removed speculative and duplicated code during review.** The CodeScene
  refactor commit (`e998c91`) and follow-ups reduced complexity without adding
  behaviour; `9772b59` replaced short-circuiting cleanup with one explicit
  eager composition; `49d74ad` and `517a871` collapsed duplicate event code. The
  `Drop` path no longer duplicates removal; it reports a retained root and
  leaves removal to `__exit__`/`close`.

### Budget exception (authorized 2026-12-20)

The owner authorized raising the code-line ceiling from **16,000 to 20,000** on
2026-12-20, with no other budget or scope change, after the current-head
completeness assessment measured 18,676 net code lines and identified a
2,676-line overrun. The ceiling again applies to code as defined below; the
configuration, documentation, fixture and sealed-data ceilings are unchanged.

Measured with
`git diff --numstat 14698894da8ba462363d13ee6b3634699a9f2297 969a057e9b4e91bcfeec0b356b7ba26ba7a1587e`
on the complete candidate, excluding the ExecPlan:

| Category                    | Additions  | Deletions | Net        |
| --------------------------- | ---------: | --------: | ---------: |
| Parsing and evaluation      | 4,845      | 5         | 4,840      |
| Browser and Python adapters | 7,837      | 0         | 7,837      |
| Integration, tests, scripts | 5,354      | 38        | 5,316      |
| Java reference probe        | 684        | 1         | 683        |
| **Code total**              | **18,720** | **44**    | **18,676** |
| Configuration (incl. locks) | 1,424      | 17        | 1,407      |
| Documentation               | 771        | 279       | 492        |
| Fixtures, snapshots, sealed | 1,010      | 29        | 981        |
| ExecPlan (excluded)         | 1,149      | 0         | 1,149      |

Table 2: Code-line budget spend at head `969a057` against the authorized
20,000-line ceiling.

The code total is 93% of the 20,000 ceiling, leaving 1,324 lines of headroom.
Since the 2026-12-14 measurement, review repairs added 6,877 net code lines
(11,799 to 18,676): parsing and evaluation +1,176, browser and Python adapters
+3,747, integration, tests and scripts +1,854, and the Java reference probe
+100. The additions are review-required lifecycle, ownership, error-path and
regression coverage, not new product scope.

How the revised budget was spent:

- **Parsing and evaluation (4,840 net).** The `src/contract/` compiler (2,210,
  including property and parser tests), the width kernel (`src/width.rs`, 300),
  the case algebra and policy (`src/case/`, 2,323) and the crate root (7).
  Review repairs added zero-count consistency, selection metadata,
  frame-stability and geometry-admission refinements, and boundary regressions.
- **Browser and Python adapters (7,837 net).** The agent-browser process
  adapter (`src/agent_browser/`, 6,218, including ownership, lease, protocol,
  cleanup, termination, process-outcome and live-lane tests) and the PyO3
  extension (`python/src/`, 1,619, split into pool, paths, scratch,
  cancellation, inputs, result, contract and error modules). Review repairs
  added verified ownership, whole-case deadline and drain classification,
  scratch ownership, lazy path resolution, GIL release and focused unit tests.
- **Integration, tests, scripts (5,316 net).** Conformance, live and Python
  tests and helper modules (`tests/`, 3,602 including the feature scenario),
  verification obligations (59), and development scripts, correspondence
  modules and Makefile targets (1,655 combined; the Makefile targets split into
  `scripts/width-make-targets.mk`). These cover the recorded oracle, live
  Selenium, live browser, Python, correspondence and proof lanes.
- **Java reference probe (683 net).** The development-only Selenium/Galen
  adapter reuses the existing orchestrator, normalizer and validator; the
  additions are the real-page request, probe and main plus its request test.

Reduction of duplication, not-invented-here (NIH) and unnecessary code during
the review repairs:

- **Shared seams replaced duplicated policy.** `process_outcome.rs` owns wait
  and drain classification for the runner and cleanup; `src/case/evaluate.rs`
  owns `record_selection` and zero-count consistency; `resolve_pool_paths` in
  `python/src/paths.rs` owns lazy working-directory resolution; and the
  `ScratchEnvironment` seam isolates filesystem claims and removals.
- **Test setup reused fixtures and parameterized tables.** An `rstest`
  `scratch_case` fixture backed by `tempfile::TempDir` replaced hand-rolled
  unique-directory helpers; `rstest` tables replace repeated boundary and
  zero-count tests; pytest's `tmp_path` owns the three isolation child scripts,
  removing the persistent `SCRATCH` setup and its import.
- **Shared support modules replaced repeated harness code.**
  `tests/scripts/width_correspondence_test_support.py` and
  `tests/python/interrupt_support.py` centralize evidence fixtures and child
  process and survivor helpers; the correspondence checks split into config,
  checks and compare modules with one owner per rule instead of a monolith.
- **Established crates instead of custom code.** Python tests use existing
  `rstest` and `tempfile` dev-dependencies rather than bespoke temporary-path
  code; runtime code continues to use Logos, Chumsky, `thiserror`, `cap-std`,
  `wait-timeout`, `serde_json`, `tracing` and `metrics` rather than hand-rolled
  parsers, JSON, errors, file capabilities, waits or telemetry.
- **Removed speculative and duplicated code.** Test-only admission types are
  compiled out of the library (`9fd42ed`); the two pool tests share one test
  admission gate (`85d91b6`); the runner extracts its wait outcome and command
  build (`b81906d`); and the `Drop` path reports a retained root instead of
  duplicating removal.

Record `base=$(git rev-parse HEAD)` immediately before approved work. Stage the
complete candidate and use `git diff --cached --numstat "$base"` for cumulative
additions minus deletions. Exclude only ExecPlans. Count whole files once by
purpose. Tests, proof, scripts and Makefile are code, manifests, locks and
settings are configuration, prose is documentation, and static fixtures,
snapshots and generated answers are data. Inspect binary changes separately and
stop before adding any. Keep code files within 400 lines. Stop on any overrun,
unapproved API or pin change, oracle disagreement, incomplete proof or unsafe
isolation. Set status to BLOCKED, log evidence, options and impacts, and await
owner direction.

## Risks

Old Selenium may fail with current Chromium. Confirm compatibility in M0 before
building on it. A changed pin needs renewed review.

## Idempotence and recovery

Compare each stage separately to localize drift. Never relax a fixture or
golden answer to hide a mismatch. Preserve failing logs and reproducing seeds,
quarantine uncertain sessions and clean only owned temporary resources. Rerun
with fresh profiles and ports. Restore unintended recorder changes from the
reviewed checkpoint after preserving the diff. Revert committed milestones in
reverse dependency order with `git revert <commit>` and rerun gates. Never
rewrite shared history. Reconcile affected assumptions, terms, design, roadmap
and evidence before declaring completion.

## Progress

- [x] 2026-12-11 UTC. Confirmed baseline, dependency and design evidence.
- [x] 2026-12-11 UTC. Reviewed arithmetic and independent browser evidence.
- [x] 2026-12-11 UTC. Merged `origin/main` PR #19, which checks roadmap
  1.1.1 and records the owner's acceptance. The prerequisite is closed.
- [x] 2026-12-11 UTC. Owner instructed implementation to begin and the plan
  to be marked approved; recorded above without changing scope.
- [x] 2026-12-12 UTC. M0 corpus expanded from 59 to 83 comparable cases. New
  syntax, page-structure and semantic questions cover zero, the 32-bit maximum,
  overflow rejection, reversed bounds, duplicate objects, empty and nested
  pages, trailing page garbage, and adjacent measurements. The live oracle
  agrees with every recorded answer. The reversed-bound semantic case is
  recorded as `unmodelled` because the integer reference model presumes an
  ordered interval.
- [x] 2026-12-12 UTC. Committed control (720 px) and seeded (721 px) fixtures,
  a fixture manifest with per-variant SHA-256 digests, the pinned Chrome for
  Testing 159.0.8154.6 toolchain, the development-only `RealPageMain` WebDriver
  adapter, and the ignored `width_reference` lane. The reference lane is
  pending its first green run.
- [x] 2026-12-12 UTC. M0. The reference lane passed: the control page measured
  720 CSS pixels and passed Galen's `width 240 to 720 px` validation; the
  seeded page measured 721 and failed with `out_of_range` and the message
  `"checkout" width is 721px which is not in range of 240 to 720px`. Each run
  used a distinct Java process and a fresh Chrome session at an observed
  viewport of 1280x800, DPR 1.0, scroll (0, 0). Evidence, including browser,
  driver, Java, OS, font and fixture digests, is in
  `target/width-reference/evidence.json`.
- [x] 2026-12-12 UTC. M1. The production compiler admits the width-only page
  and rejects trailing input, malformed indentation, unknown predicates,
  unsupported forms, duplicates, reversed bounds and overflow with located
  errors. The conformance production candidate agrees with all four eligible
  page cases; five page cases are excluded with recorded reasons. 84 cases are
  now comparable, with no discrepancies.
- [x] 2026-12-12 UTC. M2. The production evaluator agrees with all 22 eligible
  validation witnesses, including zero, the 32-bit maximum and adjacent
  measurements; 27 cases are excluded with reasons. `make verify-width` reports
  14 verified obligations and 0 errors. Changing the production endpoint
  comparison to exclusive made the proof report 13 verified and 1 error and
  made the 720, singleton-zero and maximum tests fail. Corrupting only the
  excess distance also made the proof report 1 error and made the 721 witness,
  singleton and partition property fail. Both mutations were reverted and the
  proof returned to 14 verified, 0 errors.
- [x] 2026-12-12 UTC. M3. The case algebra and agent-browser process adapter are
  implemented. `cargo test --lib width_driver` runs 22 adapter tests covering
  control and seeded widths, absence, ambiguity, wrong DPR and viewport,
  scrolling, unstable geometry, fractional widths, malformed and oversized
  responses, timeouts, transport and cleanup failures, quarantine, distinct
  sessions and generations, and immediate busy rejection; the protocol module
  adds partial, reordered, contradictory and oversized-row tests; the process
  runner proves stream caps, timeout reaping and unavailable executables.
  `make width-browser` passes against the pinned browser: 720 passes, 721 fails
  by one, a repeated 720 passes, every case owns a distinct session, the
  sentinel written by one page is absent from the next fresh case, the missing
  marker fails as an error within the budget, no owned process survives, and a
  deliberately reused session exposes the sentinel. The whole library suite is
  91 tests, and `make test` passes.
- [x] 2026-12-12 UTC. M4. The Python extension is built from source with
  maturin 1.16.0. The initial M4 run used Python 3.12 and nine tests; the final
  tree uses Python 3.14 and twelve tests. The control page passes, the seeded
  page fails at line 6 with 721 against 240-720 and a one-pixel excess,
  `LayoutViolation` carries that evidence, the control repeats, a fresh case
  does not see the previous storage, an ambiguous selector raises
  `InconclusiveCheck`, a closed port raises `RunError`, unsupported and invalid
  configuration fail before browser start, and a SIGINT during readiness raises
  `RunCancelled` with a partial report and no surviving session.
  `make width-correspondence` agrees on source and fixture hashes, requested
  and observed viewport, selection, presence, displayed state, geometry and
  verdict for both variants; a perturbed 722-pixel Gallus reading still fails
  both verdicts but is rejected as a geometry mismatch. Three `rstest-bdd`
  scenarios cover the valid control, the excessive width and a driver failure.
  The Rust suite was 203 tests at M4 and 226 in the final tree. ADR 0002, the
  design record, both guides and the layout index are updated. The roadmap task
  is ticked.
- [x] 2026-12-12 UTC. Remediated the independent CodeRabbit CLI review.
  Process execution now separates wait errors from expired deadlines, bounds
  pipe collection by the remaining deadline, preserves exclusive lease
  acquisition, and reports `/proc` inspection failures instead of treating them
  as clean. Protocol and row parsing reject contradictory exits, signalled
  children, missing counts and unrelated probe failures without exposing
  command arguments or close diagnostics. The Python scope retains cleanup
  ownership until removal succeeds and the SIGINT test synchronizes on native
  readiness with a validated session identifier. The Java probe requires an
  explicit viewport and fails when `driver.quit()` fails; the Rust reference
  lane kills a failed probe's process group. The three development scripts use
  PEP 723 metadata and Cyclopts, and the correspondence lane runs the fixture
  server in-process instead of launching a subprocess. Public API docs,
  parameter structs, rstest case tables and the user/developer guides were
  updated. The corpus adapter pin was refreshed after the Java edits. All eight
  deterministic gates pass. The live lanes were rerun on Python 3.14: twelve
  Python tests pass, the real-page correspondence agrees and rejects the
  722-pixel perturbation, the fresh-session browser lane passes, and the Verus
  proof reports 14 verified obligations with 0 errors.
- [x] 2026-12-12 UTC. Implemented the 1.1.2 observability boundary. The browser
  adapter emits bounded tracing spans and events for case, batch and cleanup
  phases, lease acquisition and failure, busy rejection, quarantine entry and
  survivor-scan failures. Fields are limited to the adapter identity,
  generation, stable category and elapsed milliseconds; the library installs no
  subscriber. The adapter also emits the `gallus.browser.case.outcomes`,
  `gallus.browser.quarantine`, `gallus.browser.busy` and
  `gallus.browser.survivor_scan.failures` counters, plus the
  `gallus.browser.{case,batch,cleanup}.duration_ms` histograms, labelled only
  by bounded categories or phases. Caller-visible phase timing in the result
  remains with roadmap 1.2.2.
- [x] 2026-12-12 UTC. Completed the hosted pre-merge remediation. The final
  tree adds cleanup-precedence, exclusive lease, `/proc` survivor, bounded
  stream and Python scope-cleanup tests; injects the runtime root, process
  table, directory-removal seam and survivor grace; reports lease rollback
  failures; removes filesystem mutation from `Drop`; and adds contract and
  adapter property tests together with bounded tracing and metrics. The final
  counts are 226 Rust tests and 12 Python tests, with all deterministic gates
  green.
- [x] 2026-12-14 UTC. Owner authorized the 16,000-line budget exception
  (recorded under Tolerances). Implementation of the remaining review findings
  is in progress: process-wide single-case admission, a whole-case 30 s budget
  with a 5 s cleanup reserve, located empty-selection errors, rollback for
  every partial lease, an injected browser root and clock, transform/zoom
  rejection, retained raw fractional evidence, argument-free transport details,
  a native readiness handshake in the SIGINT test, a two-pool contention test,
  stronger correspondence checks, the proof refinement and pairwise-exclusivity
  lemmas, and 400-line splits of the Makefile and correspondence script.
  Verification is pending the shared compiler queue.
- [x] 2026-12-14 UTC. Split the lease into `LeaseIdentities` plus named
  directory-creation helpers to satisfy the 70-line function limit, and grouped
  the injected process table, directory operations and clock into a `Support`
  value for the four-argument constructor limit. Replaced the process-wide
  admission mutex with an injectable `Admission` gate: production shares a
  compare-and-swap token, unit tests inject an always-open gate, and a two-pool
  test injects the global gate. The first attempt used one global mutex across
  tests, which made 27 adapter cases report `busy`; the injected gate fixes
  that and the 42 adapter tests pass.
- [x] 2026-12-14 UTC. Reworked process ownership after the owner pointed at
  Cuprum's process-group ADR 0021. Inspection of the pinned agent-browser
  0.45.0 source and of live `/proc` showed the earlier namespace scan was
  unsound both ways: the CLI spawns its daemon with `setsid`, so the daemon,
  Chrome, and Chrome's crashpad handler leave the adapter's process group, and
  Chrome and the reparented handler carry the session only in their
  environment. A command-line match therefore missed the real workload while it
  could also have signalled an unrelated process that merely named the session.
  `scan_owned_processes` now reports `owned` (an exact lease value in the
  environment: session, namespace, or the case's home or runtime path) and
  `unverified` (a label in an argument only). Unverified processes are never
  signalled and quarantine the slot; permission-refused and reaped `/proc`
  entries are skipped. Recorded in ADR 0002, the design record, both guides and
  the ExecPlan. New tests cover a labelled stranger that must be left alone and
  an unverified process that must block reuse. Whitaker then rejected the tree
  twice: `slice::split_once` with a predicate is unstable on its older
  toolchain, and `cleanup.rs` had grown to 461 lines. The environment split now
  uses `position`, and the scan, ownership types and termination moved to a new
  `ownership.rs` (243 lines) leaving `cleanup.rs` as 222-line orchestration.
  Whitaker `--all-targets` was only reachable after terminating an orphaned
  `cargo-dylint` tree left by an earlier gate that the harness killed mid-run;
  that tree held the build lock for 27 minutes and starved every retry. A later
  run then caught `width_driver_table.rs` at 418 lines, so the three live
  `/proc` tests moved to `width_driver_ownership.rs` (now 303 and 128 lines).
- [x] 2026-12-14 UTC. The hosted Lint step then failed on
  `clippy::shadow_unrelated` in the new polling closures: a `|scan|` parameter
  shadowed the enclosing `scan`. Local Clippy had passed before that edit, and
  the between-edit checks were `nextest` and `whitaker`, neither of which runs
  the standard shadow lint. The fix renamed the closure parameters to
  `current`. Standard
  `cargo clippy --all-targets --all-features -- -D warnings` must be re-run
  after every source edit, not inferred from a passing test or lint-suite run.
- [x] 2026-12-14 UTC. Actioned the CodeRabbit completeness assessment on a new
  head. Process ownership now fails closed (an unreadable environment with a
  session-named command line is `unverified`, not skipped), KILL is guarded by
  the kernel start time so a reused PID is not signalled, the transform guard
  also rejects independent `scale`/`rotate`/`translate`, and a malformed
  rectangle stays a protocol error rather than becoming a fractional width. A
  single absolute deadline for the child wait and stream collection was tried
  and reverted: it regressed the timeout drain, and the existing 5-second
  cleanup reserve already bounds the overshoot. The independent survivor scan
  checks the environment as well as argv, the correspondence readiness check
  consumes the reference's explicit readiness evidence, the mixed isolation
  test now includes a genuine owned descendant, and `test_width.py` is split
  under the 400-line limit. The proof assessment returned clear.
- [x] 2026-12-14 UTC. The second review round then found a regression: the
  signal poll held the GIL across its wait, so a second Python thread could not
  reach the busy rejection. `poll_for_interrupt` now releases the GIL during
  the sleep and holds it only for the signal check. A regression test proves a
  non-numeric rectangle width is a protocol error, not a fractional width,
  through the adapter boundary. The two-pool test asserts the invariant that at
  most one racing call reports `busy`. Prompt cancellation that also carries a
  partial report remains out of reach on the synchronous `thread::scope`-joined
  design, and the real-browser transform and pipe-holder cases belong to the
  host-only `make width-browser` lane.
- [x] 2026-12-15 UTC. Third review round. Added a coordinated busy test
  (`test_a_concurrent_call_is_rejected_as_busy`) that holds the process-wide
  slot on a slow page and reliably observes `busy` from a second pool, and a
  missing-width-field protocol-error regression shared with the non-numeric
  case through one helper. Ran the host `make width-browser` lane locally to
  supply the real-browser evidence the unit tests cannot: it passed against
  real Chrome and agent-browser. `cs delta` is clear on the head; the one new
  duplication is refactored. The suite is 127 Rust lib, 112 conformance, 1
  doctest and 16 Python tests. The boundary items (cooperative cancellation,
  pidfd signalling, owner CodeScene exclusion analysis) await owner decisions.
- [x] 2026-12-15 UTC. Bounded the whole subprocess run by one absolute
  deadline: normal-path stream collection now consumes the deadline the child
  wait was scheduled against, while the killed-child drain keeps its full grace
  so a timeout is still reported as a timeout. Added a lingering-descendant
  regression. CI and the deterministic gates are green on this head. The
  remaining CodeRabbit concerns are owner scope decisions and cannot be closed
  from implementation: identity-safe (pidfd) signalling between the identity
  check and the signal, a quarantine rule for a same-user but ptrace-restricted
  `/proc/<pid>/environ`, confirmed-readiness interruption with a partial report
  (needs cooperative cancellation), host-lane transformed-fixture and
  adapter-level pipe-holder cases, and the CodeScene exclusion analysis. This
  is an intractable impasse awaiting owner direction.
- [x] 2026-12-15 UTC. Owner dispositions recorded. The owner **accepts** the
  PID-reuse residual on the start-time-guarded TERM/KILL rather than funding
  pidfd signalling, and **accepts the risk** that a same-user but
  ptrace-restricted `/proc/<pid>/environ` could cause an owned survivor to be
  skipped rather than quarantined. On the host-lane item: the
  transformed-element and transformed-ancestor fixtures now run in the live
  `width-browser` lane asserting a `capability` failure on a real browser, and
  the mixed process test now starts its owned descendant with a pipe it
  genuinely holds open. The CodeScene corpus exclusion is recorded in-repo at
  `.codescene/code-health-rules.json` (validated with
  `cs rules-config validate`); the corpus holds only JSON, Markdown and a
  licence, which CodeScene reports as unsupported file types, so it scores
  nothing there. The cooperative-cancellation gap is tracked as issue #25.

- [x] 2026-12-15 UTC. Closed the third assessment's three items on the
  adapter boundary, not the runner. A new ignored host lane
  (`make width-adapter`, `src/agent_browser/width_driver_live.rs` and its
  stand-in CLI module) drives the production `SystemRunner` and
  `SystemProcessTable` through `AgentBrowserAdapter`: a pipe-holding descendant
  and a namespaced stranger in one case prove the holder is terminated, the
  stranger is never signalled, the case returns on time and the slot stays
  quarantined; a control run proves the slot is reused after a verified clean
  case; and a close that blocks for 40 s proves the default 30-second
  whole-case budget cuts it short. All five lanes pass. The correspondence
  check now records the Python reader's pid and rejects a reader pid that is
  also a reference probe pid, so cross-path distinctness is asserted with
  comparable identities rather than described. `cs` reports no issue on the new
  modules. The live lanes pass on the corrected tree, and the eight gates are
  being re-run on that frozen head before the readiness transition.

- [x] 2026-12-15 UTC. The reviewer showed the close-timeout lane allowed 38 s
  against a 30 s budget. The subprocess runner waited for the full budget and
  added its reap and drain graces on top, and cleanup spent the whole remaining
  budget on the close. The runner now reserves its teardown from the budget and
  caps every phase by one absolute deadline; cleanup keeps a short trailing
  slice for the survivor scan and directory removals; and a timeout is reported
  with precedence over an incomplete drain, so no phase outlives the deadline.
  The lane asserts the complete case returns within 30 s and passes (whole lane
  25.85 s). The mixed-ownership `/proc` rescan now settles under load instead
  of sampling once.

- [x] 2026-12-15 UTC. Closed the fourth assessment's two items. Survivor
  termination no longer receives the whole remaining budget as its TERM-to-KILL
  grace; it is the configured 200 ms grace capped by the remainder, so a
  TERM-ignoring survivor cannot consume the budget before KILL and the
  directory removals. A live lane leaves an owned TERM-ignoring survivor and
  blocks close in one case, asserting a sub-30-second return and the kill. The
  interruption test now signals only once the never-ready page has loaded, when
  the blocking readiness wait is the last step, and requires `RunCancelled`
  with a partial report naming the session and no surviving process; the Python
  lane passes 16/16.

- [x] 2026-12-16 UTC. The reviewer showed the survivor scan and its `kill`
  had no bound of their own. Cleanup now gates the scan on one absolute
  whole-case deadline: once the budget is spent the scan is not started and the
  case reports a bounded cleanup failure rather than a pass, because the slot
  could not be verified. The directory removals still run (local and
  effectively instant). The fake-runner budget test now asserts that bounded
  cleanup error, and the live survivor lane still returns under 30 s. Clippy's
  `unused_self` forced the gate helper to be an associated function.

- [x] 2026-12-18 UTC. Addressed the second CodeRabbit review round and its
  pre-merge checks. The adapter now reports raw object evidence and the domain
  evaluator enforces zero-count consistency, frame and viewport stability,
  transform admission, and integer geometry; invariant violations are a named
  `CaseReason`. All adapter time reads flow through the injected `Clock`, the
  cleanup deadline uses checked arithmetic, teardown and signal failures reach
  the caller, owned binaries are grouped in `Support`, admission is an owned
  guard, and test children are reaped by a shared `ChildGuard`. Contract names
  are classified at parse time, standalone predicates enforce the byte cap on
  the original line, and the URL authority rejects an extra colon. Added
  bounded script modules and pytest coverage, JUnit tests for the oracle
  request, a cleanup first-failure test, and a fake-clock deadline test; split
  the Makefile's development lanes into a fragment. The corpus adapter digest
  was re-pinned for the added oracle test dependency. The final-tree gates pass:
  `make oracle-build` (7 tests), `make test-scripts` (43 tests), `make test`
  (264 tests passed, 16 live tests skipped, one doctest), `make typecheck`,
  `make lint` (documentation, Clippy for Rust and Python, and Whitaker),
  `make check-fmt`, `make test-ui` (no compile-time targets),
  `make test-workflow-contracts`, `make markdownlint` (including spelling),
  `make nixie`, and `make width-adapter` (6 live adapter tests).

- [x] 2026-12-18 UTC. Closed the third CodeRabbit review round on top of
  `4c55667`. `kill_group` now passes `--` before the negative process-group
  operand, which procps-ng (the Ubuntu CI runner) requires and util-linux
  accepts; the timeout test also prints the observed outcome. Only `NotFound`
  and `ESRCH` confirm process absence, and an unreadable or incomplete `/proc`
  group scan keeps the failed `kill` result. A zero selection count now reports
  `ObjectMeasurement::InconsistentZeroCount` when positive visibility or a
  successful box probe conflicts with it, and `Absent` only when the failing
  row is an object probe and no positive evidence contradicts absence; a
  partial-probe failure after a non-object probe stays a protocol error. Frame
  stability is checked before geometry admission, a negative integral width is
  `width_out_of_domain` with its raw width retained, and the batch exit is
  asserted to stay observable on readiness, protocol and missing-exit paths.
  Corrected the `Url::new`, synthetic absent-geometry, distance and
  `fixture_hashes` documentation, documented the unescaped CSS id subset with
  an escaped-id rejection test, moved the correspondence negative-control
  helpers into the checks module with pytest coverage, and recorded the
  best-effort cleanup-deadline amendment in ADR 0002 with issue #25. Final-tree
  gates pass: `make check-fmt`, `make typecheck`, `make lint`, `make test` (275
  passed, 16 skipped, one doctest), `make test-ui` (no compile-time targets),
  `make test-workflow-contracts`, `make markdownlint` (including spelling),
  `make nixie`, `make test-scripts` (48 tests), `make oracle-build` (7 JUnit
  tests), `make width-adapter` (6 live tests), `make verify-width` (14
  verified, 0 errors), `make width-python` (16 tests), `make width-browser`, and
  `make width-correspondence` (Python and Selenium agree; the 722-pixel
  perturbation is rejected with two mismatches).

- [x] 2026-12-18 UTC. Closed the fourth review round on top of `1f29fd9`.
  Split the Python binding into `pool.rs` (the exported resource scope),
  `scratch.rs` (scratch-root ownership, with the injectable
  `ScratchEnvironment` seam and fake-environment unit tests), `paths.rs` (pure
  executable resolution) and `cancellation.rs` (worker polling, joining and
  exception mapping), clearing the Unit Architecture pre-merge error; the
  developers' guide records the split and the Python-crate unit-test command.
  Also corrected the `Url::new` Rustdoc rejection conditions (empty host and a
  colon in an unbracketed host) and qualified the remaining `process.rs` and
  `cleanup.rs` timing comments as best-effort with the accepted deadline
  residual. Final-tree gates pass: `make check-fmt`, `make typecheck`,
  `make lint`, `make test` (275 passed, 16 skipped, one doctest),
  `make test-ui` (no compile-time targets), `make test-workflow-contracts`,
  `make test-scripts` (48 tests), `make markdownlint` (including spelling),
  `make nixie`, `cargo test --manifest-path python/Cargo.toml --lib` (9 tests),
  `make oracle-build` (7 JUnit tests), `make width-adapter` (6 live tests),
  `make width-correspondence` (Python and Selenium agree; the 722-pixel
  perturbation is rejected with two mismatches), `make width-browser`,
  `make verify-width` (14 verified, 0 errors), and `make width-python` (16
  tests).

- [x] 2026-12-18 UTC. Closed the fifth CodeRabbit review round on top of
  `6a6a033`. Relative `scratch_root` values are resolved against the
  construction-time working directory while an empty value stays rejected;
  `SystemEnvironment::remove_root` treats a missing parent as an
  already-removed owned root with fake- and production-environment coverage.
  Missing reference evidence now exits through `SystemExit` with
  `make width-reference` guidance, and `width-extension` installs
  `PYTHON_DEV_DEPS` whenever it prepares the virtual environment. Process wait
  and drain outcomes are classified in `process_outcome.rs`: a clean teardown
  after a batch timeout stays a timeout, an unconfirmed teardown is a transport
  failure, and wait errors retain drain teardown details. The domain evaluator
  records selection metadata before geometry admission and owns zero-count
  consistency classification through raw `ZeroCountProbe` facts;
  `SessionEvidence` now carries a domain `BatchOutcome` instead of a raw
  process exit code. Object names must be ASCII to match Galen's object-name
  grammar, and the Python crate drops PyO3's deprecated `extension-module`
  feature so its unit tests link libpython while maturin sets
  `PYO3_BUILD_EXTENSION_MODULE`. Test assertions carry diagnostic messages, and
  the docs record these contracts. Final-tree gates pass: `make check-fmt`,
  `make typecheck`, `make lint`, `make test` (291 passed, 16 skipped, one
  doctest), `make test-ui` (no compile-time targets),
  `make test-workflow-contracts`, `make test-scripts` (49 tests),
  `make markdownlint` (including spelling), `make nixie`,
  `cargo test --manifest-path python/Cargo.toml --lib` (15 tests),
  `make oracle-build`, `make width-adapter` (6 live tests),
  `make width-correspondence` (Python and Selenium agree; the 722-pixel
  perturbation is rejected with two mismatches), `make width-browser`,
  `make verify-width` (14 verified, 0 errors), and `make width-python` (18
  tests).

- [x] 2026-12-19 UTC. Closed the sixth CodeRabbit review round on top of
  `fe32e4b`. Pool path resolution is now a pure `resolve_pool_paths` step that
  consults the injected working directory only when a supplied executable,
  Chrome path or scratch root is relative, so absolute configuration constructs
  a pool even when the working directory has been removed; the pool is built
  through a testable constructor with a missing-working-directory fake. The
  domain evaluator records the observed selection count and presence before
  rejecting a nonzero count in a zero-count probe, and the policy test asserts
  both fields; `record_selection` is a `const fn` for Clippy.
  Reference-evidence loading now protects UTF-8 decoding and JSON parsing in
  the same `SystemExit` path with `make width-reference` guidance, with
  truncated-JSON and invalid-UTF-8 regressions. The system-environment scratch
  tests now use an owning `tempfile::TempDir` fixture with `rstest`, removing
  only the intermediate parent directory in the missing-parent case so the
  owner cleans up on success or failure. The users' guide and developers' guide
  record the lazy working-directory rule and the `make test-scripts` lane.
  Final-tree gates pass: `make check-fmt`, `make typecheck`, `make lint`
  (including doc, Clippy and Whitaker), `make test` (291 passed, 16 skipped,
  one doctest), `make test-ui` (no compile-time targets),
  `make test-workflow-contracts`, `make test-scripts` (51 tests),
  `make markdownlint` (including spelling), `make nixie`,
  `cargo test --manifest-path python/Cargo.toml --lib` (16 tests),
  `make oracle-build`, `make width-adapter` (6 live tests),
  `make width-correspondence` (Python and Selenium agree; the 722-pixel
  perturbation is rejected with two mismatches), `make width-browser`,
  `make verify-width` (14 verified, 0 errors), and `make width-python` (19
  tests).

- [x] 2026-12-19 UTC. Closed the seventh CodeRabbit review round on top of
  `bd6e10c`. Reference-evidence loading now rejects a decoded JSON document
  that is not an object (an array, `null` or a number) with `SystemExit` naming
  the evidence path and `make width-reference` recovery guidance, with
  parametrized regressions for those values and the valid-evidence path
  retained. The three Python isolation tests that write child scripts
  (`missing_cwd_child.py`, `collision_child.py`, `interrupt_child.py`) now take
  pytest's `tmp_path` fixture, so pytest owns and removes the scripts instead
  of leaving them in the shared persistent scratch directory. The sixth-round
  malformed-evidence and TempDir repairs remain in place. Final-tree gates pass:
  `make check-fmt`, `make typecheck`, `make lint` (including doc, Clippy and
  Whitaker), `make test` (291 passed, 16 skipped, one doctest), `make test-ui`
  (no compile-time targets), `make test-workflow-contracts`,
  `make test-scripts` (54 tests), `make markdownlint` (including spelling),
  `make nixie`, `cargo test --manifest-path python/Cargo.toml --lib` (16 tests),
  `make oracle-build`, `make width-adapter` (6 live tests),
  `make width-correspondence` (Python and Selenium agree; the 722-pixel
  perturbation is rejected with two mismatches), `make width-browser`,
  `make verify-width` (14 verified, 0 errors), and `make width-python` (19
  tests).

- [x] 2026-12-20 UTC. Closed the current-head completeness assessment: it found
  M0–M4 implemented with no concrete defect beyond the 18,676-line net code
  total exceeding the 16,000 ceiling. CodeRabbit approved
  `969a057e9b4e91bcfeec0b356b7ba26ba7a1587e` with no actionable comments and
  all 14 pre-merge checks passed. The owner authorized raising the code-line
  ceiling from 16,000 to 20,000; the budget table now records the current spend
  and the duplication, NIH and unnecessary-code reductions, and the ExecPlan is
  complete under the recorded owner decisions.

## Surprises & discoveries

2026-12-20. The review repair rounds grew the net code total from 11,799 to
18,676 lines (production code, tests, scripts, proof, Makefile and Java probe,
excluding docs, configuration, fixtures, snapshots and ExecPlan), exceeding the
2026-12-14 16,000-line ceiling. The current-head completeness assessment found
no concrete implementation defect besides that overrun, and the owner raised
the ceiling to 20,000.

2026-12-14. agent-browser's daemon is spawned with
`pre_exec { libc::setsid() }` (and `DETACHED_PROCESS` on Windows), so neither
the adapter's process-group signal nor a `/proc` command-line match can contain
the workload. Chrome and its crashpad handler were observed with the session in
the environment only, and crashpad handlers were reparented to
`systemd --user`, a foreign parent. `/proc/<pid>/environ` is readable only by
the process owner and returns `ESRCH` once a process is reaped, so those
entries must be skipped rather than treated as scan failures; before that fix,
an unrelated root-owned process turned every adapter test into a cleanup error.

2026-12-14. Whitaker runs its dylint driver on `nightly-2026-05-28`, older than
the crate's `nightly-2026-12-11`, so `slice::split_once` with a predicate
closure compiles under Clippy but fails Whitaker with `E0658`
(`slice_split_once`). Environment splitting therefore uses `position` plus a
bounded slice. Ordinary gates do not catch this; only the Whitaker phase of
`make lint` does.

Merged harness code coexists with an open prerequisite. The existing page case
includes another predicate. Shared observations alone cannot expose a
measurement defect. The planning shell did not resolve `verus` on PATH.

2026-12-12. The live oracle accepts zero and 2,147,483,647 as exact bounds,
accepts a reversed `720 to 240` range, and rejects 2,147,483,648 as a syntax
error. `width 0 px` therefore needs a below-zero witness and an at-upper
witness, while a range ending at the maximum cannot have an above-upper witness
at all because the adapter's rectangle is a 32-bit integer. The corpus uses
`2147483646` for the adjacent measurement family and records the maximum itself
as a syntax acceptance plus an above-upper measurement.

2026-12-12. Chrome's outer window in headless mode is 200 CSS pixels taller
than its layout viewport, so the real-page adapter adjusts the outer size until
`innerWidth`/`innerHeight` match the request before navigation. Cranelift
cannot yet compile the SHA-2 path this host selects (`llvm.x86.sse2.pmulhu.w`),
so the host-only browser lane uses `HOST_RUST_FLAGS`, which keeps warnings
denied and the pinned linker but omits the development codegen backend.
Ordinary gates still use `DEV_RUST_FLAGS`.

2026-12-12. Verus refuses to mention a private tuple field in a public
function's postcondition ("field expression for an opaque datatype"), even
through a public `View` implementation. The proof renderer therefore widens the
two kernel data types' fields in the generated copy only; executable statements
and signatures remain those Cargo compiles. `as int` casts in specification
expressions need parentheses. The kernel exercises 14 verified obligations:
checked constructors, the classifier refinement, the inclusive/exclusive-upper
lemma, positive distances, and partition totality.

2026-12-12. agent-browser limits a session socket path to 103 bytes and Chrome
does the same for its singleton socket. A case therefore keeps its profile and
scratch files under `target/`, but places the daemon socket and `TMPDIR` in a
short owned directory under the system temporary directory, removed during
cleanup. Each adapter also carries a process-wide identity so two adapters in
one test process cannot collide on a session, namespace or runtime directory.

2026-12-12. Cranelift cannot yet compile `ryu`'s float serialization path
(`llvm.x86.sse2.pmulhu.w`). Production only parses browser JSON; the adapter
test fake emits widths as integers and substitutes the one fractional token as
raw text, so `make test` keeps the Cranelift development backend. The live
browser lane uses `HOST_RUST_FLAGS` for the same reason.

## Decision log

2026-12-11. Propose integer-only membership to avoid unverified fractional
conversion. Expert review added the same-verdict measurement mutation, storage
sentinel and independent Selenium path. No approval is implied. 2026-12-12. The
native boundary is a thin workspace extension crate under `python/`, not a PyO3
feature inside the core library. It keeps PyO3, Python linking and
extension-module flags out of ordinary Rust gates and lets maturin build the
extension from source in a dedicated local virtual environment. 2026-12-12. The
reference browser is Chrome for Testing 159.0.8154.6 with its matching
ChromeDriver, provisioned under `target/` from the committed
`tools/chrome-for-testing/SHA256SUMS`. Selenium 3.14.0 arrives transitively
with Galen, so the Java adapter adds no new runtime dependency. 2026-12-12. The
Verus proof is generated from the production module by
`scripts/render_width_proof.py`, which fails closed on a missing or duplicated
signature and reproduces executable bodies verbatim. `verification/` holds the
independent interval specification and lemmas; `target/width-verification/`
holds only generated output. `make verify-width` is host-only and is not part
of the ordinary gate graph.

2026-12-16. One review item was an architecture boundary, not a defect, and the
owner has now decided it.

All implementable findings from the earlier review rounds were fixed and
CI-green at their commits: verified environment-based ownership, the whole-case
deadline bounding the subprocess wait and the `/proc` walk, deadline-gated
survivor cleanup with the configured grace, the pipe-holder/stranger lane, the
reader-pid correspondence check, and confirmed-readiness interruption raising
`RunCancelled` with a partial report. CodeRabbit accepted each at those
commits; its reply on the `/proc` scan fix was explicit. The third round's
repairs were committed as `1f29fd9` and its deterministic and live gates
passed; the fourth round's repairs are locally gate-green on the current
working tree, and the commit, push and hosted CI results follow in the next
step.

The readiness-wait-start hook is the one item CodeRabbit could not clear from
evidence. The case runs as one `batch --json --bail` subprocess whose commands
execute inside the CLI; the CLI emits no per-command progress, and the design
commits to "one batched read-only probe script for ordinary predicates". The
current test signals after the page-load beacon, when `navigate` has returned
and the blocking readiness `wait` is the only step left; this strongly
evidences but cannot formally prove the interrupt lands inside the wait.

**Owner decision (Option B), 2026-12-17.** Accept the current test as this
slice's confirmed-readiness evidence, and defer a provable wait-start signal —
which needs the measurement batch restructured to carry an observable boundary
— to issue #25, where the synchronous, joined execution model is already being
reworked for cooperative cancellation. The CodeScene post-landing exclusion
analysis, which the plan defines as a post-landing step, is a post-merge
follow-up and not a pre-merge gate.

**Owner decision (accepted risk), 2026-12-17.** The 30-second whole-case budget
is a best-effort bound under the synchronous execution model. The runner's wait
and its reserved reap and drain graces use one absolute deadline, and the
survivor scan is skipped once the deadline has passed (a skip is a bounded
cleanup failure, never a pass). Three operations have no interruptible form and
no deadline of their own: the synchronous `kill` commands in
`src/agent_browser/termination.rs`, and the three recursive directory removals
in `src/agent_browser/fs.rs`, which cleanup runs unconditionally so the
scratch, browser and runtime directories are not leaked. A slow `kill` or a
very large directory tree can therefore start after the deadline or overrun 30
s by a margin not observed in testing; this is accepted rather than solved,
because bounding in-progress syscalls needs the async execution model deferred
to issue #25. The accepted residual is recorded there with the strict-bound
work.

**Owner decision (budget exception), 2026-12-20.** After the current-head
completeness assessment measured 18,676 net code lines against the 16,000-line
ceiling, the owner authorized raising the ceiling to 20,000 with no other
budget or scope change. The spend is recorded in Tables 1 and 2 and is
review-required lifecycle, ownership, error-path and regression coverage, not
new product scope; the plan records the duplication, NIH and unnecessary-code
reductions made during the repair rounds.

## Blockers

2026-12-15. No implementation blocker remains.

- The budget overrun is resolved by the owner's 2026-12-14 and 2026-12-20
  exceptions, recorded under Tolerances: the current 18,676 net code lines are
  within the raised 20,000 ceiling.
- The earlier completeness findings were repaired round by round; the proof
  assessment returned clear, and the third round's three remaining items are
  now proven through the adapter (`make width-adapter`) and the correspondence
  lane.
- Owner-accepted residuals, recorded rather than repaired: PID reuse between
  the start-time check and the signal, and a same-user but ptrace-restricted
  `/proc/<pid>/environ` that could skip an owned survivor. A namespace label is
  never authority to kill.
- The corpus CodeScene exclusion is recorded in-repo
  (`.codescene/code-health-rules.json`) as a validated defensive marker; the
  corpus holds only JSON, Markdown and a licence, which CodeScene reports as
  unsupported types, so no hosted project setting is required.
- Confirmed-readiness interruption with `RunCancelled` and a partial report is
  delivered and tested (`tests/python/test_width.py`). The owner (Option B,
  2026-12-17) accepted the page-load-beacon evidence for this slice; a provable
  wait-start signal, needing the batch restructured, is deferred to issue #25
  alongside prompt in-flight cancellation.
- The runner's own subprocess wait and teardown use the absolute deadline: the
  wait and reserved reap and drain graces stay within the budget, so a close
  that times out returns inside the limit in the tested lane, which asserts the
  complete case stays under 30 seconds. Synchronous `kill` commands and
  recursive directory removal started unconditionally by cleanup can still
  start after or overrun the deadline; 30 seconds remains best-effort. The
  owner confirmed the post-landing CodeScene exclusion analysis is a post-merge
  follow-up, not a pre-merge gate.
- Owner-accepted residual (2026-12-17): the 30-second budget is best-effort for
  a synchronous `kill` (`src/agent_browser/termination.rs`) and the three
  directory removals (`src/agent_browser/fs.rs`), which run unconditionally and
  have no interruptible form in the synchronous model, so either can start late
  or overrun. The strict bound is deferred to issue #25 with the async work;
  see the Outcomes note for the full disposition.

Next action: merge PR #18 once the refreshed checks pass on the final
candidate, then verify the landed commit and post-merge integration.

## Outcomes & retrospective

M0–M4 delivered the reference lane, the admitted compiler, the production
evaluator and its proof, the fresh-session browser adapter, and the Python
boundary. The live oracle agrees on every comparable corpus answer; the live
Selenium and agent-browser lanes agree on selection, presence, displayed state,
geometry and verdict; the Python call passes the control fixture and identifies
the seeded violation with its source line and one-pixel excess. The host-only
lanes and the Verus proof were run on the final tree. Roadmap task 1.1.2 is
ticked. The profile still excludes height, visibility, fractional ranges, other
engines, warm reuse, parallel scheduling and distribution; those remain later
roadmap work.

## Revision note

2026-12-11. Initial draft reconciles merged work and separates the three forms
of evidence. Review added proof mutation and Python interruption checks and
tied comparison to the Python result. 2026-12-11. The owner approved the plan
and authorized implementation. 2026-12-12. M0-M4 were implemented and
validated. An independent CodeRabbit CLI review and a local CodeScene delta
were then remediated; the current revision records those repairs, the refreshed
adapter pin and the green deterministic and live lanes. 2026-12-20. Recorded
the owner-authorized 20,000-line ceiling, the 18,676-line current spend and the
reduction record after the current-head completeness assessment.
