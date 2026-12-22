# Gallus roadmap

This draft translates [the terms of reference](terms-of-reference.md) and
[the technical design](gallus-design.md) into usable Python library outcomes.
Step 1.1 delivered the oracle and a Python width check. The
[Phase 1 review](expert-reviews/phase-1-logisphere.md) explains the limits of
those results. The [domain context](context.md) owns the terminology. Open
tasks describe proposed work. A deferred experiment stays unchecked.

The Goals, Ideas, Steps, and Tasks (GIST) structure connects goals G1–G5 to
testable ideas. Each phase delivers an end-to-end slice; each step answers a
delivery question; each task defines a reviewable increment with observable
acceptance. Parser, intermediate representation (IR), browser, and diagnostic
changes belong inside those slices. The roadmap makes no date commitments.

Acceptance uses the design's requirements R1–R5, gaps GAP1–GAP5, and
verification obligations V1–V7. Passing an implementation check does not
approve an expanded compatibility profile or prove every viewport correct. A
task closes only with evidence at its stated boundary; unsupported features and
unresolved experiments retain their explicit status.

## 1. Check one real page from Python

Idea: a Python developer can diagnose a reproducible defect on a responsive
page with a small oracle-backed Galen profile, distinguish a violation from
unavailable evidence or failed execution, and repeat the check after a clean
installation.

The exit workflow is `Contract.from_galen(...)`, `Scenario(...)`, and
`BrowserViewPool.check(..., viewport=Viewport(...))`, followed by an actionable
`CaseResult`. This slice addresses G1, G3, and G5, closes GAP1 for its declared
profile, and supplies the first evidence for S1, S3, and S5. Fresh isolation
keeps the result independent of an unproved reset mechanism.

### 1.1. Obtain an oracle-backed dimension result

Can the Python caller obtain the same dimension verdict as Galen on a real
page? This establishes the complete execution path and exposes disagreement at
the language, IR, or measurement boundary before more syntax enters it.

