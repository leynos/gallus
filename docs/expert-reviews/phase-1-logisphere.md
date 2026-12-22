# Logisphere review of Phase 1

## Scope and evidence

This review examines Gallus at the merge of PR #18, commit
`686ea3d735da2d2dcd2a79a82f591c91aba1f7c0`, against the goals in the
[terms of reference](../terms-of-reference.md), the
[technical design](../gallus-design.md), and the [GIST roadmap](../roadmap.md).
It assesses the implementation record and experiments documented for steps
1.1.1 and 1.1.2. It does not report a fresh run of those experiments.

The six Logisphere perspectives cover architecture (Pandalump), alternatives
(Wafflecat), performance (Buzzy Bee), contracts (Telefono), reliability
(Doggylump), and maintainability (Dinolump).

## Overall assessment

Gallus has demonstrated that a Python caller can obtain a narrowly defined,
oracle-backed width verdict from a real browser. The technical approach is
feasible. Whether this machinery helps developers diagnose responsive defects
remains unproven, so the next work should establish practical value before
committing to broader language support or browser reuse.

## Phase 1 outcomes

### Step 1.1.1 — Galen oracle harness

**Pandalump and Telefono — Successful.** The pinned Galen reference,
independent candidate predictions, normalized comparisons, explicit exclusions,
and negative controls provide a useful conformance foundation. Experiments
exposed behaviour that could not safely be inferred, including Galen's
acceptance of reversed ranges. Keeping oracle rejection distinct from execution
failure also makes the evidence interpretable. Retain the harness and add cases
as concrete supported behaviour requires them.

### Step 1.1.2 — Python width check

**Telefono and Doggylump — Successful within the declared profile.** The
recorded evidence includes 84 comparable corpus cases, four eligible production
page cases, and 22 eligible validation witnesses. Those counts have different
denominators. In particular, the page comparison has one accepted page and
three rejected pages, so the corpus total does not imply broad production
syntax coverage.

The live fixture measured 720 pixels and passed, while the 721-pixel variant
failed by one pixel. A deliberately perturbed 722-pixel reading failed the
correspondence check even though both the expected and perturbed results were
failures. The Verus run reported 14 verified obligations, and changing the
production upper-bound comparison to exclusive caused a proof failure. These
are meaningful controls for the stated width domain.

The implementation also records fresh-session isolation, typed Python result
and error paths, and agreement between Selenium and agent-browser on selected
fixture observations. This supports a real end-to-end feasibility claim.

### Phase 1 — The real-page idea

**Wafflecat and Pandalump — Partially established.** The completed steps show
that the proposed language, native evaluator, browser adapter, and Python
boundary can cooperate. The control and seeded fixtures use fixed widths of 720
and 721 pixels. They test measurement and classification, but do not
demonstrate a defect caused by responsive behaviour.

The terms of reference identify representative application contracts as a way
to test whether a bounded Galen profile is useful. That product question is
still open. The Phase 1 idea should therefore be refined to require one
representative responsive defect before the project treats the initial slice as
evidence that the broader workflow is useful.

### Alignment with the five goals

The Python workflow (G1) and actionable results (G5) have direct evidence for
one assertion. Galen compatibility (G3) holds within the measured subset.
Discovery and reduction (G2) remain untested. Fresh isolation provides a
control for reuse (G4), whose correctness and cost remain open.

The [oracle record][oracle] and [width record][width] supply the experimental
outcomes. The [browser commands][commands], [evaluator][evaluation], and
[cancellation path][cancel] show where the remaining assumptions enter.

[oracle]: ../execplans/1-1-1-galen-core-v1-oracle-harness-and-corpus.md
[width]: ../execplans/1-1-2-python-native-real-page-width-check.md
[commands]: ../../src/agent_browser/commands.rs
[evaluation]: ../../src/case/evaluate.rs
[cancel]: ../../python/src/cancellation.rs

## Findings

### 🔴 Blockers to broader claims

#### Responsive usefulness remains untested

**Wafflecat and Pandalump.** Gallus can check a measured width against an
interval. Its prospective distinction is finding, explaining, reducing, and
replaying failures across viewports. No experiment yet shows that the current
profile can diagnose a responsive defect that a developer would otherwise miss.

