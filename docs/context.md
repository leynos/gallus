# Gallus – domain context

- **Status:** Draft v0.1; vocabulary for the proposed design.
- **Date:** 2026-12-06.
- **Audience:** Library users, implementers, reviewers, and documentation
  contributors.
- **Companions:** [Terms of reference](terms-of-reference.md),
  [technical design](gallus-design.md), and [GIST roadmap](roadmap.md).

## 1. Purpose and authority

Gallus explores responsive layouts through a Python library and reports
reproducible violations of declared contracts. Its tagline is “Taking the
swagger out of fragile CSS”. The repository currently contains a scaffold; the
definitions below specify the target system rather than delivered features.[^1]

This document owns domain vocabulary. The terms of reference owns goals and
scope; the technical design owns interfaces and execution semantics; the
roadmap owns sequencing. A new term or changed meaning must propagate through
those documents without silently changing an existing goal.

## 2. Domain vocabulary

| Term                | Meaning in Gallus                                                                                                                                             |
| ------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Contract            | A set of layout predicates and their applicability conditions, with source locations and a declared language profile.                                         |
| Predicate           | One check with explicit operands, units, coordinate space, and comparison semantics.                                                                          |
| Invariant           | A predicate the author expects to hold for every applicable case in the chosen domain. A finite run tests that expectation; it does not prove it universally. |
| Scenario            | The application entry point, fixture identity, application revision, readiness condition, and declared state preparation or action history.                   |
| Viewport            | One requested configuration of CSS width, CSS height, and device pixel ratio; separate fields describe additional emulation when supported.                   |
| Viewport space      | An immutable domain and generation strategy over valid, related viewport configurations. It also supplies meaningful reduction choices.                       |
| Case                | A particular scenario, viewport, and relevant environment identity. Ordered state changes belong to the case when they affect its meaning.                    |
| Contract evaluation | A case paired with a contract content hash and language profile; result identity includes both.                                                               |
| Probe               | A versioned request for a browser observation needed to evaluate a predicate.                                                                                 |
| Observation         | Immutable measurements and capability evidence from a specified case and measurement epoch.                                                                   |
| Failure signature   | A stable identity for the violated predicate and failure category that shrinking must preserve.                                                               |
| Counterexample      | A recorded case with an observed violation, its evidence, and enough environment and preparation information for replay.                                      |
| Replay              | A fresh execution of a recorded case that bypasses the observation cache and checks whether the same failure recurs.                                          |

_Table 1: Core terms used throughout the documentation._

The contract, scenario, and viewport space play different roles. A contract
states the expected relationship. A scenario establishes the page state. A
viewport space chooses the configurations to explore. The Python surface keeps
those values separate so a caller can reuse a contract across scenarios or
rerun one scenario over a narrower domain.

## 3. Dimensions and coordinate spaces

CSS pixels describe layout measurements. Device pixel ratio (DPR) describes the
relationship between CSS and device pixels; it is not a substitute name for
physical display dots per inch. The CSS Object Model (CSSOM) View specification
distinguishes the layout viewport from the visual viewport and distinguishes
page zoom from visual viewport scaling.[^2]

| Quantity                                | Gallus interpretation                                                                                                                                 |
| --------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------- |
| Width and height in `Viewport`          | Requested viewport dimensions in CSS pixels; the adapter must also report the actual dimensions it observes.                                          |
| `dpr`                                   | A finite, explicitly supported device pixel ratio value. DPR participates in case identity even when an adapter can change it on an existing browser. |
| Layout viewport                         | The coordinate space used by a predicate that explicitly targets layout viewport bounds.                                                              |
| Visual viewport                         | The visible viewport region and offset when the browser exposes the required capability.                                                              |
| Element rectangle                       | Geometry with a named coordinate space and measurement policy, not an unqualified tuple of numbers.                                                   |
| Scroll extent                           | A declared scroll measurement, separate from an element's border-box width and from a screenshot's pixel width.                                       |
| Page zoom, pinch zoom, and font scaling | Separate environmental dimensions; setting DPR does not claim to exercise them.                                                                       |

_Table 2: Units and coordinate distinctions that affect case meaning._

An adapter cannot silently substitute an available dimension for an unsupported
one. The report records requested and observed settings. A mismatch makes the
affected result unusable as evidence for the requested case.

## 4. Visibility and obstruction

“Visible” is too broad to define an implementation by itself. Gallus uses the
following distinctions when designing predicates. Galen-compatible constructs
retain the meaning established by their pinned oracle; native extensions get
their own documented semantics.

