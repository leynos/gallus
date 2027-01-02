# Gallus – technical design

Taking the swagger out of fragile CSS

Status: draft v0.3; the 1.1.2 width slice is implemented, and the remaining
architecture is proposed. Scope: the Python library experience and its Rust
core for declaring layout contracts, exploring viewport cases, and retaining
reproducible counterexamples. Revision: 2026-12-20. Audience: library
implementers, maintainers, and reviewers. Precedence: the
[terms of reference](terms-of-reference.md) govern requirements and success
criteria; the [domain context](context.md) fixes vocabulary; accepted
architectural decision records take precedence over this draft where they
conflict. Companions: the [GIST roadmap](roadmap.md) sequences delivery and
does not override this design.

## Contents

- [Design basis and scope](#1-design-basis-and-scope)
- [Requirements and evidence](#2-requirements-and-evidence)
- [Python library experience](#3-python-library-experience)
- [Components and ownership](#4-components-and-ownership)
- [Galen front end and PEG](#5-galen-front-end-and-peg)
- [Typed IR and observations](#6-typed-ir-and-observations)
- [Galen conformance oracle](#7-galen-conformance-oracle)
- [Viewport strategies and shrinking](#8-viewport-strategies-and-shrinking)
- [Browser pool and execution](#9-browser-pool-and-execution)
- [Predicate semantics](#10-predicate-semantics)
- [Budgets, failures, and artefacts](#11-budgets-failures-and-artefacts)
- [Verification and performance](#12-verification-and-performance)
- [Delivery boundaries and open decisions](#13-delivery-boundaries-and-open-decisions)

## 1. Design basis and scope

Gallus will let Python tests declare layout contracts, explore viewport cases,
and retain a reproducible counterexample when a browser violates a contract.
The native core will compile a declared subset of Galen specifications into a
typed intermediate representation (IR), generate and shrink cases, and schedule
browser measurements. Python owns the user experience; a command-line interface
(CLI) is a possible client of that library.

### 1.1. Conformance basis

The project request fixes the Python surface, vertical delivery slices,
illustrative parsing expression grammar (PEG), and Galen's role as **both
syntax and semantic oracle for the IR**. The design adopts the proposed
Logos/Chumsky direction and records the remaining choices below as proposals.
It does not claim design acceptance, implementation, or release merely because
the documents exist.

| Input                                    | Revision and authority                                        | Consequence                                                                               |
| ---------------------------------------- | ------------------------------------------------------------- | ----------------------------------------------------------------------------------------- |
| User brief                               | Project discussion and documentation request, 2026-12-06      | Governs purpose, name, tagline, Python experience, oracle, and slice structure.           |
| Original Gallus tree                     | `464fa01e795e11e0f16e9758d84cf6c9cfa022df`                    | Rust scaffold, `greet()` library stub, and stub test; no layout engine or Python package. |
| `terms-of-reference.md` and `context.md` | Companion draft v0.1, 2026-12-06, in this change              | Problem-space goals G1–G5 and normative proposed vocabulary.                              |
| Repository instructions                  | `AGENTS.md` and documentation standards at the baseline above | Enforce ownership, bounded effects, verification, and documentation conventions.          |
| df12 documentation skills                | `2aa55237cdb7c81b1056a15dffff36260d9a28bd`                    | Separate intent, design, sequencing, and implementation evidence.[^1]                     |

Table 1: Authority and original baseline.

The [Phase 1 review](expert-reviews/phase-1-logisphere.md) assesses the merged
width slice at `686ea3d`. Section 14 records delivered behaviour. The remaining
Phase 1 experiments below test whether the same workflow helps diagnose
responsive defects.

There is no established Gallus source API to preserve. Change this unreleased
API and its examples together; do not introduce deprecated aliases or parallel
interfaces. A version on an IR or replay record identifies its interpretation,
not a promise to read every historical format. Published persisted formats will
need a separate compatibility decision before external consumers rely on them.

### 1.2. Delivery boundary

The first usable slice checks one real page from Python, through parsing,
lowering, browser observation, predicate evaluation, and an actionable result.
It includes differential witnesses against Galen. A standalone parser is not
the first product increment.

Before extending the profile, extract one representative responsive layout with
a known breakpoint defect. Keep its page, data, and contract fixed while
checking a few widths inside and outside the failure region in fresh sessions.
Repeat the checks and require the same rule, endpoint, and measured discrepancy
at the same viewport. Change only the faulty CSS and verify that the failure
disappears. If the current contract cannot describe the defect, use that gap to
choose the next capability. This tests assumptions A1 and A2 without requiring
an application integration or a generator.

Reuse that example to compare hand-picked widths, breakpoint neighbours, and
any additional generated cases under the same budget. Record which failures
each strategy discovers. A reduction earns its cost when it simplifies a
diagnosis and an independent replay reproduces the same violation.

Candidate later slices cover viewport search and shrinking, measured resource
reuse, declarative Galen reuse, explicit Gallus predicates, and a gated form of
page-dependent expansion. Full Rhino/Java interoperation, unrestricted host
scripting, exhaustive layout proof, and general pixel-accurate occlusion stay
outside this design's initial implementation scope. The roadmap owns sequence
and acceptance tasks; §13 owns unresolved architecture boundaries.

## 2. Requirements and evidence

The requirements translate the terms of reference into observable architectural
contracts. Verification obligations V1–V7 appear in §12; all remain planned.

| ID  | Source        | Required behaviour                                                                                       | Design response                               | Verification |
| --- | ------------- | -------------------------------------------------------------------------------------------------------- | --------------------------------------------- | ------------ |
| R1  | G1, S1/S5, C1 | Python loads a contract and obtains a real-page result with source diagnostics.                          | §3 library; §5 compiler; §6 observations      | V1, V3       |
| R2  | G2, S2        | Search yields a valid case; shrinking retains the same violation and independent replay checks it.       | §8 strategy and runner; §11 replay bundle     | V4, V6       |
| R3  | G3, S3, C3    | Every advertised Galen feature agrees with the pinned syntax and semantic oracle in its declared domain. | §5 profiles; §7 differential harness          | V1, V2, V3   |
| R4  | G4, S4        | Resource reuse preserves case isolation and enforces a run-wide capacity bound.                          | §9 leases, restoration, and cache identity    | V5, V7       |
| R5  | G5, S5        | Missing evidence, unsupported capability, and infrastructure failure cannot become a passing assertion.  | §10 predicate definitions; §11 result algebra | V3, V5, V6   |

Table 2: Requirements and their verification links.

Constraint C2 maps to §1.2, §13, and the roadmap; C4 maps to §5.2; C5 maps to
the title and tagline. Assumption A1 underpins scenario restoration and replay
(§9/§11); A2 gates profile expansion (§7/§13); A3 gates warm reuse (§12).

The browser remains an external measurement system. Galen conformance
establishes agreement with a pinned implementation within a profile; it does
not establish that the implementation expresses every author's intent. A
sampled run supplies evidence for the cases it evaluated, not a proof over all
possible pages, dimensions, devices, or interaction histories.

## 3. Python library experience

The examples show the target API. The [user guide](users-guide.md) gives the
delivered width workflow. The caller supplies the fixture server, fixed data,
and readiness marker. Constructing `Scenario` does not start the server.

### 3.1. Check one page

The proposed minimum workflow uses a Galen contract and an explicit viewport.

```python
from gallus import BrowserViewPool, Contract, Scenario, Viewport

contract = Contract.from_galen(
    """@objects
    checkout css #checkout

= Checkout =
    checkout:
        visible
        width 240 to 720 px
""",
    profile="galen-core-v1",
)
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

`Contract.from_galen_file(path, profile=...)` adds source-relative imports and
diagnostics when that slice lands. Compilation reports syntax errors and known
unsupported features before browser allocation. Loading a file is explicit
filesystem access; compiling an in-memory source never resolves imports through
an ambient working directory.

`Scenario` defaults to fresh isolation. `fixture_id` and `app_revision`
identify inputs but do not prove that a server resets its data. The initial
fixture must be deterministic and side-effect free. Later reuse requires the
restoration contract in §9. A readiness selector means the application asserts
readiness by exposing that marker; mere document load does not make the
assertion true.

### 3.2. Explore a viewport space

An immutable strategy object describes the domain and its simplification rules.
It can serve several contracts without carrying mutable generator state.

```python
from gallus import BrowserViewPool, ViewportSpace

space = ViewportSpace(
    width=(320, 1920),
    height=(480, 1200),
    dpr=(1.0, 1.5, 2.0),
    breakpoints=(640, 768, 1024),
)

with BrowserViewPool(engine="chromium", workers=2) as pool:
    report = pool.verify(
        scenario=scenario,
        contract=contract,
        space=space,
        cases=200,
        seed=7,
    )
    report.write("artifacts/checkout")
    report.assert_passed()
```

`width` and `height` are inclusive integer CSS-pixel intervals. `dpr` is an
ordered finite set of positive device pixel ratios (DPRs). The strategy rejects
empty domains, non-finite values, and impossible constraints before execution.
`cases` counts generated exploration cases; mandatory breakpoint probes have
their own reported count and budget. The manifest records the strategy version,
generator version, seed, case order, and actual evaluated cases. A seed alone
is not a durable replay format.

`check` returns a `CaseResult`; `verify` returns a `RunReport` with case
counts, coverage information, omitted mandatory combinations, any
counterexample, and shrink termination reason. `assert_passed()` raises
`LayoutViolation`, `InconclusiveCheck`, or `RunError` according to §11. It is a
no-op only when every required check passed and no mandatory work remains. A
run containing both a violation and an infrastructure error retains both; its
aggregate status is `error` with the violation attached.

After inspecting a failed report, a separate follow-up test can replay its case:

```python
with BrowserViewPool(engine="chromium", workers=1) as pool:
    replay = pool.replay(
        report.counterexample, scenario=scenario, contract=contract
    )
    replay.assert_passed()  # Raises again if the saved violation reproduces.
```

Call `replay` only when `counterexample` exists. It restores the saved case,
checks environment compatibility, bypasses observation caches, and measures
again. A different build or unsupported record version causes an explicit
replay error rather than an apparent fix. Intentional replay against a changed
build requires an explicit override and records that comparison.

### 3.3. Native boundary

PyO3 exposes owned immutable configuration and bounded result objects. The Rust
core owns scheduling, generation, shrinking, and browser I/O; it does not call
Python once per generated scalar or predicate. Long native work detaches from
the Python interpreter where the selected PyO3 version permits it.[^2]

The first API is synchronous and context-managed. Context exit closes owned
sessions and child processes within a shutdown budget. An asynchronous facade
requires an explicit cancellation contract; it is not a prerequisite for
internal concurrency. Arbitrary Python callbacks inside the hot loop and a
Hypothesis strategy adapter remain deferred until a concrete consumer needs
them. Rust generation is a control and ownership choice; speed gains require
the measurements in §12.

## 4. Components and ownership

The compiler produces browser-independent data. The runner binds that data to a
case, asks the pool for observations, then evaluates pure predicates. Galen
runs in development conformance jobs, not inside a normal user's check.

| Component                | Responsibility and contract                                                                 | Failure boundary and reuse                                                                   |
| ------------------------ | ------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------- |
| Python facade            | Validate configuration; expose contracts, spaces, results, and resource scopes.             | Translate typed native errors; reuse PyO3 conversion and ownership facilities.               |
| Galen front end          | Preserve source spans, parse structure, expand supported forms, and lower typed predicates. | Reject unsupported syntax; use Logos tokens and Chumsky parsers with an indentation adapter. |
| Case strategy and runner | Generate valid cases; assign stable indices; select failures; shrink and replay.            | Bound work and retain failure signatures; reuse proptest strategy machinery.                 |
| Browser pool and driver  | Lease compatible sessions; establish state; execute a probe plan.                           | Quarantine uncertain state; adapt agent-browser's documented JSON commands.                  |
| Pure evaluator           | Combine resolved predicates with immutable observations.                                    | Report missing capabilities without false passes; no browser handles or I/O.                 |
| Conformance harness      | Compare recognition, normalized IR, and validation with pinned Galen.                       | Separate oracle errors from discrepancies; preserve corpus provenance.                       |
| Report writer            | Persist reproducible cases and bounded evidence.                                            | Explicit write errors and atomic manifest publication; no hidden network upload.             |

Table 3: Component ownership and reuse decisions.

Keep these responsibilities as modules until a demonstrated packaging boundary
justifies separate crates. A new abstraction needs a consuming slice and an
observable contract. Group implementation, fixtures, and diagnostics by
feature, such as dimension predicates, rather than building an independently
finished lexer, parser, evaluator, and pool in succession.

## 5. Galen front end and PEG

### 5.1. A declared compatibility profile

The delivered `galen-core-v1` subset admits one CSS ID selector and one integer
width assertion (§14). The wider target includes named sections, ordinary CSS
locators, `visible`, and absolute width/height ranges for the supported
ordinary-document measurement domain. The profile manifest records accepted
syntax, semantic features, DOM restrictions, the Galen revision, measurement
adapter revisions, and known limitations. Features enter that manifest only
after their slice's oracle and real-browser obligations pass.

Strict mode rejects a recognized but unimplemented feature with its source span
and profile name. Unknown text is a syntax error. Neither path silently drops a
predicate. A valid contract that selects no assertions cannot produce an
unqualified pass: the runner reports `inconclusive` with `no_assertions` unless
the caller explicitly allows an empty selection. This rule applies to future
runtime filtering. Today a source without an assertion fails compilation. A
valid width assertion whose target is absent fails when reliable evidence
establishes absence.

Galen's reader already separates indentation parsing, macro processing, and
post-processing.[^3] Gallus preserves that distinction. A structural parser
retains raw statement bodies, indentation, and source provenance. Supported
expansion binds variables and generates statements; primitive parsers then
consume expanded statements completely. Inactive branches, malformed text
inside them, tag filtering, and expansion order follow oracle evidence rather
than an assumed preprocessing model.

### 5.2. Illustrative peg(1) grammar

This fragment uses the `peg(1)` notation requested for the recovered grammar:
`<-` defines a rule, `/` orders alternatives, and `!.` requires end of input.
The utility generates C recognizers; Gallus's production implementation remains
Rust. A recognizer does not itself supply a property-test generator.[^4]

```peg
Dimension <- Axis HSpace1 Range HSpace0 End
Axis <- 'width' / 'height'
Range <- Bounds HSpace0 'px'
Bounds <- Comparison HSpace0 Number
        / Number HSpace1 'to' HSpace1 Number
        / Number
Comparison <- '>=' / '<=' / '>' / '<' / '~'
Number <- [0-9]+ ('.' [0-9]+)?
HSpace0 <- [ \t]*
HSpace1 <- [ \t]+
End <- !.
```

The input is one expanded predicate line after removal of structural
indentation and its newline. The fragment recognizes `width 240 to 720 px` and
`height >= 40px`, and rejects `width 240px trailing`. It deliberately omits
relative ranges, signed values, and the surrounding file grammar. Numeric
syntax does not settle range validity, tolerances, precision, or inclusivity;
the semantic oracle does. Ordered choice puts longer comparison operators
first. Required word spacing avoids accidentally recognizing `width240px`.

Develop the full recovered grammar alongside positive, negative, and ambiguous
examples from Galen. Record each mismatch as a minimized corpus case. The PEG
is an executable syntax reference when its recognizer is available, not an
invented language specification that overrides Galen's behaviour. The
`galen-core-v1` seed corpus records Galen quirks outside this illustrative
grammar, such as a missing `px` after `>` and text before the first digit, as
`quirk` cases. They are reported separately and do not change the grammar or
the profile.

### 5.3. Logos, Chumsky, and embedded languages

Logos provides tokenization; Chumsky composes parsers with explicit spans and
diagnostics.[^5][^6] An indentation-aware adapter supplies structure. Keep CSS
selectors, XPath expressions, quoted text, and JavaScript bodies as lexical
islands with dedicated boundaries. A universal Galen token stream would confuse
characters such as `#` in selectors with comments and destroy source fidelity.

Recovery may collect several diagnostics for an editor, but execution requires
a complete successful parse. Never lower a recovered partial tree as a passing
contract. Preserve source file, byte span, rule origin, and expansion stack so
a failure in generated text points back to the author's rule invocation.

Imports resolve only through explicit roots and a loader passed to compilation.
The loader detects cycles, records content hashes, and bounds depth and total
bytes. Static expansion may populate a compilation cache. Expansion that calls
page queries stays in the per-case binding stage and cannot reuse another
viewport's values.

## 6. Typed IR and observations

The IR is a domain contract, not a list of agent-browser commands. Distinguish
an unresolved `Program`, a case-bound `ResolvedContract`, a `ProbePlan`, an
immutable `ObservationSet`, and an evaluated result. The pool consumes a
`CasePlan` containing scenario identity, viewport/actions, capabilities, probe
plan, and budgets; it need not understand Galen syntax.

| Representation     | Required information                                                                                               | Invariant                                                                                     |
| ------------------ | ------------------------------------------------------------------------------------------------------------------ | --------------------------------------------------------------------------------------------- |
| `Program`          | Profile, source/import hashes, object definitions, typed predicates, guards, expansion nodes, spans                | No mutable browser or Python handles; unsupported constructs cannot masquerade as predicates. |
| `ResolvedContract` | Stable predicate IDs, bound objects/ranges, provenance, required capabilities                                      | Page-dependent values belong to this case and measurement epoch.                              |
| `ProbePlan`        | Deduplicated selectors, requested metrics, coordinate spaces, schema/probe versions                                | Selectors and scripts travel as data; one shared measurement can satisfy several predicates.  |
| `ObservationSet`   | Actual viewport/DPR, object presence and geometry, displayed state, scroll metrics, epoch, environment fingerprint | Missing, unsupported, non-finite, and failed readings remain distinguishable.                 |
| `CaseResult`       | Predicate outcomes, measured/expected values, source spans, case identity, evidence links                          | A result states which observations justify it and which checks remain unresolved.             |

Table 4: Data contracts between compilation and execution.

An illustrative serialized predicate retains bounds and their meaning:

```json
{
  "schema": "gallus.ir/1",
  "profile": "galen-core-v1",
  "id": "checkout.width",
  "kind": "dimension",
  "object": "checkout",
  "axis": "width",
  "range": {
    "lower": "240",
    "upper": "720",
    "lower_inclusive": true,
    "upper_inclusive": true,
    "unit": "css_px"
  },
  "source": {"file": "checkout.gspec", "line": 7},
  "expansion": []
}
```

This is a design example, not an existing file format. Decimal strings preserve
source precision; the compatibility profile defines conversion and rounding
against Galen's observed semantics. Native observations retain subpixel browser
measurements, while compatibility adapters apply the pinned Galen/WebDriver
measurement rules. Do not silently apply a universal epsilon or use device
pixels where a predicate requires CSS pixels.

IR variants carry all semantic switches. For example, a later `inside` variant
must retain full versus `partly` containment, sides, reference object, ranges,
and coordinate space. Relative ranges retain their reference object and axis
until binding. `visible` retains Galen semantics; a stronger Gallus predicate
uses a distinct variant. These fields participate in semantic equality and
cache keys even when an example happens to omit their optional syntax.

Pure predicates share a synchronous read-only observation pass. The script
deduplicates queries, reads metrics without interleaving writes, and returns a
bounded value. This narrows inconsistency but does not freeze animations,
compositing, or every browser subsystem. Asynchronous probes declare their own
epoch and stability requirements; the evaluator never joins unrelated epochs
without an explicit consistency rule.

Page-dependent binding holds the same lease throughout a bounded sequence:
collect initial query inputs, expand/lower, request any newly required probes,
then revalidate the inputs and geometry on which the binding depended. Retain
dependency identities between rounds and enforce both round and expansion
limits. If relevant values change, discard the entire binding/observation set
and retry from scenario readiness within the case's retry and time budgets.
Failure to obtain a stable set yields `inconclusive` with `unstable_binding`.
Never combine earlier-round measurements with a later binding merely because
their selectors match. This protocol assumes the fixture's declared stability;
it does not create an atomic snapshot of arbitrary page JavaScript.

## 7. Galen conformance oracle

### 7.1. Two independent oracle questions

Pin Galen to `6c7dc1f11d097e6aa49c45d6a77ee688741657a4` for the initial
harness.[^3][^7] The executable form of that pin is
`com.galenframework:galen-core:2.4.4` from Maven Central: the commit is the
release plugin's next-iteration step one commit after tag `galen-2.4.4`, and
the comparison shows only `pom.xml` version fields changed. Record the Java
runtime, dependency lock or resolved dependency manifest, configuration,
locale, properties, section filters, and adapter revision. Update the pin only
through a reviewed corpus change. Java is a development dependency for oracle
execution, not a runtime dependency of the normal Python library. The harness,
its two tiers, and the corpus format are recorded in
[ADR 0001](adrs/adr-0001-galen-oracle-harness.md).

| Oracle                 | Inputs and comparison                                                                                                                                         | Discrepancy it detects                                                                                          |
| ---------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------- |
| Syntax                 | Same source, imports, properties, section selection, and required expansion context; compare acceptance and supported normalized structure.                   | Wrong indentation, precedence, token boundaries, trailing input, or feature admission.                          |
| IR semantics           | Normalize Galen's resulting `PageSpec` and specs independently; compare them with Gallus IR, then evaluate both against the same canonical page observations. | Lost flags, wrong bounds/units, wrong references, expansion order, missing predicates, or incorrect evaluation. |
| Browser correspondence | Run controlled real-page fixtures through pinned Galen/Selenium and Gallus measurement adapters.                                                              | A pure evaluator agrees while DOM geometry, presence, or displayed-state collection differs.                    |

Table 5: Galen's syntax and semantic authority, plus the measurement boundary.

Galen has validation tests that construct a `PageValidation` over a mocked page
and compare structured results.[^7] Reuse that seam for a Java oracle adapter.
Its canonical observation adapter must implement every page operation exercised
by an advertised feature; upstream mocks with stubbed methods are not a
complete page snapshot protocol. Keep unsupported operations explicit.

Normalize only incidental differences such as generated identifiers, map order,
or unstable prose. Preserve object selection, predicate order where observable,
range flags, units, special-object meaning, warnings, error category, and
failure geometry. A normalized structure comparison supplements behavioural
checks; it cannot replace pass/fail comparisons at distinguishing boundaries.

For `width 240 to 720 px`, supply present/displayed observations at widths 239,
240, 720, and 721, then missing and non-displayed objects. Derive expected
results from the pinned oracle. Include an intentionally exclusive upper-bound
evaluator as a negative control: the 720 case must expose it. This demonstrates
that the semantic harness can reject a plausible wrong IR interpretation.

### 7.2. Corpus and guided implementation

Seed the corpus from upstream `.gspec` fixtures, parser tests, and validation
data; preserve licences and per-case origin. Add small synthetic observations,
grammar-generated sources, malformed mutations, and real HTML fixtures.
Partition by feature and outcome, not just filename. Keep held-out cases that
implementation agents cannot edit to make their patch pass.

Each corpus record carries source/input hashes, feature tags, environment,
oracle pin, normalized output, outcome, and provenance. The harness
distinguishes these inconclusive outcomes: `oracle_unavailable` (no runnable
Java or oracle build), `oracle_timeout`, `oracle_crash` (the child ended before
answering), `pin_mismatch` (identity differs from the manifest),
`oracle_exception` (Galen raised something other than a syntax error),
`unsupported_operation` (the page double was asked for something it does not
model), and `protocol_violation` (a response line is not a well-formed answer).
None is a negative syntax example or proof that Gallus passed. Quarantine
unstable inputs with an explanation.

An implementation swarm takes one end-to-end feature slice at a time. One agent
implements the compiler/evaluator path, another generates distinguishing cases,
and an independent reviewer checks normalization and withheld cases. Merge only
when the new feature's evidence passes and all previously supported feature
families retain their results. Minimize every differential failure before
turning it into a regression fixture.

Report separate recognition, rejection, structural, semantic, and real-browser
agreement counts, with their eligible denominators. A single hill-climbing
score invites accepting everything, rejecting difficult inputs, or dropping
predicates. The corpus is a ratchet against regression; growing it supplies new
evidence rather than a claim of complete language equivalence.

## 8. Viewport strategies and shrinking

### 8.1. Domain-aware generation

`ViewportSpace` describes valid values and useful exploration structure. Its
native strategy combines broad sampling with interval endpoints, aspect-ratio
extremes, named viewport examples, previous failures, and breakpoint
neighbourhoods. Constraint-aware construction keeps correlated dimensions
valid; rejection filtering is a bounded fallback with an exhaustion diagnostic.

For each declared width breakpoint `b`, the mandatory schedule uses `b - 1`,
`b`, and `b + 1` within the width domain, at the minimum, midpoint, and maximum
height and each declared DPR. Evaluate each mandated combination against the
declared constraints before execution. An invalid combination never runs: it is
omitted from the schedule and recorded in the `RunReport` and manifest with its
originating breakpoint, width, height, and DPR. Omission is reported, never
treated as a satisfied probe; a breakpoint whose combinations are all omitted
produces an explicit diagnostic. Every valid mandatory combination remains
required. A constraint that excludes only some combinations does not make the
domain impossible; the domain is rejected before execution only when no value
satisfies it. Deduplicate the surviving cases and report the valid and omitted
counts separately. Explicit capacity limits reject an oversized valid mandatory
schedule rather than silently sampling it away. Extra random cases supplement
this finite schedule; neither schedule establishes that all CSS breakpoints
were found.

CSS dimensions and DPR are independent axes. DPR changes do not stand in for
desktop page zoom, pinch zoom, text scaling, mobile emulation, or
operating-system display scaling. The first backend accepts layout viewport
dimensions and DPR; other axes require explicit backend capabilities and
separate fixtures. The runner records observed dimensions and DPR after
configuration, because a requested size alone is not evidence of the browser
state.[^8]

### 8.2. Native generation and deterministic scheduling

Use proptest's `Strategy`/`ValueTree` model for domain generation and
shrinking; its `current`, `simplify`, and `complicate` operations carry shrink
state.[^9] The strategy description is immutable; each exploration or shrink
session owns its own generator/value-tree state. Python receives cases and
reports in batches, not scalar foreign-function calls.

A single synchronous property callback does not automatically occupy every
browser worker. The runner generates indexed independent cases, admits a
bounded window to the pool, and records results by index. It chooses the
lowest-index confirmed failing case from the admitted window after earlier
cases finish or report their errors. Scheduling must not select whichever
failure happens to return fastest. Shrink one chosen failure through a
controlled sequence; parallel exploration and serial shrinking have different
scheduling needs.

An earlier error does not count as a passing case while searching for the first
failure. The report retains partial coverage and uses the aggregate rules in
§11. The manifest records actual scheduling and completion order for diagnosis;
case identity does not depend on worker assignment.

### 8.3. Semantic shrinking and a worked counterexample

Shrinking asks for a simpler reproducing case within the declared domain. Its
default ordering favours fewer scenario actions, then earlier configured DPRs,
then dimensions nearer the domain's minimum width and height. For the initial
viewport-only strategy, the action count is fixed. The strategy records this
ordering in the report; it does not imply visual or physical device simplicity.

Keep a failure signature containing predicate identity, bound object identity,
violation class, and profile. Accept a candidate only when it satisfies the
domain and reproduces that signature on a fresh measurement. A timeout, missing
capability, different predicate failure, or changed object binding cannot stand
in for the original violation. The driver implements `simplify`/`complicate`
faithfully and retains the last independently confirmed failure.

The strategy also constructs a shrink tree from any validated concrete case,
with `current()` initially equal to that case. Mandatory probes, explicit
examples, and replayed failures need this route because they may not originate
in random generation. Never regenerate the chosen failure from a seed to obtain
its shrink state.

Suppose a fixture gives `#checkout` a fixed width of 780 CSS pixels at layout
widths 768 through 799, and a width of 640 elsewhere. The contract's upper
bound is 720. The following trace is hypothetical and illustrates retained
evidence; it is not a benchmark or an executed result.

| Stage                | Width × height; DPR | Observation and decision                                       |
| -------------------- | ------------------- | -------------------------------------------------------------- |
| Exploration          | 790 × 1100; 2       | Width 780 violates the same `checkout.width` predicate.        |
| Simpler DPR          | 790 × 1100; 1       | Failure persists; retain candidate.                            |
| Simpler height       | 790 × 480; 1        | Failure persists; retain candidate.                            |
| Smaller width        | 320 × 480; 1        | Width 640 passes; reject candidate, retaining the failure.     |
| Breakpoint candidate | 768 × 480; 1        | Width 780 fails; retain candidate.                             |
| Adjacent probe       | 767 × 480; 1        | Width 640 passes; record boundary evidence.                    |
| Independent replay   | 768 × 480; 1        | Recreate the scenario, bypass caches, and confirm the failure. |

Table 6: A possible shrink trace for a controlled responsive failure island.

The fixture's definition makes 768 its smallest failing width. Gallus
ordinarily reports a locally minimal or budget-bounded result under its shrink
ordering, not a global minimum. Responsive failure regions need not be
monotone: width 800 passes again here. Boundary localization is a separate
exploration operation; binary search over the whole domain cannot establish
every failure interval.

Stateful scenarios retain the ordered sequence that produced the failure.
Resizing a live page and loading directly at the same dimensions are different
cases. A later sequence shrinker must preserve required setup and replay the
whole candidate sequence. Until that capability exists, preserve history intact
and shrink only the supported dimensions. Unstable replay yields shrink status
`unstable`; budget exhaustion yields `budget_exhausted`, retaining the best
confirmed case in both situations.

## 9. Browser pool and execution

### 9.1. Agent-browser integration

The inspected agent-browser revision is
`f5457eab66a1f086deb6a0052bad0df7003a9b96`, CLI version `0.45.0`. Its runtime
is native Rust, and the inspected crate provides no public Rust library target.
Gallus therefore wraps a process/protocol adapter rather than importing an
imaginary `agent_browser::Browser` API.[^10]

Start with the documented `batch --json --bail` command and JSON arrays of
argument arrays on standard input. Avoid shell interpolation. Parse every
command result, including partial success and structured errors. A batch sends
individual daemon commands sequentially; it is not an atomic transaction and
does not roll back earlier commands when a later command fails.[^11]

One Gallus pool slot initially owns one named agent-browser session, its
daemon, one browser process tree, and one active target. The inspected daemon
serializes commands while holding its state lock across command execution. Tabs
inside that daemon do not create independently executing workers.[^12] Owned
sessions give the required isolation baseline; sessions attached to a shared
browser through the Chrome DevTools Protocol (CDP) separate tab selection
rather than storage. The first backend uses Chromium deliberately; other
agent-browser engines do not automatically become supported Gallus
backends.[^13]

Use one coarse driver exchange per setup/measurement stage and one batched
read-only probe script for ordinary predicates. Dynamic expansion may require
several bounded query stages. A persistent private daemon socket adapter is an
optional optimization only after the public protocol establishes correctness
and measurement shows process overhead matters. Pin and contract-test any
private protocol then; do not make it a prerequisite for the first slice.

### 9.2. Exclusive leases and case establishment

Hold a slot lease across configuration, scenario restoration, actions,
readiness, measurement, and failure evidence capture. Only the lease holder can
issue commands to its session. Each lease has a generation number; stale
completions cannot release or mutate a recycled slot.

| State       | Entry and permitted transition                                       | Required evidence                                        |
| ----------- | -------------------------------------------------------------------- | -------------------------------------------------------- |
| Idle        | Compatible slot may become leased.                                   | Previous case completed verified cleanup.                |
| Leased      | Configure, establish scenario, await readiness, then measure.        | Current generation owns every command.                   |
| Capturing   | Retain lease while collecting failure evidence.                      | Evidence belongs to the measured case and epoch.         |
| Resetting   | Restore a certified fixture or close a fresh session.                | Reset completed; observed state matches the next policy. |
| Quarantined | Enter after timeout, cancellation ambiguity, crash, or failed reset. | No new lease; terminate or replace the process tree.     |
| Closed      | Terminal state for an owned session.                                 | Cleanup completed or an explicit cleanup error remains.  |

Table 7: Slot lifecycle and ownership obligations.

Fresh isolation creates a clean browser profile/session for each independent
case and destroys it afterwards. The first pool is therefore a bounded
scheduler, not a claim of warm-render savings. The later reuse slice keeps a
session only when the fixture provider implements a documented reset operation
and verifies its postconditions, including application data, storage, service
workers, history, scroll, focus, and relevant in-memory state.

Gallus creates unique session/profile identities and supplies controlled driver
configuration and environment. Disable inherited profile, saved-state, and
automatic restore settings for fresh cases. A unique session name establishes
ownership; it does not itself establish clean application state.

A reload, a cookie clear, or a matching URL alone does not establish that
contract. If reset cannot establish the declared state, recreate the slot or
return an error. A resize journey is an explicit scenario with recorded
history, not a shortcut for independent cold-load cases. Pooling can avoid
browser startup and repeated preparation; every distinct viewport still
requires the browser to process its layout changes.

Always configure width, height, and DPR together. The inspected adapter makes
DPR mutable and defaults omitted scale to 1. Its viewport operation also
adjusts the containing window, another reason to avoid assuming shared-tab
independence. Verify `innerWidth`, `innerHeight`, `devicePixelRatio`, scroll
offsets, and the requested emulation mode before accepting observations.[^14]

Readiness combines the application marker with declared font/image completion
and bounded geometry stability when a predicate needs them. A network-idle
heuristic is not the universal readiness contract. Record timeouts as errors
with the incomplete readiness condition. Freeze or disable animations only when
the scenario declares that policy; changing it changes case identity.

### 9.3. Resource and cache identities

| Identity                     | Includes                                                                                                                                       | Purpose                                                          |
| ---------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------- |
| Resource compatibility       | Browser build/engine, launch flags, executable, profile isolation, backend capability version                                                  | Decide whether a slot can run a case.                            |
| Case identity                | Application/fixture revision, initial state, viewport/DPR, emulation, locale, fonts, clock policy, ordered actions, scroll/focus, reset policy | Decide which experiment the runner performs.                     |
| Contract evaluation identity | Case identity plus contract content hash, profile, and evaluation schema                                                                       | Identify the result of applying a particular contract to a case. |
| Observation identity         | Case identity, environment fingerprint, probe/schema versions, metric coverage, relevant binding inputs                                        | Decide whether immutable measurements can satisfy a request.     |

Table 8: Identities that must remain separate.

DPR belongs in case and observation identity even when a slot can change it.
Logical equality of cases does not prove their repeatability. Observation
caching starts disabled and requires a fixture's deterministic-state contract.
Store only completed immutable observations in a bounded least-recently-used
cache; deduplicate concurrent requests for the exact same key. Infrastructure
errors never become reusable passing observations.

Do not rerun the browser for every invariant. Deduplicate selectors and collect
the union of required metrics once per compatible observation epoch. Different
contracts may reuse measurements only when their probe coverage and binding
requirements match. Final counterexample confirmation always bypasses this
cache.

## 10. Predicate semantics

Width already uses displayed state. Compare it with Selenium before admitting
`visible`. Keep the ready marker independent of the target so a missing or
hidden target cannot turn into a readiness timeout. Compare selection, state,
geometry where available, and verdict separately for the cases below. Restrict
the advertised domain wherever disagreement remains.

The current two box readings sample geometry. They cannot establish node
identity or continuous stability. Replace a target between probes with one of
equal size but different displayed state. If mixed observations can pass,
capture the necessary facts together or report inconclusive evidence.

Compare a centred 720 px box at 1280 and 1281 px viewport widths. The latter
can place its left edge at 280.5 px. Include a percentage track producing a
fractional width. Relax whole-rectangle admission only if reference evidence
shows that an unrelated fractional coordinate leaves the predicate valid. Keep
unsupported required measurements inconclusive. For height, reuse the interval
classifier and its proof where the premises hold. Use unequal axes to expose an
incorrect choice of measurement.

Visibility is several separate questions. Galen-compatible predicates preserve
the oracle's meanings; Gallus extensions receive explicit names and a versioned
extension namespace. The proposed Python extension builder is
`contract.with_assertions(...)`, producing a new contract. Its initial forms
include `inside_viewport(object, space="layout")`,
`no_horizontal_overflow(object, tolerance_px=0)`, and
`receives_pointer_at(object, points="centre-and-corners")`. These helpers are
planned for the extension slice and lower to distinct IR variants.

| Predicate                | Required observation and meaning                                                                       | Limitation                                                                            |
| ------------------------ | ------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------- |
| Galen `visible`          | Match the pinned Galen/Selenium displayed-state semantics.                                             | Does not imply viewport containment or absence of an overlapping element.             |
| `inside_viewport`        | Compare required element fragments with the declared layout or visual viewport.                        | Clipping ancestors and occluders need separate checks.                                |
| `no_horizontal_overflow` | Check `scrollWidth <= clientWidth + tolerance_px` for the declared element or document scrolling root. | A border-box width check or `overflow: hidden` alone does not show that content fits. |
| `receives_pointer_at`    | Hit-test the declared sample points, accepting the target or an allowed descendant.                    | Finite samples do not prove reachability over the entire area.                        |
| Visual occlusion         | Requires an explicit rendering/visibility method and coverage guarantee.                               | General pixel-accurate occlusion remains deferred.                                    |

Table 9: Distinct assertions and their evidence boundaries.

Galen's Selenium page element delegates displayed state to WebDriver;
agent-browser has its own visibility helper. Equivalence needs the browser
correspondence fixtures in §7, including absent elements, hidden ancestors,
opacity, clipping, and offscreen elements.[^15] Implement or reuse a pinned
compatible probe only after those fixtures pass. Unsupported frames, shadow
trees, SVG, transforms, or fragmented inline geometry produce an explicit
capability result until their measurement contract exists.

CSSOM View defines geometry and hit-testing operations, including exclusions
from hit testing.[^16] An opaque `pointer-events: none` overlay can obscure a
target while hit tests still reach it; a transparent overlay can intercept
input. No assertion may relabel sampled hit testing as visual occlusion.
Likewise, a real click can scroll or mutate a page, so it is not a pure
observation probe.

“No horizontal overflow above 768 CSS pixels” is a guarded predicate over the
case's observed layout width. The guard is strictly greater than 768 CSS
pixels: 768 itself and narrower widths are skipped, and every skipped assertion
is reported separately. The extension slice must represent that guard
explicitly. It must not infer the condition from a test name or hide an empty
assertion set as a successful run.

## 11. Budgets, failures, and artefacts

### 11.1. Bounded work and scripting

The following bounds are targets. An interrupted Python check now cancels the
in-flight native case promptly and attaches the latest validated partial
`CaseResult` to `RunCancelled`; the readiness wait and probe process groups are
terminated through a per-invocation cancellation token, while cleanup continues
in the native supervisor and holds admission until verified. The caller's
deadline starts before dispatch or registration, so dispatch and registration
time count against the whole-case budget, and the supervisor shares that
original start instant rather than restarting its clock. An expired dispatch or
lease acquisition is rejected with a `dispatch`-phase timeout before any
measurement stage launches; when a lease was already acquired, cleanup still
runs its verified survivor scan and directory removals without spawning a close
child. Each measurement stage carries the same absolute case deadline past
command encoding and tracing into the system runner, so a delayed stage launch
is rejected without spawning a child and a lease whose stage never launched
gets verified cleanup without a graceful close. The system runner checks
cancellation and the absolute deadline immediately before spawning as well as
at launch entry, and anchors both its stdin handoff and child waits to the
original launch instant capped by the absolute deadline, so setup delay cannot
grant a fresh wait budget; it rejects a zero-budget command before spawning a
child, with cancellation still outranking timeout. Scheduling and the OS spawn
are not atomic, so the pre-spawn check bounds the interval between observation
and child start rather than eliminating it. A deadline expiry returns pending
cleanup with the supervisor still owning the slot and records the caller's
measured elapsed wait; completion that wins the race returns the final result
without an expiry event. A cleanup that fails verification withholds
process-wide browser admission, so a fresh adapter cannot overlap a possibly
live tree; a clean survivor rescan makes a close, removal, or termination
failure ownership-verified and releases admission. An unexpected supervisor
panic fails closed the same way: a lease-owning panic keeps the slot
quarantined, preserves the pending cleanup record for pool closure, and
releases the slot and admission before telemetry runs, withholding admission
when ownership is unverified; a panic before lease ownership releases admission
without an unverified cleanup record. The outer supervisor guard also covers
entering the inherited caller span, so a tracing subscriber panicking on span
entry still publishes a terminal outcome and releases waiters. The process
runner likewise catches a tracing callback panic while emitting the batch start
event, terminating and reaping the direct child before resuming the unwind so
telemetry cannot leave an unreaped process; if the reap grace expires or the
wait fails, the teardown failure retains the unreaped handle and hands it to a
detached reaper rather than dropping it. A refused reaper start recomputes
remaining grace at the wait boundary, a deferred wait that does not confirm the
reap retains it too, and `process_retention.rs` keeps polling retained children
through a retry worker or a persistent process-wide reaping owner until reaped.
The runner establishes that owner before launching a child and rejects the
launch if the owner cannot start, so a later refusal to start a retry worker
cannot leave the child without an independent poller. Teardown neither blocks
past its deadline nor reports a reap that was not confirmed. Recursive
directory removal and synchronous termination commands remain the accepted
non-interruptible residual in
[issue #25](https://github.com/leynos/gallus/issues/25); the caller-observed
whole-case budget is bounded, but cleanup already started can still finish
after the deadline.

Every run has a single resource budget shared by all workers. Bound active
browser process trees, pending cases, import bytes/depth, expanded nodes,
page-query rounds, observation bytes, evidence bytes, cache bytes, case time,
shrink attempts/time, total run time, and shutdown time. Reject configurations
whose mandatory probes cannot fit their explicit case budget.

The implementation slice chooses finite defaults and records them before its
acceptance experiment; no unmeasured performance number in this document acts
as a service-level promise. `workers` is a maximum, not an instruction to spawn
that many browsers regardless of memory. Multiple test runners must share or
partition a run-wide limit rather than multiply independent pool defaults.

Deadline accounting includes queueing, setup, readiness, measurement, evidence,
and cleanup. A timed-out command may still run in the daemon. Quarantine its
slot, terminate or replace it, and await bounded cleanup before granting
another lease. Cancelled work preserves the last confirmed counterexample and
records incomplete coverage. The synchronous Python call returns promptly with
`RunCancelled`, a `KeyboardInterrupt` subclass, without waiting for
supervisor-owned cleanup. When a lease established a partial case, the
exception's `report` attribute exposes the latest validated partial
`CaseResult`; before lease evidence exists it raises `RunCancelled` without a
report or an invented session. This `check()` case result is distinct from a
future run-level `RunReport`. The detached supervisor continues bounded cleanup
and verified survivor inspection, quarantining the slot and withholding
admission if verification fails. The run's recorded report marks cancellation
as an execution error, retains established violations, and never claims
complete coverage. An eventual asynchronous facade must specify equivalent
retrieval alongside its cancellation mechanism before it becomes public.

Declarative expansion is the default language path. Any later JavaScript
support must distinguish spec-evaluation JavaScript from scripts executed in a
page. Page-dependent expansion receives a narrow query capability, not
arbitrary browser handles. Run the spec evaluator in an isolated worker with
bounded input, output, execution time, and expansion/query counts. Imports use
explicit roots; host filesystem, network, Java classes, and ambient process
access remain absent.

The JavaScript engine and exact supported API remain an evidence-gated decision
in §13. Compatibility with Galen's embedded runtime cannot be inferred from
support for JavaScript syntax. If the bounded profile cannot support a required
script, report `UnsupportedFeature`; do not silently grant host capabilities or
expand the project into a general Galen test-runner replacement.

### 11.2. Result algebra

| State          | Meaning                                                                                                 | Python assertion behaviour                                                                   |
| -------------- | ------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------- |
| `passed`       | All required selected predicates passed on valid observations, and mandatory work completed.            | `assert_passed()` returns.                                                                   |
| `failed`       | A valid observation establishes at least one contract violation.                                        | Raise `LayoutViolation` with predicate, case, and evidence.                                  |
| `inconclusive` | A required capability or stable observation is unavailable, or selection is empty without permission.   | Raise `InconclusiveCheck` with a reason such as `unsupported_capability` or `no_assertions`. |
| `error`        | Transport, readiness, reset, parsing of a backend response, or another infrastructure operation failed. | Raise `RunError`; retain any independently established violations.                           |

Table 10: Result states that cannot collapse into booleans.

Known compile/configuration errors raise typed exceptions before the run;
`UnsupportedFeature` identifies a recognized construct outside the selected
profile. At runtime, an unavailable backend capability is inconclusive. A
missing required element is a measured domain fact and follows the predicate's
semantics, not the infrastructure-error path.

Aggregate precedence is `error`, then `inconclusive`, then `failed`, then
`passed`, with all subordinate results retained. Cancellation is a control-flow
outcome, not a fifth successful result. Shrink status independently records
`complete`, `budget_exhausted`, or `unstable`; `complete` means the configured
search stopped under its ordering, not that a global minimum was proved.

### 11.3. Replay and evidence

`RunReport.write(path)` writes a bounded JSON manifest, contract/source hashes,
the selected concrete case, ordered scenario actions, observations, omitted
mandatory combinations and their exclusion reasons, failure signature, shrink
trace, and optional screenshots. Record browser/adapter builds, OS,
font/environment fingerprint, actual viewport/DPR, fixture/application
identity, readiness/reset policies, strategy versions, budgets, and termination
reasons. Include referenced fixture restoration instructions; never embed live
handles or claim that a URL captures application state.

Write evidence to temporary files and publish the manifest only after required
files succeed. A partial write returns a typed persistence error and identifies
any retained partial directory. Screenshots belong to the still-leased failing
state or a freshly verified replay. Never release a page and later attach a
screenshot of whatever its next borrower happened to render.

Reports redact credentials and configured sensitive fields. Logs expose case
IDs, queue time, setup/readiness/probe time, shrink count, cache decisions, and
quarantine/cleanup events. Libraries emit bounded structured telemetry without
installing a global subscriber or exporting data on the caller's behalf.

The 1.1.2 browser adapter implements the tracing and metrics parts of that
surface. Spans cover each case, staged batch, probe and cleanup, and bounded
events record lease acquisition and failure, stage start and outcome, batch and
cleanup outcome, busy rejection, quarantine entry, survivor-scan failures,
cancellation requests, stage-boundary cancellations, pending wait expiry,
capped close timeouts, unverified-cleanup admission withholding, and supervisor
spawn failures. Batch start events are emitted only after confirmed stdin
handoff, so a failed handoff cannot report a started batch. Cancellation and
stage-boundary events carry the bounded `phase` when applicable and
`category = "cancelled"`; pending expiry carries `category = "cleanup_pending"`
and the caller's measured `elapsed_ms`; spawn failure carries
`category = "spawn"`; unverified cleanup carries
`category = "unverified_cleanup"`. Survivor warnings carry the adapter identity
and lease generation, including scan failures and surviving owned processes.
Each event carries the adapter identity and lease generation where one exists;
command arguments, page content and free-form error text stay out of the
fields. Python pool close and drop wait events log `operation`,
`outstanding_runs`, and `elapsed_ms` without case content, with completion
logged at info when runs were outstanding; closed-pool check rejections log
`operation = "check"` and `category = "pool_closed"`. An interrupted Python
check logs the dispatch-to-interrupt `elapsed_ms` and the cancellation-to-return
`cancellation_return_ms`. Metrics are `gallus.browser.case.outcomes`,
`gallus.browser.quarantine`, `gallus.browser.busy`,
`gallus.browser.survivor_scan.failures`, `gallus.browser.case.pending_expired`
(category `cleanup_pending`), `gallus.browser.case.cancellation_requests`, and
`gallus.browser.case.start_failures` (category `spawn`), plus the
`gallus.browser.{case,batch,cleanup}.duration_ms` and
`gallus.browser.case.pending_wait_ms` histograms and the
`gallus.browser.case.outstanding_supervisors` gauge, labelled only by the
bounded category or phase. `CaseRun` waits and expiry observations are
read-only and return a `WaitOutcome` carrying the observed expiry interval;
callers report cancellation requests and pending expiry through
`CaseRunObserver` and render results with `render_case_result` at the caller
edge. The Python pool and cancellation wait share an injected monotonic clock.
The outstanding-supervisor gauge handle is resolved once at registration and
reused for the matching decrement on drop, so registration and drop reach the
same recorder across threads and a later-installed recorder cannot observe an
unmatched decrement. The gauge is updated by +1 and -1 on the same registration
and drop paths that own each adapter's outstanding count under the lock `drain`
waits on, so every adapter contributes to one aggregate. The library installs
neither a subscriber nor a metrics recorder. Caller-visible phase timing in the
result remains with the fixed-case result and lifecycle contract in 1.2.2.

## 12. Verification and performance

### 12.1. Obligations and negative controls

Each obligation needs a reachable positive witness and a plausible wrong
implementation that its checks reject. The table describes intended evidence.
§14 records the subset exercised. Include an accepted complete page for each
new syntax form alongside distinguishing negative cases. Keep production
compiler and evaluator denominators separate from harness totals.

The current storage sentinel is an isolation witness. Move it into the fixture
before distribution so ordinary checks need no access to test storage. For
example, let leaked state change the next page’s width. Confirm that
intentional session reuse exposes the change and fresh execution removes it.

| ID  | Property and method                                                                                                         | Negative control and discharge condition                                                                                                                                                             | Boundary                                                                           |
| --- | --------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------- |
| V1  | Differential syntax corpus: full consumption and explicit feature admission, linked to R1/R3.                               | Trailing garbage, indentation changes, and unsupported predicates cannot become accepted empty contracts. All eligible profile cases agree with Galen.                                               | Only the declared grammar/profile and corpus.                                      |
| V2  | Compare independently normalized IR and pure validation on shared observations, linked to R3.                               | Flip an inclusive bound, discard `partly`, or change an axis; a distinguishing witness must fail. Every advertised variant has positive and negative oracle cases.                                   | Galen's pinned semantics, not an independent proof of ideal layout intent.         |
| V3  | Live fixture correspondence plus predicate-specific probes, linked to R1/R3/R5.                                             | Hidden ancestors, missing elements, transparent interception, and opaque non-intercepting overlays reject false equivalence claims. Advertised measurement capabilities agree on the fixture matrix. | Pinned browser, fonts, DOM domain, and adapter; visual occlusion remains separate. |
| V4  | Generate valid cases and exercise shrink state transitions, linked to R2.                                                   | Out-of-domain candidates, inability to restore a rejected simplification, and switching failure signatures must fail checks. Saved cases reproduce without the generator.                            | Bounds and local minimality, not exhaustive viewport coverage.                     |
| V5  | Exercise the pool's shared transition logic with generated operation/failure sequences, linked to R4/R5.                    | Late completions, cancelled resets, and poisoned-slot reuse must not create two active leases or return contaminated state. Repeat against the real adapter.                                         | Model assumptions about process termination require integration evidence.          |
| V6  | Reproduce retained failures after independent restoration, linked to R2/R5.                                                 | Disable cache and alter a fixture revision: genuine replay works, mismatch rejects. Screenshot/manifest case identities agree.                                                                       | External fixture availability and captured environment remain premises.            |
| V7  | Compare fresh execution, warm verified reset, cache hits, and bounded concurrency on the same indexed corpus, linked to R4. | Inject state leakage and ensure the comparison detects it before counting throughput. Record correctness, latency distributions, and whole browser-tree memory.                                      | Measured workloads and environment only.                                           |

Table 11: Planned verification obligations and their limits.

Use the same pure pool transition function in production and generated
lifecycle checks; a separately transcribed model can validate itself while
missing a code defect. Begin with bounded generated operation sequences, then
add bounded model checking only if an unresolved concurrency property justifies
it. Neither a successful test process nor an empty set of eligible fixtures
discharges an obligation.

### 12.1.1 Carried-forward range proof sketch

The 1.1.1 harness uses a test-only integer model; roadmap 1.1.2 replaces it
with the production evaluator. The statements below are hypotheses for that
evaluator's proof obligations, not commitments to a decomposition.

```plaintext
MODEL   A bound is a pair (value: int, precision: nat) denoting the rational
        value / 10^precision. A range has optional lower and upper bounds, each
        inclusive or exclusive.
REP     The executable bound type refines MODEL: its fields are machine
        integers, and every operation's result equals the MODEL result
        provided no intermediate value overflows. No-overflow is an explicit
        precondition, discharged by a checked constructor.
SPEC    holds(range, m) == every present bound b satisfies cmp(b, q(m, b)),
        where q(m, b) is the measurement m scaled by 10^precision(b) and
        truncated toward zero. Each bound uses its own precision.
PRE     lo <= hi for a two-bound range; the fate of lo > hi must be decided.
L-incl  With integer m and precision 0, holds(lo to hi, m) <==>
        lo <= m && m <= hi.
L-trunc q is monotone in m, and holds depends on m only through q.
L-mut   An evaluator differing only by an exclusive upper bound differs from
        SPEC exactly when q(m, upper) == value(upper).
L-apx   ~ n with tolerance d equals (n - d) to (n + d), expressed at n's
        precision.
```

Galen scales in double-precision floating point before truncating to an `int`,
so 1.1.2 must first decide from oracle evidence the measurement domain over
which an exact rational model and Galen's floating computation agree. No
`assume`, `admit`, or trusted proof body is introduced before that milestone.

The 1.1.2 implementation resolves the integer part of that question. The live
oracle accepts inclusive integer bounds from zero through 2,147,483,647 and
rejects 2,147,483,648 while parsing. The production kernel therefore admits
only zero-precision, inclusive values in that range; fractional and approximate
forms stay outside the evaluated domain and are excluded rather than rounded.
`make verify-width` runs Verus over a generated file whose executable bodies
are copied verbatim from `src/width.rs`. It reports 14 verified obligations
covering the checked constructors, the classifier refinement to the independent
interval model, the inclusive/exclusive-upper distinction, positive violation
distances, and partition totality.
[ADR 0002](adrs/adr-0002-width-profile-proof-and-browser-ownership.md) records
the linkage and its limits.

Cross-product risks include viewport/DPR, fresh/reset/history modes, presence
and displayed state, static/dynamic expansion, cancellation phase, and cache
hit/miss. Exercise full combinations for small semantic partitions and selected
pairwise combinations for larger environments, plus explicit high-risk triples
such as cancellation during reset with a late response. Record omitted domains
in the capability matrix rather than labelling them covered.

### 12.2. Performance experiments

Start with repeated installed Python checks on the responsive fixture. Set a
workload and resource ceiling first. Record elapsed time, completed and
inconclusive counts, peak browser process-tree memory, cleanup failures, and
survivors in the execution record. Use that cost to bound the first search.

If fresh execution suffices, defer concurrency and restoration. Otherwise try
bounded fresh workers where memory permits. Consider restoration only when
startup remains a material cost. Require repeated equivalent observations
before prototyping a cache. Revisit transport independently if ownership,
measurement fidelity, or execution cost prevents a useful run. Compare one
alternative through `MeasurementPort` before adding more process machinery.

Measure generation separately from compile/expand, driver transport,
navigation, reset, readiness, layout, observation, shrinking, and report
writing. Compare a simple Python generator with a batched native strategy only
on equivalent cases and shrink work. A PyO3 wrapper alone does not establish a
useful speedup.

Compare each justified mode against one fresh worker on the identical case
manifest. Require equivalence before comparing cost. Report cold and warm runs
separately, including tail latency, failures, CPU, peak process-tree memory,
cache hit rate, and total work. Pooling preserves a case's meaning before it
earns credit for reducing its cost.

Compare agent-browser with direct Playwright only if backend choice depends on
the result. Use the same browser build, scenario, probe script, readiness
policy, isolation, and concurrency, and account for transport setup separately.
No existing upstream benchmark proves that Gallus's workload runs faster on
either backend. Set the workload, resource ceiling, and worthwhile-improvement
threshold before the experiment; keep the simpler adapter if extra machinery
fails it.

## 13. Delivery boundaries and open decisions

The six roadmap slices each end at a Python-observable outcome. Each increment
adds the smallest parser, IR, probe, evaluator, and diagnostic changes required
for that outcome, plus the corresponding oracle evidence. There is no separate
“finish the language” gate before browser utility.

| Gap  | Requirement and baseline                                                   | Resolution owner and unblock evidence                                                                               | Disposition                                                                       |
| ---- | -------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------- |
| GAP1 | R1/R3: fixed-width Python checks work on controlled pages.                 | Maintainers demonstrate responsive diagnosis, V1–V3, and clean installation.                                        | Step 1.1 complete. Steps 1.2 and 1.3 remain open.                                 |
| GAP2 | R2: no strategy, shrinker, or replay record exists.                        | Maintainers demonstrate the controlled failure island and V4/V6 through Python.                                     | Proposed work after the first slice.                                              |
| GAP3 | R4: no fixture reset contract or pool cost evidence exists.                | Maintainers establish V5/V7 and resolve ToR Q3 with declared workloads and limits.                                  | Fresh isolation remains the baseline until evidence supports reuse.               |
| GAP4 | R3: expanded and page-dependent Galen constructs have no profile evidence. | Maintainers prioritize corpus demand, prove declarative reuse, then resolve ToR Q2 before choosing a script engine. | Declarative expansion proposed; script execution gated.                           |
| GAP5 | R5: extension semantics and release capability matrix do not exist.        | Maintainers separate extension variants, discharge V3, and resolve ToR Q1 for supported platforms.                  | Proposed extension slice; broader device axes and full visual occlusion deferred. |

Table 12: Capability gaps with owners and unblock conditions.

The initial distribution decision must name supported Python versions,
operating systems, wheel targets, browser builds, and installation/provisioning
ownership. The repository's pinned Rust nightly is a contributor toolchain
constraint; it does not imply that Python users must install Rust. A wheel
build and install experiment in the first slice resolves that packaging
question.

[ADR 0001](adrs/adr-0001-galen-oracle-harness.md) and
[ADR 0002](adrs/adr-0002-width-profile-proof-and-browser-ownership.md) record
the implemented choices. Both headers remain proposed. Confirm owner decisions
before changing their status. Restrict support claims to tested wheel and
browser combinations. An ABI floor alone cannot establish support.

Use [internal workloads](terms-of-reference.md#41-internal-validation-targets)
to identify missing contracts. Prioritize declarative reuse or native layout
predicates according to the observed gap. Either can use fresh execution.
Require a demonstrated need beyond declarative reuse before evaluating a
dynamic runtime. External recruitment remains outside acceptance.

Re-check affected evidence after changes to the oracle, browser/driver,
fixture, fonts, numeric conversion, probe implementation, serialized schema, or
upstream requirements. If an experiment contradicts an architectural premise,
preserve its result and revise the affected goal, design, roadmap, and
execution plan explicitly. Do not weaken a golden expectation or silently
expand scope to make a patch appear conformant.

## 14. 1.1.2 implementation record

The first Python width slice is implemented against the pinned browser and
oracle. This section records the delivered subset and its limits. Other
capabilities remain proposals.

- **Admission.** One `@objects` CSS-id declaration, one named section, one
  object block, and one inclusive integer `width` range written as
  `width L to U px` or `width L px`. Reversed bounds, overflow, fractional,
  comparison, approximate, percentage, `height`, `visible`, nested and multiple
  declarations, and empty selections are refused with a located error before a
  browser starts.
- **Numeric domain.** Whole CSS pixels in `0..=2,147,483,647`, inclusive.
  Browser geometry outside that domain, including fractional or non-finite
  rectangles, is an inconclusive capability result, not a rounded verdict.
- **Proof linkage.** `src/width.rs` is the production kernel.
  `scripts/render_width_proof.py` attaches specifications to the exact
  production bodies and fails if a required signature is missing or duplicated.
  `verification/width_obligations.vrs` holds the independent interval model and
  lemmas. `make verify-width` is host-only.
- **Ports and evaluation.** The pure `case` module validates a measurement
  epoch, presence, displayed state, unique selection, and integer geometry,
  then evaluates the production classifier. A result retains a confirmed
  violation when a later cleanup failure raises the aggregate status to error.
  Adapter-owned execution failures (busy, quarantined, unavailable, transport,
  timeout, protocol, readiness, and cleanup) are mapped at the port boundary to
  typed `CaseReason` values so callers receive one bounded result contract;
  `SessionEvidence` carries the session, namespace, generation, and domain
  `BatchOutcome` for correlation, while raw process exit codes stay in adapter
  telemetry. The domain evaluator decides whether raw zero-count probe facts
  mean absence or inconsistent evidence. Scenario URLs remain a product
  constraint of the profile: `Url::new` admits only bounded absolute HTTP(S)
  URLs without user information, and structural authority checks are recorded
  here as that profile rule.
- **Adapter protocol.** The `agent_browser` adapter owns one unique session,
  namespace, short socket directory, home, daemon, and browser tree per case.
  It runs three `batch --json --bail` stages on that one lease: setup (`open`,
  `set viewport`, `navigate`), a single readiness `wait` capped by the
  remaining measurement allowance, and a read-only probe pass that waits for
  two stable frames. Each stage validates its own echoed commands and success
  flags. A per-invocation cancellation token stops a waiting or draining
  process group promptly, and the supervisor thread owns the slot and admission
  until cleanup is verified; `CaseRun` exposes the latest validated snapshot
  and a bounded completion wait. The whole-case deadline starts before the
  supervisor is dispatched and is shared with the supervisor through
  `CaseRun::start_at`; the supervisor rejects an expired dispatch or lease
  acquisition with a `dispatch`-phase timeout before launching any stage, and a
  held lease still gets verified survivor cleanup and directory removal without
  spawning a close child. The system runner rejects a zero-budget command
  before spawning a child, preserving cancellation precedence over timeout.
  Pending expiry records the caller's measured elapsed wait outside the state
  lock, and a completion that wins the race returns the final result without an
  expiry event. Each batch start event is emitted only after the child confirms
  stdin handoff, whose elapsed time is subtracted from the wait budget.
  Failures are published atomically with the aggregate batch outcome, so a
  snapshot cannot pair a failure with a stale batch outcome. Aggregate batch
  evidence stays `unobserved` until the probe stage has completed and its
  measurement rows have validated, so a partial report taken during readiness
  or probe, or after a probe batch preparation or byte-cap failure, never
  claims a completed batch. A non-zero exit status observed before cancellation
  stops output collection is classified at the adapter boundary into a failed
  batch on the cancellation failure, while cancellation before any observed
  exit stays unobserved; a non-zero exit observed before output collection
  fails through a transport or teardown error is likewise retained and still
  classifies the aggregate batch as failed; raw exit codes remain adapter
  telemetry. Cleanup still attempts `close`, verified survivor termination, and
  directory removals within a five-second reserve; teardown already started can
  finish after the deadline. A cancellation already requested before cleanup
  starts caps the graceful close at one second without forwarding that
  cancelled token, while a later cancellation still stops an in-flight close;
  stopping at that cap is not itself a cleanup failure, and the survivor scan
  decides whether the tree was terminated, quarantining the slot on any owned
  or unverified survivor. Survivor verification still runs after the whole-case
  deadline with a fresh bounded allowance; a deadline-truncated initial scan
  retries once under that allowance so an owned survivor is still terminated,
  and a termination that crosses the deadline starts the allowance for the
  required rescan, while an allowance already started is reused exactly and
  never renewed and a second truncation fails closed. A bounded `measure` that
  returns with cleanup pending requires callers to run
  `AgentBrowserAdapter::drain` before process exit, or hold the `DrainGuard`
  from `AgentBrowserAdapter::drain_guard` across unwinding assertions and call
  `DrainGuard::drain` before survivor inspection, so no owned browser tree or
  scratch directory outlives the process. Cleanup failure quarantines the
  adapter; a cleanup that fails verification (a failed or truncated survivor
  scan, a surviving owned process, or an unverified process) also withholds
  process-wide admission until the process ends. An unexpected supervisor panic
  obeys the same rule: the slot and admission guard release (withholding
  admission when a lease was owned and cleanup was unverified) before
  quarantine and outcome telemetry run, so a panicking telemetry callback
  cannot release a possibly live tree; the pending outcome and verification
  flag are published before telemetry and carried through the outer panic
  handler, and caller deadline, expiry and interrupt snapshots read that
  published cleanup evidence so a stalled telemetry callback still leaves a
  known cleanup failure visible alongside any unfinished handoff, while a panic
  before lease ownership releases admission with no cleanup failure. The slot
  lock held across the panic fails closed as poisoned. Ownership verification
  comes from the survivor rescan alone: a close, removal, or termination
  failure whose rescan is clean releases admission, although the failure is
  still reported and the owning adapter remains quarantined. The adapter's own
  quarantine is checked before admission, so it still reports `Quarantined`
  while other adapters report `Busy`. There is no queue, retry, or warm reuse.
- **Ownership at launch, verified after close.** A case's browser tree is not
  its process group. agent-browser's CLI spawns its daemon with `setsid`, so
  the daemon, Chrome, and Chrome's crashpad handler all leave the group the
  adapter creates; Chrome and the reparented handler were observed carrying the
  session only in their environment, never in their arguments. Cleanup
  therefore proves ownership instead of inferring it. A process is *owned* only
  when its environment holds an exact lease value: the session or namespace
  marker, or the case's home or runtime directory path. A process that only
  names the session in its arguments is *unverified*: it is reported, never
  signalled, and quarantines the slot, because a label is not authority to
  kill. A permission-denied or reaped `/proc` entry is not evidence either way
  and is skipped; on hosts with ptrace restrictions a same-user child whose
  environment is unreadable can therefore escape ownership detection, which is
  the accepted residual recorded in the ExecPlan. Under normal teardown the
  verified scan is empty after `close`; if it is not, the slot is withheld
  rather than reused.
- **Python boundary.** A separate `python/` extension crate built by maturin
  exposes `Contract`, `Scenario`, `Viewport`, `BrowserViewPool`, and
  `CaseResult`, with typed exceptions and a `RunCancelled` path that retains a
  partial result. `check()` captures the caller deadline before dispatch,
  starts a native `CaseRun`, polls pending signals with the GIL released,
  requests cancellation on a signal, and raises `RunCancelled` with a partial
  report when evidence exists and without one before lease evidence is
  published; a signal handler that raises another exception keeps its own type
  and message, with the partial report attached when available. Cancellation
  returns without joining the supervisor; `close()` and `__exit__` wait for
  outstanding supervisors with the GIL released before removing an owned
  scratch root, retaining the root and raising `RunError` while any cleanup is
  unverified, including on repeated close calls. Close keeps its run handles in
  pool state until the wait returns and records a first unverified cleanup
  before emitting warning telemetry, so a telemetry panic leaves pending
  cleanup owned and the failure retained for a later close retry without
  removing the root; `Drop` drains outstanding runs and logs unverified cleanup
  while leaving the root in place, and a closed pool rejects further checks.
  The core library does not depend on PyO3.
- **Evidence.** The corpus has 84 comparable cases, the production compiler
  agrees on 4 eligible page cases, the evaluator agrees on 22 eligible
  validation witnesses, the live Selenium lane measures 720/pass and 721/fail,
  the live adapter lane proves fresh-session isolation, the Python lane passes
  its control, failure, inconclusive, error, and interruption checks (including
  a forwarded readiness batch whose serialized `wait` request is observed
  written to the daemon socket and whose real CLI then waits there before
  SIGINT, gated on a final ready marker written only after both process
  identities and the readiness log are published), and the correspondence lane
  matches the two readers across selection, readiness, presence, displayed
  state, geometry, and verdict. A deliberately perturbed 722-pixel reading
  fails geometry comparison although both verdicts still fail.
- **Still outside this slice.** Height and `visible` predicates, fractional and
  approximate ranges, general selectors, frames, transforms, occlusion, other
  engines, warm reuse, parallel scheduling, breakpoint search, shrinking,
  replay, and distribution packaging remain later work.

## References

Sources inspected on 2026-12-06. Immutable source revisions take precedence
over moving documentation for the implementation-specific claims above.

[^1]: [df12 documentation skills](https://github.com/leynos/df12-documentation-skills/tree/2aa55237cdb7c81b1056a15dffff36260d9a28bd),
    especially the technical-design architecture contract and roadmap conventions.

[^2]: [PyO3 parallelism guide](https://pyo3.rs/main/parallelism).

[^3]: [Galen `PageSpecReader`](https://github.com/galenframework/galen/blob/6c7dc1f11d097e6aa49c45d6a77ee688741657a4/galen-core/src/main/java/com/galenframework/speclang2/pagespec/PageSpecReader.java).

[^4]: [`peg(1)` manual](https://man.archlinux.org/man/peg.1.en).

[^5]: [Logos handbook](https://logos.maciej.codes/).

[^6]: [Chumsky API documentation](https://docs.rs/chumsky/0.14.2/chumsky/).

[^7]: [Galen `ValidationTestBase`](https://github.com/galenframework/galen/blob/6c7dc1f11d097e6aa49c45d6a77ee688741657a4/galen-core/src/test/java/com/galenframework/tests/validation/ValidationTestBase.java).

[^8]: [Galen specification language guide](https://galenframework.com/docs/reference-galen-spec-language-guide/)
    provides the existing layout vocabulary; CSS and device-pixel distinctions
    follow the [CSSOM View specification](https://www.w3.org/TR/cssom-view-1/).

[^9]: [proptest `ValueTree`](https://docs.rs/proptest/1.12.0/proptest/strategy/trait.ValueTree.html).

[^10]: [agent-browser Cargo manifest](https://github.com/vercel-labs/agent-browser/blob/f5457eab66a1f086deb6a0052bad0df7003a9b96/cli/Cargo.toml)
    and [native runtime documentation](https://github.com/vercel-labs/agent-browser/blob/f5457eab66a1f086deb6a0052bad0df7003a9b96/docs/content/docs/native-mode.mdx).

[^11]: [agent-browser batch command](https://github.com/vercel-labs/agent-browser/blob/f5457eab66a1f086deb6a0052bad0df7003a9b96/docs/content/docs/commands.mdx)
    and [`run_batch` implementation](https://github.com/vercel-labs/agent-browser/blob/f5457eab66a1f086deb6a0052bad0df7003a9b96/cli/src/main.rs).

[^12]: [agent-browser daemon](https://github.com/vercel-labs/agent-browser/blob/f5457eab66a1f086deb6a0052bad0df7003a9b96/cli/src/native/daemon.rs).

[^13]: [agent-browser sessions](https://github.com/vercel-labs/agent-browser/blob/f5457eab66a1f086deb6a0052bad0df7003a9b96/docs/content/docs/sessions.mdx).

[^14]: [agent-browser viewport action](https://github.com/vercel-labs/agent-browser/blob/f5457eab66a1f086deb6a0052bad0df7003a9b96/cli/src/native/actions.rs)
    and [browser viewport implementation](https://github.com/vercel-labs/agent-browser/blob/f5457eab66a1f086deb6a0052bad0df7003a9b96/cli/src/native/browser.rs).

[^15]: [Galen Selenium page element](https://github.com/galenframework/galen/blob/6c7dc1f11d097e6aa49c45d6a77ee688741657a4/galen-core/src/main/java/com/galenframework/page/selenium/WebPageElement.java)
    and [agent-browser element probes](https://github.com/vercel-labs/agent-browser/blob/f5457eab66a1f086deb6a0052bad0df7003a9b96/cli/src/native/element.rs).

[^16]: [CSSOM View: `elementFromPoint` and element geometry](https://www.w3.org/TR/cssom-view-1/).