**Recommendation.** Add a small responsive fixture to the remaining Phase 1
work. Use the existing Python API at a few selected widths. Show that the
contract passes outside a failure region, fails reproducibly within it, and
passes after the fixture's CSS defect is corrected. Reuse this fixture as the
first Phase 2 search and reduction case. If the current profile cannot express
the useful check, let that outcome select the next capability.

#### Width verdicts depend on displayed-state semantics

**Telefono and Doggylump.** The width path requests agent-browser's visible
state and uses it to classify the result. A mismatch with Selenium's
displayed-state semantics can therefore change today's width verdict. The
existing pure witnesses test evaluation of supplied facts. They do not prove
that the browser adapters supply equivalent facts. Existing fixture readiness
also depends on the target itself, which complicates missing and hidden target
cases.

**Recommendation.** Begin step 1.2.1 with live correspondence for the existing
width check. Use an independent readiness marker and exercise missing targets,
hidden ancestors, zero opacity, offscreen placement, and clipping. Compare
observations and verdicts with the reference. Restrict the declared domain or
adjust the probe when evidence identifies a difference. Advertise the Galen
`visible` predicate only after its own evidence supports that claim.

#### The current cleanup bound is best-effort

**Doggylump and Telefono.** The implementation documents a best-effort
30-second case budget with a five-second cleanup reserve. Synchronous
termination and directory removal can overrun it. Python cancellation waits for
the native worker to finish, preserving ownership while cleanup proceeds. That
ownership choice is defensible, but callers need an accurate account of the
guarantee.

**Recommendation.** Make issue #25 an explicit dependency of the strict
lifecycle acceptance criterion in step 1.2.2. Either demonstrate bounded
behaviour or document the residual and its user-visible consequences. Do not
carry an unresolved strict-bound assumption into scheduling, shrinking, or
reuse.

### 🟡 Significant concerns

#### Adapter ownership complexity has grown substantially

**Pandalump, Wafflecat, and Dinolump.** The 1.1.2 record reports net code
growth from 11,799 to 18,676 lines during review remediation, about 58 per
cent. The measure includes tests, scripts, verification, and support code. It
is not a production source count, but it does show the integration cost of
detached daemon ownership, process attribution, cleanup, protocol validation,
deadlines, and quarantine. The terms of reference classify agent-browser as a
proposed mechanism, so it remains open to reconsideration.

**Recommendation.** Keep the working adapter while it supports the next
representative experiment. Before warm reuse or further process-management
investment, revisit ownership and cost. If either blocks progress, compare one
alternative through the existing measurement boundary. Require evidence of
simpler ownership, reliable measurement, or materially better execution cost to
justify a replacement. A general browser plugin layer is not currently
warranted.

#### Integer geometry may exclude useful width checks

**Telefono and Wafflecat.** Object admission validates the complete rectangle,
including position and height, before classifying width. An element with an
integer width but a fractional horizontal position may consequently be
inconclusive. A centred 720-pixel element in a 1,281-pixel containing block is
one plausible case. This matters when later exploring neighbouring viewport
widths.

**Recommendation.** Use the responsive fixture to check odd and even widths,
fractional positions, percentage tracks, and fractional measured widths.
Compare the observations with the pinned reference. If an integral width is
usable independently of fractional position, narrow the admission condition.
Keep inconclusive results where the required measurement cannot be interpreted
faithfully. Do not add a general numeric abstraction without evidence that it
is needed.

#### Stability means sampled geometry stability

**Telefono and Buzzy Bee.** The adapter samples selection, displayed state,
geometry, viewport, and transforms across commands and compares geometry around
two animation frames. This establishes useful sampled evidence. It does not
establish that one DOM node supplied all observations or that displayed state
remained unchanged while geometry stayed constant.

**Recommendation.** Describe the guarantee in terms of sampled geometry and
declared readiness. Add one deterministic fixture that replaces a selected
element or changes its displayed state while preserving dimensions. If that can
produce an incorrect pass, consolidate only the observations required to close
the demonstrated gap. A general DOM mutation tracker is unnecessary.

#### Test-only storage instrumentation is in the public result

**Pandalump and Dinolump.** Every normal batch reads a local-storage sentinel,
and `CaseResult` exposes it to Python. This supports a useful isolation
experiment, but it is unrelated to evaluating a width assertion and can make
storage availability an accidental dependency.

**Recommendation.** Move sentinel observation into the isolation fixture or
test-specific probe. A fixture can deliberately expose a wrong width when it
detects leaked state, allowing the public check to demonstrate contamination
without a test-specific result field. Preserve a negative control that proves
the experiment detects leakage.