- [x] 1.1.1. Establish the pinned `galen-core-v1` oracle harness and seed
  corpus for absolute dimensions and `visible`.
  - See [design §§5–7](gallus-design.md#5-galen-front-end-and-peg), V1, and V2.
  - Record runtime inputs, licence provenance, positive and negative sources,
    normalized reference structures, and shared page observations.
  - Success: the harness distinguishes acceptance, rejection, and its own
    execution failures; inclusive-bound witnesses reject the deliberately
    incorrect exclusive-bound evaluator.
- [x] 1.1.2. Deliver a width check through the proposed Python API and native
  core against a controlled real-page fixture.
  - Requires 1.1.1. See
    [design §§3–6](gallus-design.md#3-python-library-experience)
    and [§9.1](gallus-design.md#91-agent-browser-integration).
  - Include the smallest Logos/Chumsky path, source spans, typed dimension IR,
    agent-browser adapter, fresh case, and structured result needed for it.
  - Success: the same Python call passes the control fixture and identifies
    the seeded width violation; measured values and oracle results agree.

**Step outcome.** The
[oracle](execplans/1-1-1-galen-core-v1-oracle-harness-and-corpus.md)
establishes independent comparisons and distinguishing controls. The
[width record](execplans/1-1-2-python-native-real-page-width-check.md) confirms
agreement at 720 px and a one-pixel excess at 721 px. The pages use different
fixed widths. Whether one page fails as its viewport changes remains open under
[assumptions A1 and A2](terms-of-reference.md#82-load-bearing-assumptions).

### 1.2. Explain displayed-state failures and unusable checks

Can the caller distinguish a layout violation from missing evidence or failed
execution? The answer determines which predicates and DOM cases the initial
profile can advertise without overstating compatibility.

- [ ] 1.2.1. Extend the Python check to height ranges and Galen-compatible
  `visible` within the declared ordinary-document domain.
  - Requires 1.1.2. See
    [design §5.1](gallus-design.md#51-a-declared-compatibility-profile),
    [§7.1](gallus-design.md#71-two-independent-oracle-questions), and
    [§10](gallus-design.md#10-predicate-semantics).
  - First run the existing width check on one representative responsive
    layout as described in [design §1.2](gallus-design.md#12-delivery-boundary).
    If the contract cannot express the defect, identify the missing capability
    and revise the proposed expansion before adding syntax.
  - Compare width with Selenium using a separate readiness marker. Exercise
    clipping, fractional positions and widths, and replacement of a target
    without changing its box. Resolve discrepancies or restrict admission.
    Reuse interval classification for height and test a swapped axis.
  - Success: reference fixtures distinguish missing elements, hidden
    ancestors, opacity, and offscreen placement; unsupported geometry produces
    an explicit capability result rather than borrowing another meaning of
    visibility. Discharge V1–V3 for every admitted form.
- [ ] 1.2.2. Complete the fixed-case result and lifecycle contract.
  - Requires 1.2.1. See
    [design §§9–11](gallus-design.md#9-browser-pool-and-execution).
  - Include observed viewport/DPR verification, readiness, finite execution
    and cleanup budgets, typed exceptions, source diagnostics, and empty
    selection handling.
  - Reference the adapter's `gallus.browser.*` metric names when completing
    the lifecycle contract.
  - Resolve [issue #25](https://github.com/leynos/gallus/issues/25) before
    claiming a strict deadline. If the bound cannot be met, obtain an explicit
    contract and acceptance revision before scheduling multiple cases.
    Interrupt a case that would pass and verify that cancellation remains
    distinguishable. Keep storage contamination detectable without requiring
    normal checks to read test storage.
  - Success: malformed input fails before navigation; an unsupported runtime
    capability, readiness timeout, and browser crash cannot pass
    `assert_passed()`; owned sessions close within the declared budget.

### 1.3. Make the installed Python slice reproducible

Can a user install the proposed distribution and reproduce the result without
the development oracle in the runtime path? This resolves the first bounded
packaging decision and supplies the fixture used by later slices.

- [ ] 1.3.1. Build and install a development wheel on an explicitly selected
  Python, operating-system, and browser configuration.
  - Requires 1.2.2. See [design §3.3](gallus-design.md#33-native-boundary) and
    [§13](gallus-design.md#13-delivery-boundaries-and-open-decisions).
  - Success: a clean environment imports Gallus and executes the real-page
    example; document browser provisioning and the supported matrix for ToR
    Q1. Normal checks do not require Java or a local Rust compiler.
- [ ] 1.3.2. Publish the executable Python fixture walkthrough and its live
  conformance matrix as the slice acceptance path.
  - Requires 1.3.1. See [design §7](gallus-design.md#7-galen-conformance-oracle)
    and [§12.1](gallus-design.md#121-obligations-and-negative-controls).
  - Reuse the responsive fixture through the installed wheel. Show repeatable
    passes and failures at different widths and a pass after the CSS repair.
    Record the fresh-case cost and cleanup results from
    [design §12.2](gallus-design.md#122-performance-experiments). Size the
    first search from this evidence. If it cannot fit, narrow the workload
    or address the measured bottleneck before scaling up.
  - Success: the installed package exercises passing, failing, inconclusive,
    and error outcomes across the supported predicates; a deliberate
    measurement mismatch fails browser correspondence. Update the README and
    user guide to distinguish delivered behaviour from later proposals.

## 2. Find, shrink, and replay a viewport failure

Idea: a viewport-aware strategy produces a more useful regression case than an
unexplained failing screen size when it preserves the same violation through
reduction and independent replay.

The exit workflow adds `ViewportSpace`, `pool.verify(...)`, a saved
counterexample, and `pool.replay(...)`. This slice addresses G2 and G5, GAP2,
and S2. It keeps fresh isolation while establishing what a case means.

### 2.1. Explore the declared viewport domain

Does generation cover the promised boundaries without confusing DPR with other
emulation axes? The resulting indexed case manifest becomes the input to
shrinking, reproducibility checks, and later pool comparisons.

- [ ] 2.1.1. Implement immutable `ViewportSpace` construction and native
  generation with separately accounted mandatory probes.
  - Requires 1.3.2. See
    [design §§8.1–8.2](gallus-design.md#81-domain-aware-generation).
  - Replay the hand-picked widths from 1.3.2 first. Compare deterministic
    breakpoint neighbours against that baseline on the same page. Add
    generated exploration where those probes miss relevant regions and
    record which additional defects it finds for the same case budget.
  - Success: generated cases satisfy their constraints; each valid in-domain
    breakpoint neighbour runs at minimum, midpoint, and maximum height and
    every declared DPR after deduplication, while combinations excluded by a
    constraint are omitted, reported, and never executed. Oversized mandatory
    schedules and exhausted rejection filters fail explicitly.
- [ ] 2.1.2. Execute `pool.verify(...)` with bounded indexed admission and
  deterministic failure selection.
  - Requires 2.1.1. See
    [design §8.2](gallus-design.md#82-native-generation-and-deterministic-scheduling)
    and [§11.2](gallus-design.md#112-result-algebra).
  - Success: completion-order changes do not change the selected lowest-index
    confirmed failure; earlier errors remain errors, and the report separates
    generated cases, mandatory probes, omitted mandatory probes, completed
    work, and partial coverage.

### 2.2. Preserve the defect while reducing the case

Does simplification make the example easier to understand while retaining the
original failure? Its evidence determines whether Gallus can offer a useful
counterexample rather than just another nearby failing case.

- [ ] 2.2.1. Implement the viewport shrink order and proptest value-tree
  transitions against fresh measurements.
  - Requires 2.1.2. See
    [design §8.3](gallus-design.md#83-semantic-shrinking-and-a-worked-counterexample),
    [§11.1](gallus-design.md#111-bounded-work-and-scripting), and V4.
  - Success: rejected simplifications restore the retained candidate; each
    accepted candidate stays in-domain and preserves predicate, bound object,
    violation class, and profile. Budget exhaustion retains the best
    confirmed failure without claiming global minimality.
    Mandatory and saved concrete cases enter shrinking without regeneration
    from a random seed.
- [ ] 2.2.2. Persist and independently replay concrete counterexamples.
  - Requires 2.2.1. See
    [design §3.2](gallus-design.md#32-explore-a-viewport-space),
    [§11.3](gallus-design.md#113-replay-and-evidence), and V6.
  - Success: replay bypasses observation caches and needs no generator seed;
    environment mismatches reject explicitly, partial writes return errors,
    and screenshots identify the same retained case as the manifest.

### 2.3. Demonstrate reduction on responsive failure regions

Can the complete Python workflow explain a failure when responsive behaviour is
non-monotone or unstable? This establishes the limits of the claim before reuse
introduces another source of state.

- [ ] 2.3.1. Deliver an end-to-end counterexample suite and Python walkthrough
  covering failure islands, DPR variation, changed failure signatures, and
  unstable replay.
  - Requires 2.2.2. See
    [design §§8.3, 12.1](gallus-design.md#83-semantic-shrinking-and-a-worked-counterexample)
    and [ToR S2](terms-of-reference.md#7-success-criteria).
  - Reuse the Phase 1 defect. Compare the original and reduced cases for
    diagnostic value and replay cost before adding more shrink strategies.
  - Success: the controlled island produces an independently reproduced
    reduced failure; other cases expose unsupported global-minimum claims and
    report `unstable` or `budget_exhausted` correctly. Existing df12
    applications can exercise the delivered workflow where appropriate (see
    [ToR §4.1](terms-of-reference.md#41-internal-validation-targets)).
    Application integration and external recruitment do not gate this task.

## 3. Reuse browser resources without changing the answer

Idea: if the measured cost of fresh checks limits useful searches, bounded
concurrency or verified restoration may reduce it while preserving results.

Use the Phase 2 manifest and the limits from 1.3.2. If fresh runs suffice,
defer this phase and leave G4 and S4 open. Otherwise try bounded fresh workers
(3.2.1) first where memory permits. Proceed to 3.1 only if startup cost still
warrants restoration. Fresh isolation remains the fallback. Claim G4, GAP3
closure, and S4 only for reuse that passes equivalence and cost checks.

### 3.1. Establish what a reusable case restores

Can a fixture restore every state component that affects its observations? The
answer determines whether its cases qualify for warm reuse at all.

- [ ] 3.1.1. Add the explicit fixture restoration contract and its Python
  scenario configuration.
  - Requires 2.3.1 and evidence justifying restoration. See
    [design §§9.2–9.3](gallus-design.md#92-exclusive-leases-and-case-establishment).
  - Success: contaminated storage, service-worker state, application data,
    focus, scroll, and in-memory state either restore to declared
    postconditions or force recreation/error; a matching fixture ID or URL
    cannot certify reset by itself.
- [ ] 3.1.2. Enforce the pool lease lifecycle with generation numbers and
  quarantine of uncertain sessions.
  - Requires 3.1.1. See
    [design §9.2](gallus-design.md#92-exclusive-leases-and-case-establishment),
    [§11.1](gallus-design.md#111-bounded-work-and-scripting), and V5.
  - Success: generated transitions through the production state function
    reject double leases, late releases, and reuse after ambiguous timeout or
    cancellation; real-adapter witnesses confirm bounded replacement and
    cleanup. Evidence capture retains its lease.

### 3.2. Run equivalent cases under bounded concurrency

Does the same workload retain its meaning when several workers contend for
resources? This separates scheduling gains from accidental changes in fixture
state, readiness, or work performed.

- [ ] 3.2.1. Apply one resource budget across admitted cases, session process
  trees, observation buffers, and shutdown.
  - Requires 2.3.1 and evidence justifying concurrency. Exercise fresh
    workers independently of restoration. See
    [design §§9–11](gallus-design.md#9-browser-pool-and-execution).
  - Success: queueing counts towards deadlines; capacity remains bounded
    under contention, cancellation, and multiple test-runner allocations;
    worker assignment does not change case identity or failure selection.
- [ ] 3.2.2. Deliver the fresh-versus-reused end-to-end equivalence matrix.
  - Requires 3.1.2 and, for concurrent runs, 3.2.1. See
    [design §12.1](gallus-design.md#121-obligations-and-negative-controls),
    V5, and V7.
  - Success: identical indexed cases retain predicate outcomes and valid
    evidence across fresh and certified-reset modes; the matrix detects
    seeded leakage and cancellation during reset with a late response before
    any throughput result counts as evidence.

### 3.3. Keep optimizations that earn their cost

Which reuse mechanisms improve the representative workload under a declared
resource ceiling? The answer selects defaults and determines whether caching or
a private transport adapter deserves further implementation.

- [ ] 3.3.1. Add stage-level measurements and execute the declared pool
  experiment, resolving ToR Q3 for the selected workload.
  - Requires 3.2.1 for concurrency or 3.2.2 for warm reuse. See
    [design §12.2](gallus-design.md#122-performance-experiments).
  - Success: choose thresholds before measurement. Compare one fresh worker
    with each justified mode using identical cases.
    Retain latency distributions, correctness, completed work, and peak
    browser-tree memory. Keep a native-generation microbenchmark separate
    from whole-run claims.
- [ ] 3.3.2. Resolve observation-cache eligibility with a bounded prototype
  on a deterministic fixture.
  - Requires 3.3.1 and repeated equivalent observations whose measured cost
    warrants caching. Otherwise defer the prototype. See
    [design §9.3](gallus-design.md#93-resource-and-cache-identities)
    and [§12.2](gallus-design.md#122-performance-experiments).
  - Success: complete identities, metric coverage, byte limits, concurrent
    deduplication, and uncached replay reject stale or mismatched evidence.
    Adopt the cache only if the predeclared experiment supports it; otherwise
    record the deferral and retain the simpler execution path. Apply the same
    evidence gate before replacing the documented process adapter.

Workloads from Phases 1 and 2 determine whether Phase 4 or 5 comes first.
Prioritize existing contracts that cannot be reused or layout defects that need
a native assertion. Defer either extension without a concrete example.

## 4. Reuse declarative Galen contracts from Python

Idea: a bounded set of imports, variables, and declarative rules can reuse
existing Galen contracts while retaining inspectable IR and source diagnostics
without requiring a general scripting runtime.

The exit workflow loads a representative reusable contract from Python and
checks it through the existing exploration and replay path. This slice
addresses G1 and G3 and the declarative part of GAP4. Corpus demand chooses the
admitted forms; unsupported dynamic constructs remain explicit.

### 4.1. Load reusable source with deterministic provenance

Can a contract be reused without depending on an ambient working directory or
losing the source of a generated predicate? This establishes the provenance
required by later expansion and replay.

- [ ] 4.1.1. Deliver `Contract.from_galen_file(...)` with explicit import
  roots, content hashes, and bounded source loading.
  - Requires 2.2.2. See [design §§3.1, 5.3](gallus-design.md#31-check-one-page)
    and [§11.1](gallus-design.md#111-bounded-work-and-scripting).
  - Success: a Python check loads its fixture contract independently of the
    working directory; cycles, missing files, escaped roots, excessive depth,
    and excessive bytes return source-aware errors without partial success.
- [ ] 4.1.2. Add the selected static variable and declarative rule forms
  with expansion provenance through the Python result.
  - Requires 4.1.1. See
    [design §§5–7](gallus-design.md#5-galen-front-end-and-peg).
  - Success: normalized expansion agrees with Galen, generated statements
    consume their complete input, expansion budgets stop runaway work, and a
    failing generated predicate names its source and invocation stack.

### 4.2. Preserve relational meaning through the existing runner

Do the selected reusable contracts retain their meaning across viewport cases?
The result determines whether the profile can expand or needs another
distinguishing oracle case first.

- [ ] 4.2.1. Add the relative ranges and containment variants required by the
  selected declarative fixture contracts.
  - Requires 4.1.2. See
    [design §6](gallus-design.md#6-typed-ir-and-observations)
    and [§7](gallus-design.md#7-galen-conformance-oracle).
  - Success: reference objects, axes, units, sides, and `partly` flags survive
    lowering and binding; deliberate flag loss or rounding changes fail V2
    witnesses, and live observations satisfy V3 for each admitted variant.
- [ ] 4.2.2. Publish the expanded profile's Python conformance matrix.
  - Requires 4.2.1 and, for reset modes only, 3.2.2. See
    [design §§7.2, 12.1](gallus-design.md#72-corpus-and-guided-implementation).
  - Success: representative imported/rule-based contracts run across fresh
    and any enabled reset modes, preserve failure signatures during replay, and
    retain all previous profile results. Independent held-out cases and
    separate agreement denominators prevent score improvements that drop
    predicates or relabel oracle failures.

## 5. State precise overflow and visibility invariants

Idea: distinct Python assertions for viewport containment, scroll overflow, and
pointer reachability answer practical layout questions more accurately than
expanding the meaning of Galen's `visible` keyword.

The exit workflow composes `contract.with_assertions(...)` with the existing
Galen contract and explores it through the same runner. This slice addresses G1
and G5 and the extension part of GAP5. Each native predicate gets its own IR
variant and verification basis; Galen remains the oracle only for the
Galen-compatible portion.

### 5.1. Check containment and guarded horizontal overflow

Can the caller express which geometry must fit, in which coordinate space, and
over which viewport cases? This resolves the original overflow use case without
treating skipped checks as passes.

- [ ] 5.1.1. Implement `inside_viewport(...)` through the Python assertion
  builder and typed native extension IR.
  - Requires 2.3.1. See
    [design §6](gallus-design.md#6-typed-ir-and-observations)
    and [§10](gallus-design.md#10-predicate-semantics).
  - Success: fixture fragments at, within, and beyond the selected viewport
    establish boundary behaviour; unsupported fragment or coordinate-space
    capabilities return explicit inconclusive results.
- [ ] 5.1.2. Implement `no_horizontal_overflow(...)` and an explicit observed
  layout-width guard for the “above 768 CSS pixels” case.
  - Requires 5.1.1. See
    [design §§10–11](gallus-design.md#10-predicate-semantics).
  - Success: scroll/client metrics and tolerance determine the verdict;
    hidden scrollbars cannot conceal overflowing content. Guard boundaries
    distinguish selected and skipped assertions at 767, 768, and 769 CSS
    pixels, and an empty selection follows the declared `no_assertions`
    policy.

### 5.2. Report sampled pointer reachability honestly

Can a pointer probe explain interference without claiming to prove visual
occlusion? This establishes the supported observation method and the cases that
must remain outwith its guarantee.

- [ ] 5.2.1. Implement `receives_pointer_at(...)` with named sample geometry
  and bounded read-only probes.
  - Requires 5.1.1. See [design §10](gallus-design.md#10-predicate-semantics)
    and V3.
  - Success: transparent interceptors fail the relevant samples, while an
    opaque `pointer-events: none` overlay demonstrates why pointer success
    does not establish visual visibility. Probes do not click, scroll, or
    mutate the page to obtain a result.
- [ ] 5.2.2. Deliver the combined Python predicate and capability matrix.
  - Requires 5.1.2 and 5.2.1. Use the delivered Galen profile until
    4.2.2 supplies expanded forms. See
    [design §12.1](gallus-design.md#121-obligations-and-negative-controls).
  - Success: combined Galen and native contracts retain separate meanings
    across viewport/DPR, fresh/reset, and cache-hit/miss modes where enabled.
    Failure reports identify the predicate, units, guard, sample coverage,
    and unsupported domains; general visual occlusion remains unclaimed.

## 6. Reuse a page-dependent Galen contract within explicit limits

Idea: a narrowly selected dynamic Galen contract can retain oracle-equivalent
behaviour through per-case binding and bounded evaluation without granting a
general host scripting environment.

This is a gated extension slice, addressing the remaining GAP4 and ToR Q2. The
exit workflow loads and checks a demonstrated page-dependent contract from
Python, then shrinks and replays its failure. Declarative slices remain useful
if the evidence does not justify this extension.

### 6.1. Establish the smallest useful dynamic profile

Which actual contract requires page-dependent evaluation, and can a bounded
runtime reproduce its Galen semantics? This question determines whether the
slice proceeds and which capabilities it may expose.

- [ ] 6.1.1. Add a representative dynamic-contract corpus and record the
  profile/runtime decision against its oracle behaviour.
  - Requires 4.2.2 and a contract that declarative reuse cannot express.
    See [design §§7, 11.1](gallus-design.md#7-galen-conformance-oracle)
    and [§13](gallus-design.md#13-delivery-boundaries-and-open-decisions).
  - Success: distinguish specification evaluation from browser JavaScript,
    identify the exact required queries and effects, and resolve Q2 before
    selecting an engine. Unsupported Rhino/Java behaviours remain explicit;
    a negative feasibility result records a bounded deferral.
- [ ] 6.1.2. Implement the approved bounded evaluator and narrow query bridge.
  - Requires a positive decision in 6.1.1. See
    [design §11.1](gallus-design.md#111-bounded-work-and-scripting).
  - Success: isolated execution enforces time, input/output, expansion, and
    query limits; forbidden host capabilities stay absent, and exhaustion
    produces an actionable result. Earlier declarative contracts retain
    their existing path and meaning.

### 6.2. Bind dynamic values to the case that produced them

Can the same source evaluate correctly at different viewports and still produce
a reproducible counterexample? The answer establishes whether dynamic reuse
fits the existing observation and lifecycle contracts.

- [ ] 6.2.1. Execute staged page queries and bind their results into the
  case-specific IR through `pool.check(...)` and `pool.verify(...)`.
  - Requires 6.1.2. Only reset or reused-worker modes require 3.2.2. See
    [design §§5.3, 6](gallus-design.md#53-logos-chumsky-and-embedded-languages)
    and [§9](gallus-design.md#9-browser-pool-and-execution).
  - Success: two viewport cases that require different expansion values
    receive different bindings; source caching cannot freeze either value.
    Query epochs, capabilities, budgets, and lease ownership remain explicit.
    Even in fresh runs, one case holds its exclusive lease through binding
    and evidence capture. Discard observations from a different generation.
    Changing binding inputs discard the staged observations and trigger a
    bounded retry or an `unstable_binding` result.
- [ ] 6.2.2. Deliver the dynamic contract's full Python conformance and replay
  demonstration.
  - Requires 6.2.1. Only contracts combining Galen and native assertions
    require 5.2.2. See
    [design §§7, 8.3](gallus-design.md#7-galen-conformance-oracle)
    and [§12.1](gallus-design.md#121-obligations-and-negative-controls).
  - Success: syntax, normalized expansion, and predicate results agree with
    the oracle across selected cases; cancellation and exhausted queries
    cannot pass; shrinking preserves the bound failure identity and replay
    confirms it without observation-cache assistance.

The following boundaries remain explicit after these six slices. They are scope
decisions or evidence gates, not concealed delivery commitments.

| Deferred scope                                                                          | Reason and reopening evidence                                                                    | Design basis                                                               |
| --------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------ | -------------------------------------------------------------------------- |
| Additional browser engines and page zoom, pinch zoom, font scaling, or device emulation | Admit each axis only with backend capabilities, real fixtures, and an advertised release matrix. | [§§8.1, 9.1, 13](gallus-design.md#81-domain-aware-generation)              |
| General visual occlusion                                                                | Require a defined rendering method and coverage guarantee beyond finite pointer samples.         | [§10](gallus-design.md#10-predicate-semantics)                             |
| Arbitrary Rhino/Java host integration                                                   | Outside the bounded scripting profile; a new product requirement would need a scope decision.    | [§§1.2, 11.1](gallus-design.md#12-delivery-boundary)                       |
| Asynchronous Python facade, arbitrary callbacks, and a Hypothesis adapter               | Require a concrete consumer and explicit cancellation or strategy contract.                      | [§3.3](gallus-design.md#33-native-boundary)                                |
| Private daemon transport or an alternative browser adapter                              | Require equivalent-workload evidence that the documented adapter limits the chosen outcome.      | [§§9.1, 12.2](gallus-design.md#91-agent-browser-integration)               |
| Stateful action-sequence shrinking                                                      | Preserve recorded history until a sequence strategy proves valid setup and same-failure replay.  | [§8.3](gallus-design.md#83-semantic-shrinking-and-a-worked-counterexample) |

Table 1: Deferred scope and the evidence required to reopen it.