| Concept              | Question answered                                                                        | Limit of the answer                                                              |
| -------------------- | ---------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------- |
| Galen visibility     | Does the selected Galen implementation consider the element displayed?                   | Compatibility does not imply viewport containment or lack of obstruction.        |
| Viewport containment | Does the measured geometry satisfy the specified relation to the named viewport?         | Geometry alone does not establish what paints over the element.                  |
| Clipping             | Does a specified clipping policy exclude part of the element's measured region?          | A bounding rectangle alone may omit relevant shape or fragment detail.           |
| Pointer reachability | Does hit testing at the stated sample points reach the element or an allowed descendant? | Sampled pointer targets do not establish visual visibility over the whole area.  |
| Visual occlusion     | Does another painted surface obscure the required part of the element?                   | The chosen measurement method and its supported cases determine the claim.       |
| Horizontal overflow  | Does the selected scroll extent exceed the declared client extent and tolerance?         | Hiding a scrollbar or clipping content does not establish that the content fits. |

_Table 3: Predicates that must not collapse into a single visibility flag._

Hit testing is especially easy to overstate: the CSSOM View specification
excludes boxes with `pointer-events: none` from hit-testing targets.[^2] A
visually opaque overlay can therefore coexist with a successful pointer probe.
Predicate results must carry the method and capability limits needed to
interpret them. A screenshot can supply evidence for review without
constituting a complete occlusion algorithm.

## 5. Language and conformance

| Term                             | Meaning in Gallus                                                                                                                                |
| -------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------ |
| Galen source                     | Text intended for a declared subset of Galen's specification language.                                                                           |
| Compatibility profile            | A versioned declaration of accepted syntax, semantics, limits, and oracle basis. The proposed initial profile is `galen-core-v1`.                |
| Syntax oracle                    | The pinned Galen implementation and harness used to establish acceptance, rejection, and relevant parse or expansion behaviour.                  |
| Semantic oracle                  | The same pinned reference used to establish normalized meaning and predicate results for controlled observations.                                |
| PEG                              | Parsing expression grammar: an illustrative formal description of syntax and ordered choices; it does not by itself define evaluation semantics. |
| Syntax tree                      | Source structure with locations and raw language islands retained for later interpretation.                                                      |
| Expansion                        | Resolution of supported variables, imports, rules, and other declared language constructs into a form suitable for checking.                     |
| Intermediate representation (IR) | Typed, driver-independent representation of predicates, guards, source provenance, unresolved dependencies, and required observations.           |
| Bound IR                         | The case-specific form after resolving dependencies that require the scenario, viewport, or browser observations.                                |
| Conformance corpus               | Versioned examples and expected outcomes, including provenance and negative cases, against which the implementation is compared.                 |
| Differential discrepancy         | A difference between Gallus and the pinned oracle that requires classification or correction.                                                    |
| Witness                          | A controlled observation at, just inside, or just outside a boundary the case distinguishes.                                                     |
| Author's prediction              | The answer an author writes for a `core` case before the oracle is consulted, keeping the reference candidate independent of the oracle.         |
| Negative control                 | A deliberately wrong implementation with an exactly stated footprint, showing the comparison detects a plausible error.                          |
| Harness failure                  | Absence of an oracle answer: missing runtime, timeout, crash, malformed response, or identity mismatch. Never evidence about the input.          |
| Canonical observation            | The single integer-CSS-pixel observation record consumed by both the oracle adapter and every candidate.                                         |
| Native extension                 | Gallus behaviour outside the Galen compatibility profile, with independent semantics and tests.                                                  |

_Table 4: Language terms and the two oracle responsibilities._

Galen is both the syntax and semantic oracle for the IR. Matching its
accept/reject answer is necessary but insufficient. Conformance also compares
normalized constructs and evaluation against controlled page observations. The
Java implementation need not expose an identical IR: the harness projects its
model and results into the comparison schema defined by the technical design.
Oracle crashes, timeouts, and unsupported harness operations provide no valid
semantic answer.

Galen's specification language includes dynamic constructs and JavaScript
hooks.[^3] Gallus therefore distinguishes specification evaluation from
JavaScript executed in a test page. The two have different state, capabilities,
and lifetime. A supported dynamic construct must declare where it runs and
which case inputs it can observe. Source-level caching cannot freeze an
expansion whose meaning depends on the current page.

## 6. Exploration, shrinking, and replay

Exploration selects cases from the viewport space. Required boundary probes
exercise declared breakpoint neighbours. Randomly generated cases broaden the
search. Their budgets and coverage remain visible separately so a caller can
tell whether required probes ran.

Shrinking searches for a simpler case that reproduces the same failure
signature. “Simpler” follows the strategy's documented order: it does not
automatically mean the smallest numeric width or a globally minimal example.
The result records what the search confirmed and why it stopped.

Breakpoint localization asks a different question: where does behaviour change
within a region? Responsive layouts can fail in disjoint intervals, so a
localization algorithm cannot assume every failure occupies one monotonic
range. A localized boundary is useful evidence, not proof of a global threshold.

Replay independently executes a counterexample. A stored seed records the
exploration path only within a pinned generation configuration; the concrete
case remains the primary replay input. Fresh replay bypasses observation
caching. If a failure depends on resizing history or previous actions, that
history forms part of the recorded case and cannot disappear during reduction.

## 7. Browser ownership and reuse