#### Performance evidence should precede pool complexity

**Buzzy Bee and Wafflecat.** The roadmap places the pool experiment after
fixture restoration and concurrency. The current fresh-session implementation
already provides a baseline for deciding whether those investments are useful.

**Recommendation.** During the representative Phase 1 experiment, record
elapsed time, completed and inconclusive cases, peak browser-tree memory, and
cleanup failures or residual processes. A few repeated runs of a small workload
are enough to assess whether Phase 2 discovery appears feasible. Dashboards and
benchmark infrastructure are not required.

#### Design and roadmap status text has drifted

**Dinolump and Telefono.** The roadmap introduction said every implementation
task remained open, while its checkboxes marked 1.1.1 and 1.1.2 complete. Parts
of the design describe the original scaffold as the baseline, while §14 records
the delivered width subset. ADRs 0001 and 0002 remain labelled proposed even
though their text contains later amendments and implementation decisions. The
guide's runtime version claims also need to track the tested installation
evidence.

The design additionally needs clear distinctions between rejected empty source,
an empty runtime selection, and cancellation. The current compiler rejects
empty contracts, while the wider design describes a runtime `no_assertions`
outcome. Python cancellation currently attaches a completed native
`CaseResult`. The future design describes a partial aggregate `RunReport`.

**Recommendation.** Reconcile status and capability descriptions in the
existing documents alongside relevant changes. Record owner acceptance only
where evidence of acceptance exists. Keep implementation, proposals, and
unresolved decisions visibly distinct. Clarify the result distinctions without
creating a separate documentation programme.

### 🟢 Improvements with modest cost

#### Reuse interval semantics for height

**Pandalump and Telefono.** When height is implemented, reuse the width
interval semantics where their contracts match. Keep axis-specific observations
and diagnostics. Add a distinguishing test that rejects reading the wrong axis.
Reuse the production proof if it covers the shared classifier.

#### Grow positive production syntax evidence with features

**Telefono and Dinolump.** The production page comparison has one accepted
page. Add complete-page positive cases as materially different forms become
supported, particularly singleton and bounded ranges. Preserve separate
coverage denominators. No numerical target is needed.

#### Bring independent installation into Phase 1

**Dinolump and Doggylump.** The Python installation experience is part of the
primary product. If the existing maturin setup permits it cheaply, demonstrate
a clean wheel installation and failing example on one declared configuration.
Establish whether the Python user can follow browser prerequisites and
understand the result without a Rust or Java development environment. Defer a
release matrix and automated publishing workflow.

### 💡 Positive findings

The Python extension boundary, separation of observations from evaluation,
independent oracle, explicit capability exclusions, pure verified classifier,
and fresh-session baseline have each helped keep claims bounded or expose
incorrect assumptions. Retain these boundaries while the evidence continues to
support them.

Gallus may ultimately be most distinctive through small counterexamples that
explain responsive failures. This supports the roadmap's ordering of viewport
discovery before browser reuse, while making the first realistic discovery
experiment the next product question.

## Trade-off and recommended path

Telefono's demand for semantic correctness conflicts with Wafflecat's concern
that the project is accumulating machinery before proving practical value. The
experiments support both concerns. Weakening reference correspondence would
undermine the verdicts, while expanding infrastructure without representative
evidence risks over-investing in a basic assertion.

Keep the correctness mechanisms that have already exposed real edge cases.
Apply them next to a representative responsive defect. Use that result to
choose which predicate, measurement, lifecycle, or discovery capability to
build. Require each substantial addition to prevent an identified failure,
enable a user workflow, or settle a documented decision.

## Priority actions

1. Exercise one representative responsive defect through the existing Python
   API, with reproducible passing and failing viewport cases.
2. Establish live displayed-state correspondence for the existing width
   predicate, including missing and hidden targets.
3. Use the same fixture to resolve fractional geometry and axis-relevant
   measurement questions.
4. Complete lifecycle guarantees, cancellation semantics, and removal of
   fixture-specific instrumentation from ordinary results.
5. Demonstrate independent wheel installation and record a fresh-session
   execution baseline.
6. Proceed to viewport discovery and reduction using the responsive fixture.
   Defer warm reuse until measurements justify it.

The review recommends continuing Gallus with its five goals intact. Its next
important evidence should show that it can find and explain a responsive defect
that a developer might otherwise miss.
