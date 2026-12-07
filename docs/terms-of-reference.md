# Gallus – terms of reference

Taking the swagger out of fragile CSS

- **Status:** Draft v0.1; target behaviour, not an implementation report.
- **Date:** 2026-12-06.
- **Audience:** Python library users, Gallus maintainers, and contributors.
- **Authority:** The initiating project brief establishes the requested
  direction. This draft records that direction and labels unresolved matters;
  it does not claim approval of every proposed design detail.
- **Companions:** [Context](context.md), [technical design](gallus-design.md),
  and [GIST roadmap](roadmap.md).

## 1. Background and motivation

Gallus addresses a practical question: which viewport configurations break a
layout contract, and what is the smallest useful example that reproduces the
failure? The initiating brief asks for invariants such as an element remaining
visible or a page avoiding horizontal overflow above a specified width. It also
asks whether browser reuse and native case generation can make broader
exploration economical.

The project starts from that engineering need. The first useful evidence comes
from running a Python test against a real, controlled page and diagnosing a
deliberately introduced layout defect. Existing df12 applications provide
practical targets for subsequent use; external recruitment is unnecessary.

The inspected repository contains a Rust library scaffold and a greeting
function. It does not yet implement layout testing or expose the proposed Python
library.[^1] The documentation therefore separates product intent from
delivery status. An unchecked roadmap item remains work to do.

## 2. Domain