| Term                   | Meaning in Gallus                                                                                                                                           |
| ---------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Browser view           | A page target and the browser resources and state needed to execute a case. It is a Gallus ownership concept, not a promise of a particular upstream class. |
| Pool slot              | One bounded unit of execution capacity with exclusive ownership while a case uses it.                                                                       |
| Lease                  | Exclusive access through configuration, preparation, readiness, observation, and evidence capture.                                                          |
| Resource compatibility | The browser build, launch configuration, adapter capabilities, and isolation requirements that permit reuse of a slot.                                      |
| Case identity          | The scenario, viewport, application revision, fixture state, environment, and required history that determine the experiment.                               |
| Observation identity   | Case identity plus the probe schema, measurement epoch requirements, capability version, and all relevant dynamic binding inputs.                           |
| Fresh isolation        | Preparation that creates the promised independent state for a case. It is the initial default.                                                              |
| Warm fixture reuse     | Reuse after an explicit fixture provider restores the required state; a later capability with its own evidence obligations.                                 |
| Quarantine             | A slot state that forbids new leases until cleanup establishes its safety or the pool replaces it.                                                          |

_Table 5: Pool terms and the identities needed for correct reuse._

A fixture identifier names a fixture. It does not prove that reset succeeded. A
page can retain state even after navigation. The initial design creates and
destroys an owned clean profile/session for each independent case; later
adapters must specify the state boundary any reuse supplies.

Pooling and caching solve different problems. Pooling reuses execution
resources. Observation caching reuses immutable evidence only when its full
identity and determinism conditions match. Different contracts can share that
evidence when the required metrics and binding inputs match; their evaluations
and results retain distinct identities. Neither mechanism permits the pool to
reuse an unknown state after a timeout or capture a failure screenshot from a
view already leased to another case.

## 8. Result vocabulary

The proposed Python result model uses four report statuses. Syntax and
configuration errors that prevent a run raise typed exceptions before browser
navigation; the table governs reports from an admitted run.

| Status         | Meaning                                                                                                                                                  |
| -------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `passed`       | All required, applicable checks in the completed run passed, with the advertised coverage and capabilities.                                              |
| `failed`       | The run confirmed at least one layout contract violation and has no higher-precedence error or inconclusive outcome.                                     |
| `inconclusive` | Available evidence cannot establish the requested outcome; for example, a required runtime capability is absent or independent reproduction is unstable. |
| `error`        | Execution failed, such as a browser crash, preparation failure, or deadline expiry.                                                                      |

_Table 6: Report statuses and their evidence requirements._

A predicate verdict and a run status are different layers. A predicate verdict
is `passed` or `failed` for one declared condition on one observation. A run
status aggregates many predicates and harness outcomes. In particular, an
oracle crash, timeout, or malformed response is an inconclusive harness outcome
when comparing implementations; it is never a predicate failure. The
conformance harness therefore reports predicate verdicts and harness failures
separately, and never counts an inconclusive comparison as agreement.

A statically known unsupported construct raises `UnsupportedFeature`. A missing
runtime capability yields an inconclusive result with reason
`unsupported_capability`. Neither counts as a successful assertion.
`report.assert_passed()` accepts only `passed`; other statuses produce the
focused exceptions specified by the technical design.

Shrinking has a separate status: `complete`, `budget_exhausted`, or `unstable`.
An exhausted reduction budget does not erase an already confirmed defect or
establish minimality. Aggregate precedence is `error`, then `inconclusive`, then
`failed`, then `passed`. A report retains confirmed defects alongside errors
or inconclusive results from other cases; precedence never discards evidence.

Cancellation propagates through the normal Python cancellation boundary after
bounded cleanup. Any retained report records cancellation and the best
confirmed failure. It cannot claim that unfinished work passed.

## 9. Delivery language

A vertical slice connects a Python caller, the smallest relevant language and
IR capability, browser observations, and an interpretable result. A compiler
component or pool primitive can be a task inside a slice; it is not a usable
slice by itself.

The Goals, Ideas, Steps, and Tasks (GIST) roadmap tests delivery hypotheses.
Each idea names the user outcome and the evidence that could disprove it. Each
step resolves one useful delivery or learning question. Tasks carry concrete
acceptance criteria and dependencies. An agent can implement a task or propose
a correction; its output does not approve itself or redefine the oracle.

## References

Sources checked on 2026-12-06. Domain definitions are normative for this draft;
the sources below ground the repository baseline and external terminology.

[^1]: Gallus baseline
    [commit `464fa01e795e11e0f16e9758d84cf6c9cfa022df`](https://github.com/leynos/gallus/tree/464fa01e795e11e0f16e9758d84cf6c9cfa022df).
[^2]: W3C, [CSSOM View Module](https://www.w3.org/TR/cssom-view-1/),
    particularly terminology, `elementFromPoint()`, and `VisualViewport`.
    The linked document is a working draft.
[^3]: Galen Framework,
    [Galen Specs Language Guide](https://galenframework.com/docs/reference-galen-spec-language-guide/),
    advanced specifications and JavaScript API sections.