Gallus operates in responsive web layout testing. A contract describes an
expected relationship between page elements, their dimensions, or the chosen
viewport. A case combines a reproducible page scenario, viewport configuration,
and relevant environment. A contract evaluation pairs that case with a
particular contract. [Context §2](context.md#2-domain-vocabulary) defines these
terms.

Galen supplies an existing language for naming elements and describing layout
relationships, including dimensions, containment, alignment, and
visibility.[^2] Gallus adopts a declared subset of that language rather than
claiming complete compatibility. Galen serves as both the syntax oracle and the
semantic oracle: a matching parser result alone cannot establish that the
Gallus intermediate representation (IR) preserves meaning.

Testing a finite set of cases provides evidence about those cases. It does not
prove a contract over every browser state or window size. Test reports must
expose the explored domain, actual observations, unsupported features, and
resource limits so callers can judge that evidence.

## 3. Market context

The relevant alternatives already solve parts of the job. Gallus must justify
the integration of those parts through usable results.

| Alternative                           | Existing capability                                                                      | Gallus proposition to test                                                                                    |
| ------------------------------------- | ---------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------- |
| Galen                                 | Declarative layout specifications and layout checking.[^2]                               | Reuse a stated language subset through a Python workflow with generated cases and replayable counterexamples. |
| Playwright Python                     | Browser automation and web assertions, including visibility and viewport assertions.[^3] | Supply a viewport domain, contract semantics, shrinking, and resource ownership together.                     |
| Hypothesis                            | Python property testing over described input domains.[^4]                                | Give the browser viewport space a domain model and control the expensive observation and replay lifecycle.    |
| Handwritten tests and manual resizing | The starting alternative in the project brief.                                           | Reduce repeated setup and the work needed to turn a failure into a reproducible test.                         |

_Table 1: Prior art and the specific integration hypothesis._

Gallus does not need to outperform every alternative on every workload. The
useful comparison keeps the application, browser, readiness condition,
assertions, explored cases, and evidence output constant. No comparative speed
claim forms part of this draft.

## 4. Users and stakeholders

The Python library surface is an explicit requirement. The initial users are
engineers writing and maintaining tests for df12 web applications.

| Role                                                              | Concern and current alternative                                                                                                                          | Evidence needed                                                                      | Decision right                                                      |
| ----------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------ | ------------------------------------------------------------------- |
| Primary user: engineer writing Python tests for a web application | Diagnose layout failures without assembling a generator, browser lifecycle, and shrinker independently; currently uses browser tests or manual resizing. | A real Python test produces a meaningful failure and replays it independently.       | Determines whether the workflow solves the application testing job. |
| Secondary user: engineer reviewing a reported defect              | Understand what failed, under which conditions, and how to reproduce it.                                                                                 | Source location, measured values, case identity, and replay evidence.                | Accepts or challenges the defect report.                            |
| Maintainer or contributor                                         | Extend a declared language profile without changing existing semantics accidentally.                                                                     | Differential conformance cases, explicit capability limits, and regression evidence. | Reviews implementation through the repository workflow.             |
| Project requester                                                 | Keep the Python experience and useful vertical slices central.                                                                                           | Completed slice outcomes and the evidence behind scope changes.                      | Sets product direction and resolves material scope questions.       |

_Table 2: Stakeholder concerns and the evidence that answers them._

The initial scope does not target people seeking a no-code visual design
editor.

### 4.1. Internal validation targets

Three existing df12 applications provide representative layout workloads:

- Vibe Coder (web game): game controls, play area, and responsive layout.
- Wildside (progressive web application): mobile layouts, navigation, and
  viewport-dependent controls.
- df12-www (df12 home page): content layout, navigation, and breakpoint
  transitions.

Use these targets as appropriate to the capabilities delivered by each slice.
These are candidate test workloads, not claims of existing Gallus integration.
Small deterministic fixtures remain the basis for conformance and acceptance;
testing all three applications is not a prerequisite for completing a slice.
External adopter recruitment and adoption targets are deferred.

## 5. Job to be done

When an application changes its responsive layout, an engineer writing Python
tests wants to find configurations that violate an intended relationship and
reduce each reproducible failure, so they can fix the defect and retain an
explanatory regression case.

A representative scenario tests the requirement:

1. The engineer supplies a controlled application fixture, a layout contract,
   and a bounded viewport domain.
2. Gallus checks real page observations and reports a contract violation with
   its source location and measured values.
3. Gallus explores smaller cases while preserving the same failure identity.
4. The engineer replays the resulting case independently and examines its
   evidence.
5. If setup fails, a capability is absent, or reproduction changes outcome,
   Gallus identifies that condition rather than reporting a successful test.

The observable outcome is a useful defect report or an explicitly limited test
result. Cancellation must also leave a bounded cleanup obligation; it cannot
silently count unfinished cases as successful.

## 6. Scope

### 6.1 Goals

These goal IDs define the traceability contract for the design and roadmap.
They express target outcomes; their presence does not claim delivery.

| ID  | Goal                                                         | Observable outcome                                                                                                                                      |
| --- | ------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------- |
| G1  | Express and run layout contracts from Python.                | A Python caller checks a real page and receives structured results tied to contract locations.                                                          |
| G2  | Discover and reduce viewport-dependent failures.             | A bounded viewport strategy finds a seeded defect and produces a counterexample that independently reproduces the same violation.                       |
| G3  | Preserve declared Galen syntax and semantics.                | Every supported construct has a pinned oracle basis, and differential tests compare both acceptance and normalized meaning or evaluation.               |
| G4  | Reuse bounded browser resources without contaminating cases. | Reuse preserves declared case semantics; tests expose stale state, interrupted leases, and resource exhaustion.                                         |
| G5  | Make result limits and failures actionable.                  | Callers can distinguish a layout violation from inconclusive evidence or an execution error and can inspect the relevant measurements and capabilities. |

_Table 3: Product goals and their observable outcomes._

### 6.2 Non-goals

- A first release covering all Galen syntax, Rhino behaviour, Java host
  integration, and arbitrary JavaScript effects. Each compatibility profile
  must state its supported surface.
- Proof that every viewport and page state satisfies a layout contract.
  Reports describe bounded testing and the coverage actually obtained.
- Treating visibility, viewport containment, pointer reachability, and visual
  occlusion as interchangeable. Each supported predicate needs its own meaning
  and evidence.
- A replacement browser engine, a no-code editor, or a hosted device farm.
  Existing browsers remain the source of rendered observations.
- A promise that Rust case generation or agent-browser automatically improves
  whole-run performance. Measurement must justify each optimization.
- A source-API compatibility scheme for unreleased or pre-1.0 Gallus
  interfaces. Contributors update those interfaces and their callers together.
  Persisted replay records and external protocols require separate
  compatibility assessments when they acquire real consumers.

## 7. Success criteria

The following acceptance criteria make early delivery observable. Internal
application tests complement the controlled fixtures and help expose additional
practical requirements.

| ID  | Acceptance target                                                                                  | Conditions and evidence                                                                                                      | Baseline                                |
| --- | -------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------- | --------------------------------------- |
| S1  | A Python test detects and explains a controlled layout violation.                                  | A real browser, checked-in fixture, passing control, failing variant, and machine-readable result; supports G1 and G5.       | Scaffold only.[^1]                      |
| S2  | A reduced failure reproduces without an observation-cache hit.                                     | Record the original case, reduction order, failure identity, final case, and independent replay outcome; supports G2.        | No implementation.[^1]                  |
| S3  | The declared compatibility profile has no unexplained oracle disagreements in its accepted corpus. | Pin Galen and the harness, retain positive and negative cases, and compare normalized semantics and evaluation; supports G3. | Corpus and harness not yet present.[^1] |
| S4  | Resource reuse preserves the declared scenario under interruption and contention.                  | Exercise isolation, bounded capacity, stale observations, timeouts, and cleanup through the Python boundary; supports G4.    | No pool implementation.[^1]             |
| S5  | Unsupported or uncertain checks cannot produce a passing report.                                   | Inject unsupported constructs, missing runtime capabilities, unstable pages, and execution faults; supports G5.              | No result model.[^1]                    |

_Table 4: Initial implementation acceptance criteria._

Maintainers review the executable evidence for S1–S5. Operational success
requires measured elapsed time, browser process-tree memory, completed cases,
and cleanup under a stated workload. Baselines and numerical targets remain
open under Q3. Use the internal applications in §4.1 to exercise the workflow
where useful. Neither external recruitment nor adoption metrics gate delivery.

## 8. Constraints and assumptions

### 8.1 Hard constraints and provenance

| ID  | Constraint                                                                           | Authority and evidence status                  |
| --- | ------------------------------------------------------------------------------------ | ---------------------------------------------- |
| C1  | The Python library is the primary user experience.                                   | [KNOWN] Explicit initiating brief, 2026-12-06. |
| C2  | Delivery follows vertical slices with usable outcomes.                               | [KNOWN] Explicit initiating brief, 2026-12-06. |
| C3  | Galen is both a syntax and semantic oracle for the IR.                               | [KNOWN] Explicit initiating brief, 2026-12-06. |
| C4  | The technical design includes example parsing expression grammar (PEG) syntax.       | [KNOWN] Explicit initiating brief, 2026-12-06. |
| C5  | The project name and tagline are Gallus and “Taking the swagger out of fragile CSS”. | [KNOWN] Explicit initiating brief, 2026-12-06. |

_Table 5: User-imposed constraints inherited by downstream documents._

The brief proposes Logos, Chumsky, Rust, PyO3, proptest, and an agent-browser
pool. The technical design evaluates and specifies those mechanisms. This
document does not promote an unmeasured performance hypothesis into a hard
constraint. No delivery date or infrastructure budget accompanied the brief.

### 8.2 Load-bearing assumptions

| ID  | Assumption                                                                                         | Failure consequence                                                           | Verification and expiry trigger                                                        |
| --- | -------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------- | -------------------------------------------------------------------------------------- |
| A1  | [ASSUMED] A repeatable application fixture and readiness condition can be established.             | Shrinking and replay may diagnose changing state rather than a layout defect. | Validate with the first real-page slice; revisit when admitting stateful scenarios.    |
| A2  | [ASSUMED] A bounded Galen profile delivers useful contracts before dynamic language compatibility. | The initial profile may omit useful application contracts.                    | Exercise representative contracts; revisit before expanding the profile.               |
| A3  | [ASSUMED] Browser reuse offers worthwhile savings for representative workloads.                    | Pool complexity may cost more than it saves.                                  | Compare equivalent cold and reusable runs; revisit before enabling warm fixture reuse. |

_Table 6: Assumptions, consequences, and evidence needed._

### 8.3 Dependencies

| Dependency                                                                  | Provider and consumer                                                                               | Unblock condition                                                                                                  | Gate                                               |
| --------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------ | -------------------------------------------------- |
| Pinned Galen implementation and usable fixture corpus                       | Galen upstream supplies reference behaviour; the Gallus conformance harness consumes it.            | Record the revision, runtime, licence provenance, harness inputs, and normalized outputs for the declared profile. | Compatibility acceptance, not document drafting.   |
| Browser automation with the required measurement and isolation capabilities | agent-browser and a supported browser supply execution; the Gallus adapter consumes it.             | Validate the pinned adapter against the required viewport, reset, readiness, and observation contract.             | First real-page slice and later capability claims. |
| Native Python packaging                                                     | Python, Rust, and PyO3 supply the build boundary; package users consume the resulting distribution. | Build, import, and exercise the Python slice on each proposed release platform.                                    | Distribution promises; Q1 remains open.            |
| Representative application fixture                                          | Controlled fixtures and existing df12 applications provide representative workloads.                | Demonstrate reproducibility and a deliberately failing variant.                                                    | Technical acceptance and performance validation.   |

_Table 7: Capability dependencies and their exact unblock conditions._

These dependencies describe required capabilities. They do not assert a
particular upstream version is already integrated. The technical design owns
the selected versions and their evidence.

## 9. Open questions

| ID  | Question and gate                                                                                                                 | Resolution criterion                                                                                   | Decision route                                                                  |
| --- | --------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------- |
| Q1  | Which Python versions, operating systems, and browser builds form the first release matrix? Gates distribution claims.            | Successful build, import, real-page check, and replay for every advertised combination.                | Maintainers propose the matrix from evidence; project requester resolves scope. |
| Q2  | Which dynamic Galen constructs justify their implementation cost? Gates expansion beyond the initial declarative profile.         | Representative specifications and oracle cases establish the benefit and required execution semantics. | Review a profile expansion in the design and roadmap.                           |
| Q3  | What time, memory, and cleanup budgets make the pool worthwhile? Gates performance claims and default tuning.                     | Measure equivalent workloads, establish baselines, and choose explicit targets.                        | Maintainer experiment; requester prioritizes the trade-off.                     |

_Table 8: Unresolved decisions and the work they actually gate._

## 10. Handoff and change control

The brief provides enough direction for a technical design and a vertical slice
roadmap. Q1–Q3 limit later release and performance claims; they do not block
the documentation or a bounded first slice.

The design inherits G1–G5, C1–C5, S1–S5, and A1–A3. It owns the Python
contracts, oracle protocol, IR, browser lifecycle, and verification design. The
roadmap sequences end-to-end outcomes and cites those contracts. The context
document owns vocabulary; it does not create additional goals.

Architecture decision record candidates include the oracle/profile boundary,
the browser adapter boundary, and the scope of dynamic evaluation. Record
accepted decisions when implementation evidence resolves them; this draft does
not fabricate accepted records.

If implementation falsifies an assumption, retain the evidence and propose a
change to the corresponding entry here. Reconcile the design, affected roadmap
tasks, and execution plan before claiming the changed outcome complete. Keep
the goal IDs stable; record a material scope change explicitly.

## References

Sources checked on 2026-12-06. The initiating project brief is the authority
for C1–C5; external sources establish prior art and the repository baseline.

[^1]: Gallus baseline
    [commit `464fa01e795e11e0f16e9758d84cf6c9cfa022df`](https://github.com/leynos/gallus/tree/464fa01e795e11e0f16e9758d84cf6c9cfa022df),
    including `src/lib.rs`, `Cargo.toml`, and the generated documentation.
[^2]: Galen Framework,
    [Galen Specs Language Guide](https://galenframework.com/docs/reference-galen-spec-language-guide/).
[^3]: Playwright,
    [Python assertions](https://playwright.dev/python/docs/test-assertions).
[^4]: Hypothesis,
    [documentation](https://hypothesis.readthedocs.io/en/latest/).
