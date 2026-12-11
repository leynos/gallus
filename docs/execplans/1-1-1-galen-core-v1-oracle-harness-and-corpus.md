# 1.1.1 Establish the pinned `galen-core-v1` oracle harness and seed corpus

This ExecPlan (execution plan) is a living document. The sections `Constraints`,
`Tolerances`, `Risks`, `Progress`, `Surprises & discoveries`, `Decision log`,
`Outcomes & retrospective`, `Conformance basis`, and `Verification plan` must
be kept up to date as work proceeds.

Status: APPROVED for implementation (2026-12-08); implementation delivered and
merged (2026-12-11, squash `e16dcc4`), and roadmap 1.1.1 checked on the owner's
instruction (decision D20). Decisions D1, D2, D5, D6, D8, and D9 were accepted
by the owner on 2026-12-08. The plan itself was approved on 2026-12-08 by an
explicit instruction to begin implementation. Decision D7 remains a proposed
decision record until the owner accepts it.

Branch: `1-1-1-galen-core-v1-oracle-harness-and-corpus`

Roadmap item: `1.1.1` in `docs/roadmap.md`.

## Purpose / big picture

Gallus is a planned Python library, with a Rust core, for stating layout
contracts and checking them in real browsers. It promises that a declared
subset of the Galen Framework's specification language means the same thing in
Gallus as it does in Galen. Galen is an existing Java layout-testing tool; the
design treats one pinned Galen build as the *oracle*, meaning the reference
implementation whose answers decide what is correct.

Today the repository holds only a Rust scaffold: `src/lib.rs` exposes a
`greet()` stub and `tests/stub.rs` holds one placeholder test. Nothing can ask
Galen a question, and nothing records what Galen answered. Roadmap task 1.1.2
(the first width check from Python) cannot be judged correct until that
reference exists.

This plan delivers the reference, and nothing else. After it is implemented, a
contributor can do three things that are impossible today:

1. Run `make test` on a machine without Java and see a committed *corpus*
   (versioned examples with Galen's recorded answers) replayed against a small
   reference evaluator. The replay passes for the correct evaluator and fails,
   at exactly the witnesses that matter, for a deliberately wrong evaluator
   that treats an upper bound as exclusive.
2. Run `make oracle-verify` on a machine with a Java Development Kit (JDK) and
   Maven, and see the pinned Galen build asked every corpus question again,
   with any drift from the committed answers reported as a failure.
3. Read, for any corpus case, where its source text came from, which licence
   covers it, which Galen build and Java runtime answered, and what the answer
   was.

A small example makes the central claim concrete. For the specification line
`width 240 to 720 px` and an element that is present and displayed, the pinned
Galen build is asked about widths 239, 240, 720, and 721. The expected recorded
answers are fail, pass, pass, fail. An evaluator that uses `width < 720`
instead of `width <= 720` agrees at 239, 240, and 721 but disagrees at 720. The
harness must report that disagreement. If it reports nothing, the harness
cannot tell a right implementation from a plausible wrong one, and the task has
failed.

The harness must also never confuse three different things: Galen accepted the
input, Galen rejected the input, and the harness itself failed to obtain an
answer (Java missing, a crash, a timeout, malformed output). The third is never
evidence about the input.

Existing behaviour is preserved except that `tests/stub.rs`, whose own comment
says to delete it once real tests exist, is removed.

### Out of scope

- A Galen parser, a typed intermediate representation (IR), a production
  evaluator, the Python package, a browser adapter, or any public Rust
  interface. These belong to roadmap 1.1.2 and later. The `greet()` stub is
  untouched.
- Deciding what the `galen-core-v1` profile admits. This task records what
  Galen does (decision D8).
- Fractional measurements, real browsers, and agreement between Galen's
  Selenium measurements and Gallus's (browser correspondence, roadmap 1.2.1).
- Held-out cases that implementers may not edit (roadmap 4.2.2), though the
  corpus layout must not prevent them.
- Grammar-generated sources, mutated malformed sources, and real HTML
  fixtures, which `docs/gallus-design.md` §7.2 lists for later corpus growth.
- Imports, properties files, section filters, tags, and scripted expansion in
  page specifications.
- A hosted continuous-integration job that runs the live oracle (decision D6).
- Any Verus or Kani proof, and any prover wiring (decision D5).
- Correcting `docs/users-guide.md`, which still describes a project template.

## Constraints

- Implementation begins only after the owner approves this plan. No standing
  instruction authorizes earlier execution.
- The roadmap checkbox for 1.1.1 in `docs/roadmap.md` stays unchecked until
  every acceptance item in `Validation and acceptance` has passed and its
  evidence is recorded here. Planning does not tick it; the owner's 2026-12-11
  instruction (D20) accepted the recorded evidence and completed the tick.
- Java, Maven, and Galen are development-only. Nothing under `src/` may depend
  on them, and `make test`, `make lint`, `make typecheck`, and `make check-fmt`
  must pass on a machine with no JDK. This preserves roadmap 1.3.1 ("normal
  checks do not require Java").
- No public Rust interface is added or changed. The harness lives in an
  integration-test binary under `tests/conformance/`; `src/lib.rs` is not
  modified.
- No source-compatibility machinery of any kind: the crate is unreleased
  (version 0.1.0, no release tag) and has no external consumers.
- The oracle's answers are never authored or edited by hand. Files under
  `tests/conformance/corpus/galen-core-v1/expected/`, and the seal in the
  corpus manifest, are written only by `make oracle-record` from the pinned
  Galen build. A golden expectation is never weakened to make a check pass
  (`docs/gallus-design.md` §13). When an author's prediction disagrees with the
  oracle, the prediction is corrected, never the recorded answer.
- Upstream Galen material copied into the corpus keeps its Apache-2.0
  attribution: a copy of the licence, the origin repository, commit, and path
  for each derived case, and a statement of what was changed. This repository
  itself is ISC-licensed (`LICENSE`).
- Repository rules in `AGENTS.md` apply in full: no file over 400 lines; every
  module starts with a `//!` comment; no `unsafe`; `expect_used` and
  `unwrap_used` stay denied outside tests; lints are not silenced except as a
  last resort with an item-scoped `#[expect(..., reason = "...")]`; every
  `assert!` family call carries a message; comments and documentation use en-GB
  Oxford spelling.
- Environment variables are not read with `std::env::var` (denied in
  `clippy.toml`) and tests do not mutate the process environment. The child
  Java process receives a cleared environment through `Command::env_clear`,
  which is the one permitted form of environment configuration. The location of
  the oracle build is passed to the adapter as a value, never discovered from
  the environment.
- Dependencies use caret requirements only. The authorized additions are
  listed in `Interfaces and dependencies`; anything else needs escalation.
- The corpus directory `tests/conformance/corpus/` is excluded from CodeScene
  analysis (owner requirement, decision D19). It is not excluded from
  CodeRabbit review: corpus changes are reviewed like any other change.
- `typos.toml` is generated and must not be edited by hand. Narrow spelling
  exceptions go in `typos.local.toml`.
- `docs/execplans/documentation-foundation.md` is a completed historical plan
  and must not be edited.
- The Lody daemon, build-admission services, and other agents' processes are
  not to be stopped, signalled, or reconfigured. `RUSTC_WRAPPER` is not
  overridden. No isolated Cargo cache is created.

## Tolerances (exception triggers)

The comparison base is `origin/main` at `dde1d47`. This ExecPlan file is
excluded from every count. Counts use net lines (additions minus deletions) per
category, measured with:

```sh
git diff --numstat dde1d47...HEAD -- . ':!docs/execplans/'
```

Each changed path belongs to exactly one category by this whole-file rule:

- Code: `tests/**/*.rs`, `tests/**/*.feature`, `tools/galen-oracle/src/**`,
  and `Makefile`.
- Test data: hand-authored case files under
  `tests/conformance/corpus/galen-core-v1/cases/`.
- Configuration: `Cargo.toml`, `.config/nextest.toml`,
  `tools/galen-oracle/pom.xml`, `tools/galen-oracle/settings.xml`, `.gitignore`,
  `typos.local.toml`, and any CodeScene configuration under `.codescene/`.
- Documentation: everything under `docs/` except `docs/execplans/`, plus
  `README.md`, the corpus `README.md`, and provenance notices.
- Generated and excluded from all budgets: `Cargo.lock`,
  `tools/galen-oracle/SHA256SUMS`, the corpus `manifest.json` and files under
  `expected/` (both written by the recorder), `insta` snapshot files
  (`*.snap`), and the verbatim Apache-2.0 licence text.

No comparable history exists for sizing. The only prior plan,
`docs/execplans/documentation-foundation.md`, was documentation-only, set no
size, time, or iteration budget, and forbade code. The budgets below are first
estimates from the survey in `Context and orientation`. The design review
judged the first draft's code and data estimates too low for twelve modules
under a 70-line function limit and a complexity threshold of 9, so they were
re-based before approval, with about one quarter contingency. Pressure on them
during execution is a signal to revisit scope, not to raise them.

- Files: more than 55 changed non-ExecPlan, non-generated files.
- Code: more than 2,700 net lines. Estimate: about 1,650 lines of Rust across
  thirteen modules including tests, 420 of Java, 50 of Gherkin, 25 of Makefile.
- Test data: more than 1,300 net lines. Estimate: about 60 cases at roughly
  sixteen lines each.
- Configuration: more than 260 net lines. Estimate: about 25 in `Cargo.toml`,
  12 in nextest configuration, 130 in `pom.xml`, 25 in `settings.xml`.
- Documentation: more than 480 net lines. Estimate: about 120 for the decision
  record, 100 for the developers' guide, 60 across the design, context, layout,
  and contents, and 60 for corpus provenance.
- Interface: any need for a `pub` item in `src/`, or for a Cargo feature.
- Dependencies: any crate, Maven artefact, or tool not listed in
  `Interfaces and dependencies`.
- Architecture: any need to run Java during `make test`, to hand-edit an
  expected file or the seal, to build Galen from source, or to change the
  pinned Galen identity.
- Oracle disagreement with this plan: if the pinned Galen build's answer for
  any of the six central witnesses (239, 240, 720, 721, absent, not displayed)
  differs from the prediction in `Purpose / big picture`, stop. The oracle is
  right by definition; the design text and this plan must then be corrected
  with the owner before continuing.
- Iterations: a focused test or gate still failing after three fix attempts.
- Time: any milestone exceeding four hours of active work, excluding time
  spent queued for a compile slot.
- Ambiguity: any corpus case whose classification as acceptance, rejection, or
  harness failure is unclear from the rules in `Verification plan`.

Each category is enforced independently; spare capacity in one does not offset
another.

## Risks

- Risk: Galen 2.4.4 targets Java 8 and may misbehave on JDK 21 (reflection
  limits, the bundled Rhino 1.7.7.2 script engine, logging bindings, or
  Selenium classes loading at start-up). Severity: high. Likelihood: medium.
  Mitigation: `EP-M0` exercises both the single-line reader and the
  whole-specification reader (which starts Rhino) on JDK 21 before any Rust is
  written. Contingency, in order: JDK 27 (installed), then a Java 8 container
  under rootless Podman. Either contingency changes the recorded runtime and
  needs owner approval.
- Risk: the committed expected answers drift from Galen, or are edited by
  hand, and ordinary gates keep passing because they only replay the record.
  Severity: high. Likelihood: medium. Mitigation: the recorder writes a *seal*
  into the corpus manifest (digests of every case file, every expected file,
  the oracle class path, and the adapter sources). The Java-free tier checks
  the seal, so hosted CI fails when a case, the adapter, or the pin changes
  without re-recording, and a hand edit needs a second, visible edit to the
  seal. `make oracle-verify` re-asks every question. Residual gap: a determined
  hand edit of both files is caught only by the live tier, which no hosted job
  runs (decision D6).
- Risk: verification rots because it fails for reasons unrelated to Galen,
  such as a routine JDK patch update, and contributors stop running it.
  Severity: high. Likelihood: high if unaddressed. Mitigation: only the Java
  feature release (21), the class-path digest, the adapter digest, and the
  explicit configuration are enforced. The full JDK vendor and version are
  recorded once in the manifest as information.
- Risk: the child process deadlocks or is orphaned: a full output pipe blocks
  the Java process while the parent waits, or a killed test leaves a Java
  process running on a shared host. Severity: high. Likelihood: medium.
  Mitigation: the adapter writes its response to a file; its standard output
  and error are redirected to files, never pipes; it halts itself at its own
  deadline; the parent kills and reaps on expiry; the timeout test asserts the
  child was reaped.
- Risk: Galen reads ambient configuration (a `galen.config` file in the
  working directory or home directory), which changes the `~` tolerance and
  whether visibility is checked. Severity: medium. Likelihood: medium.
  Mitigation: the child runs in a fresh run directory with `user.home` pointing
  at another empty directory, a cleared environment, and explicit property
  values; the adapter echoes the effective values and the harness rejects a
  mismatch. `EP-M0` plants decoy configuration files to prove the isolation.
- Risk: Maven resolves a different transitive jar than the one recorded, or a
  contributor's mirror settings substitute another repository. Severity:
  medium. Likelihood: low. Mitigation: a committed
  `tools/galen-oracle/settings.xml` names Maven Central only; Maven runs with
  strict checksums and a cleared environment; the Rust adapter verifies every
  jar against `tools/galen-oracle/SHA256SUMS`, in both directions, at every
  launch.
- Risk: Maven plugins are code that runs at build time and are pinned by
  version, not by digest. Severity: medium. Likelihood: low. Mitigation: pin
  every plugin version in `pom.xml`; run Maven with a cleared environment so no
  credential is exposed; `EP-M0` evaluates whether Maven 3.9's trusted-checksum
  support can cover plugins and records the finding. Residual risk is accepted
  for a developer-only tool and stated in the decision record.
- Risk: Maven Central stops serving a jar from this 2019 dependency set.
  Severity: medium. Likelihood: low. Mitigation: the checksum file proves
  integrity whatever the source; `EP-M0` records the jar count and size so the
  owner can archive `target/galen-oracle/lib/` outside the repository.
- Risk: old transitive dependencies (Selenium 3.14.0, Jackson 2.9.7) carry
  known vulnerabilities. Severity: low. Likelihood: high. Mitigation: they run
  only on a developer machine, on repository-controlled input, with no network
  use at run time and no installation outside `target/`. They never ship.
- Risk: the corpus encodes Galen's parsing quirks (for example a missing `px`
  accepted after `>`), and a later reader mistakes a recorded quirk for a
  feature the profile promises. Severity: medium. Likelihood: medium.
  Mitigation: every case carries a `disposition` of `core` or `quirk`; quirks
  are excluded from agreement counts and reported separately (decision D8).
- Risk: Galen keeps configuration in static singletons, so an answer could
  depend on the order of queries within one batch. Severity: medium.
  Likelihood: low. Mitigation: `EP-M3` records once in file order and once in
  reversed order and requires identical answers.
- Risk: adding the first dependencies makes the first build slow while compile
  slots are shared with other agents. Severity: low. Likelihood: high.
  Mitigation: allow for queueing in time budgets; never start a second build to
  "help".
- Risk: `rstest` strips `#[expect]` attributes from generated cases, which
  conflicts with the rule preferring `#[expect]` over `#[allow]`. Severity:
  low. Likelihood: medium. Mitigation: structure tests so no lint suppression
  is needed; if one is unavoidable, stop and record the conflict rather than
  adding a blanket `#[allow]`.

## Progress

- [x] (2026-12-08) Reconnaissance completed: repository survey, upstream
  document reconciliation, Galen source research at the pinned commit, and host
  tool checks.
- [x] (2026-12-08) Initial draft written and committed (`389b1c1`).
- [x] (2026-12-08) Expert design review held (three independent reviewers) and
  its accepted findings applied; see decisions D11 to D18 and the
  `Revision note`.
- [x] (2026-12-08) Owner accepted decisions D1, D2, D5, D6, D8, and D9.
- [x] (2026-12-08) Plan approved by the owner for implementation. Decision D7
  remains proposed: the ADR will be written with status `Proposed` and awaits
  the owner's separate acceptance.
- [x] (2026-12-08) `EP-M0` feasibility probe: pinned Galen answers the central
  witnesses on the recorded JDK under isolated configuration. Go on JDK 21;
  identical answers on JDK 27. See `Artefacts and notes`.
- [x] (2026-12-09) `EP-M1` pure comparison core and negative controls pass
  without Java. The recorded tier ran 91 tests (91 passed, 7 skipped) and the
  full eleven-gate commit suite passed on the final tree.
- [x] (2026-12-09) `EP-M2` oracle adapter, pinning, and the six central
  witnesses recorded. The adapter and pin verification are complete; recording
  succeeded twice with identical output, and the final gate suite passed.
- [x] (2026-12-09) `EP-M3` seed corpus breadth recorded and sealed. All 64
  cases are authored and recorded; the seal, provenance, reverse-order, and
  cross-runtime checks pass, and the final gate suite passed.
- [x] (2026-12-09) `EP-M4` recorded replay, live verification, and behavioural
  acceptance. The recorded tier and all six live tests pass; the seal and
  seeded-fault transcripts are recorded, and the final gate suite passed.
- [x] (2026-12-11) `EP-M5` documentation, decision record, and delivery
  closure; roadmap 1.1.1 ticked. Pull request #12 merged as squash `e16dcc4`
  after the final review remediation; roadmap 1.1.1 is checked on the owner's
  instruction (D20), with the CodeScene project exclusion to confirm in the
  first post-landing analysis.

## Surprises & discoveries

- Observation: the pinned Galen commit has no downloadable build.
  Evidence: `pom.xml` at `6c7dc1f` declares `2.4.5-SNAPSHOT`; Maven Central
  lists `galen-core` up to 2.4.4 and no 2.4.5; the commit is the release
  plugin's "prepare for next development iteration" step, one commit after tag
  `galen-2.4.4`, and GitHub's comparison shows six changed files, all `pom.xml`
  version fields. Impact: decision D1.
- Observation: Galen's test doubles for a page are not published.
  Evidence: `MockedPage`, `MockedPageElement`, and their absent and invisible
  variants live under `galen-core/src/test`; Central publishes no test jar.
  Impact: the adapter supplies its own `Page` and `PageElement` implementations
  (about twelve and nine methods respectively).
- Observation: Galen measures element size as whole numbers.
  Evidence: `SpecValidationSize` reads `element.getArea().getWidth()`, and
  `Rect` holds `int` fields. Impact: the shared observation record uses integer
  CSS pixels for this slice.
- Observation: Galen compares an observed value with a bound by scaling a
  `double` by ten to the bound's precision and truncating toward zero to an
  `int` (`RangeValue.convertValue`). Impact: the proof statements carried
  forward to 1.1.2 must model that computation, not an idealized one.
- Observation: Galen's range parser is more permissive than the illustrative
  grammar in `docs/gallus-design.md` §5.2. Evidence (by reading source, to be
  confirmed by the oracle in `EP-M3`): `width > 100` parses without `px`;
  non-numeric text before the first digit is skipped; a leading `-` is
  accepted. Impact: recorded as `quirk` cases; the design grammar is not
  changed by this task (decision D8).
- Observation: the host had no Java when planning began; the owner then
  installed OpenJDK 21.0.13 (default `java`, `javac`, and Maven 3.9.9 runtime)
  and OpenJDK 27.0.1 with its compiler. JDK 21 is the oldest release available
  on Rocky 10. Both compilers accept `--release 8` with an obsolescence
  warning. Impact: decision D2.
- Observation: Verus is not installed on the host and the repository
  configures neither Verus nor Kani (Kani is installed but unwired). Impact:
  decision D5.
- Observation: `AGENTS.md` says the nextest configuration serializes
  compiler-spawning tests, but only the `ui` profile does. Impact: the
  live-oracle tests need their own serialized test group.
- Observation: `make spelling` checks tracked files only, so a new document
  can pass while untracked and fail once committed. Evidence: the first draft
  of this plan passed, then failed on a hyphenated word after `git add`.
  Impact: stage new files before running the spelling gate.
- Observation (`EP-M0`): ambient `galen.config` files do change answers.
  Evidence: with `galen.range.approximation=5` and
  `galen.spec.global.visibility=false` planted in the working directory, the
  probe reported range 98 to 102 for `~ 100`, treated an absent element as
  width 0, and passed `width` for a present but hidden element. Calling
  `GalenConfig.setProperty` before parsing overrode both decoy values. Impact:
  the adapter must set every enforced property explicitly after config load,
  echo the effective values, and run in a fresh directory with an empty
  `user.home`; a `galen.config` written into the run directory is a second
  layer, not the only one.
- Observation (`EP-M0`): the pinned build runs cleanly on JDK 21 and JDK 27.
  Evidence: both printed fail, pass, pass, fail for widths 239, 240, 720, 721,
  produced the absent and not-visible messages, read a whole specification
  through Rhino, and exited 0 with empty standard error. Impact: D2's runtime
  choice stands.
- Observation (`EP-M0`): the resolved closure is 38 jars, about 15 MiB.
  Evidence: `dependency:copy-dependencies` output; `dependency:tree` shows no
  version ranges. Impact: the class-path digest and `SHA256SUMS` cover 38 files.
- Observation: Maven 3.9's trusted-checksum support can verify every resolved
  artefact, plugins included, through the Resolver post-processor, but it
  requires a recorded summary file tied to the local-repository layout. Impact:
  the project keeps pinned plugin versions and verifies only the run-time class
  path in Rust; the residual plugin risk is stated in the decision record, as
  D17 anticipated.
- Observation: CodeScene exclusions are a project setting under
  "Exclusions & Filters", not a committed repository file; "Exclude content"
  matches the whole path. Impact: `AC-codescene` needs the owner to enter
  `tests/conformance/corpus/**` as excluded content, or to confirm an
  equivalent project-level setting. A `.codescene` rule file cannot satisfy the
  requirement by itself.
- Observation: the pinned oracle confirmed the predicted parsing quirks.
  Evidence: `width > 100` parses without `px`, `width abc100 px` parses as
  exact 100, `width -10 to 10 px` parses between -10 and 10, and `visible 123`
  is rejected with "This spec doesn't take any arguments". Impact: these are
  recorded as the four `quirk` cases.
- Observation: Galen's original text is needed to distinguish `~ n` from a
  computed inclusive range. Evidence: `Range` stores `~ 100` as `98 to 102`
  with type `BETWEEN`, so the adapter inspects the range text after the spec
  keyword. Impact: the normalized structure keeps the `approximate` form
  without changing the bounds Galen computed.
- Observation: inconsistent indentation is rejected, but unusual consistent
  indentation is accepted. Evidence: a child indented two spaces under a
  four-space parent was rejected at line 7 ("Inconsistent indentation"), while
  a uniformly two-space section body was read normally. Impact: the
  page-structure corpus uses a genuinely inconsistent source for its rejection
  case.
- Observation: the implementation exceeds the code-size tolerance. Evidence:
  about 6,300 lines of Rust including tests, about 730 of Java, and the
  Makefile and feature file, against a 2,700-line code budget. The estimate
  assumed thirteen modules; the required tables, property tests, corpus
  integrity cases, behavioural scenarios, and the Java page double each add
  real code. The 400-line file rule forced further splitting into `query`,
  `answer`, `prediction`, `corpus_check`, `run_dir`, `witness`, and separate
  test modules. Impact: recorded as an exception trigger for owner review, not
  silently re-based. The test-data budget is respected at about 580 lines.
- Observation: the oracle answered all 64 planned cases exactly as predicted
  on the first full probe. Evidence: a Python check built one request from the
  full scratch corpus, ran the adapter, and compared acceptance, structures,
  and semantic verdicts: zero mismatches, two unmodelled decimal cases. Impact:
  predictions were not adjusted to the oracle.
- Observation: the changed-file budget was crossed by one file at the end.
  Evidence: 56 non-generated, non-ExecPlan files against a 55-file trigger. The
  400-line rule forced the comparison tests out of `compare.rs` into
  `compare_tests.rs` after a Clippy repair pushed the combined file to 409
  lines. Impact: recorded as an exception trigger for owner review, not
  silently re-based; the code-budget exception already required that review.
- Observation: Clippy's pedantic `doc_markdown` treats proper nouns such as
  `Galen`, `Java`, and `JSON` as code unless they are declared valid
  identifiers. Impact: `clippy.toml` gained a narrow `doc-valid-idents` list
  ending in `..`, which extends rather than replaces Clippy's defaults. This
  configures the lint's own vocabulary; it does not suppress it.
- Observation: a seal over only case and expected files would not catch a
  changed adapter or jar list without Java. Impact: the manifest now also
  records the adapter-source and `SHA256SUMS` digests, and the Java-free corpus
  loader recomputes both. A change to either without re-recording fails
  `make test`; the live tier still verifies the jars themselves.

- Observation: the final delivery required five CodeRabbit review rounds after
  the implementation commit. Every finding was documentation or harness
  hardening, not a change to the oracle contract: the corpus profile check,
  quarantine and recording guards, witness filtering, recorder orchestration,
  and build-input documentation. Evidence: all 25 review threads are resolved
  and the completeness assessment stated that no implementation work remained at
  `5c41d85`. Impact: the harness was hardened without changing the recorded
  answers or the canonical query digests.
- Observation: CodeRabbit's approval workflow did not issue a formal approval
  after the last documentation finding was fixed and all threads were resolved;
  the review decision remained a stale `CHANGES_REQUESTED`. Evidence: the
  approval requests returned "the approval workflow will check eligibility and
  readiness" but no `APPROVED` review was submitted. Impact: the owner
  authorized the merge and the roadmap tick (D20); the merge was performed with
  `mergeStateStatus: CLEAN`, required checks green, and an exact-head guard,
  and the stale decision is recorded as a service-workflow limitation rather
  than an unresolved finding.

## Decision log

- D1. Decision: use `com.galenframework:galen-core:2.4.4` from Maven Central
  as the executable form of the design's pin
  `6c7dc1f11d097e6aa49c45d6a77ee688741657a4`, and record both identities.
  Rationale: the pin has no published build, and it differs from tag
  `galen-2.4.4` only in `pom.xml` version fields, so the compiled classes are
  the same code. The rejected alternative, building Galen from source at the
  pin, drags in a Node.js 6 download through `frontend-maven-plugin`,
  decade-old Maven plugins, and a build that upstream only ran on JDK 8, all to
  reproduce a jar that already exists with a published checksum. This clarifies
  `docs/gallus-design.md` §7.1, which names only the commit; `EP-M5` records it
  there and in the decision record. Accepted by the owner on 2026-12-08.
  Date/Author: 2026-12-08, planning agent.
- D2. Decision: record OpenJDK feature release 21 as the oracle runtime and
  compile the adapter with `--release 17`. Enforce the feature release only.
  Rationale: JDK 21 is the oldest release on the host platform, a long-term
  support release, and what `java` and `mvn` resolve to by default. Enforcing
  the full version string would break verification at every quarterly update
  and exclude contributors on another vendor's build. JDK 27 is the first
  contingency. A Java 8 container was considered as the pinned runtime and
  rejected for a solo-maintained project as heavier than the risk warrants; it
  stays the documented fallback. Accepted by the owner on 2026-12-08.
  Date/Author: 2026-12-08, planning agent; revised after review.
- D3. Decision: two tiers. The *recorded* tier replays committed oracle
  answers and runs in ordinary gates without Java. The *live* tier asks the
  pinned Galen build and runs only through `make oracle-verify` and
  `make oracle-record`. Rationale: roadmap 1.3.1 forbids Java in normal checks,
  and hosted CI provisions no JDK. Recording alone would let drift hide;
  live-only would make every gate depend on Java. The two tiers share one
  comparison core. Date/Author: 2026-12-08, planning agent.
- D4. Decision: the harness is one integration-test binary,
  `tests/conformance/main.rs`, organized as ports and adapters, not a new crate
  and not a feature-gated module in `src/`. Rationale: `docs/gallus-design.md`
  §4 says to keep components as modules until a packaging boundary is
  demonstrated. A test binary adds no public interface, no doctest obligations,
  and no compiled code in the library. Known consequence for 1.1.2: an
  integration test sees only `pub` items, so that task must choose how its
  parser and evaluator reach the candidate port, either through a public
  function that projects its IR into the normalized structure defined here, or
  by promoting the harness under the abstraction policy in `AGENTS.md`. This
  plan does not pre-empt that choice. Date/Author: 2026-12-08, planning agent;
  revised after review.
- D5. Decision: no Verus or Kani proof in this task. The witness lemma is
  discharged by exhaustive enumeration over a small domain plus a `proptest`
  property; improved proof statements are recorded for 1.1.2. Rationale: see
  `Formal verification decision`. In short, no stable, production pure kernel
  exists to prove anything about; the only evaluator here is a test-only model
  that 1.1.2 deletes; and the property that carries risk is empirical. Accepted
  by the owner on 2026-12-08. Date/Author: 2026-12-08, planning agent; review
  concurred.
- D6. Decision: no hosted CI job runs the live oracle in this task.
  Rationale: it would need JDK and Maven provisioning, a dependency cache,
  network access to Maven Central, and updates to the workflow contract checks,
  which is a separate reviewable change. The seal (D13) lets hosted CI catch
  most staleness without Java. Recommended follow-up: add the hosted job before
  roadmap 1.3.2 publishes a live conformance matrix. Accepted by the owner on
  2026-12-08. Date/Author: 2026-12-08, planning agent.
- D7. Decision: record the oracle contract as a proposed decision record,
  `docs/adrs/adr-0001-galen-oracle-harness.md`. Rationale:
  `docs/gallus-design.md` §13 names the Galen compatibility contract as a
  decision-record candidate, and these choices are hard to reverse once later
  tasks build on the corpus. Its status stays `Proposed` until the owner
  accepts it; this plan does not self-accept. Date/Author: 2026-12-08, planning
  agent.
- D8. Decision: this task records what Galen does; it does not decide what
  `galen-core-v1` admits. Cases are `core` (the forms named in design §5.1 and
  §5.2, each with an author's prediction) or `quirk` (anything else, with no
  prediction, excluded from agreement counts and reported separately).
  Rationale: profile admission is a product decision tied to the parser in
  1.1.2 and 1.2.1. Recording quirks now is cheap and stops a parser being
  written against the illustrative grammar alone. Accepted by the owner on
  2026-12-08. Date/Author: 2026-12-08, planning agent.
- D9. Decision: only an upstream `SyntaxException` counts as *rejection*. Any
  other exception from Galen is the harness failure `oracle_exception`, and the
  case is quarantined with a written reason. Rationale: Galen throws
  `IllegalArgumentException` and `NullPointerException` on some inputs.
  Treating every exception as "Galen said no" would turn harness bugs and
  upstream crashes into negative syntax evidence, which `docs/gallus-design.md`
  §7.2 forbids. Accepted by the owner on 2026-12-08. Date/Author: 2026-12-08,
  planning agent.
- D10. Decision: the adapter answers a whole batch in one Java process, and
  the harness never keeps a process alive between test functions. Rationale: a
  process per case would cost about a second each. A shared long-lived process
  would need a process-wide handle, which the fixture guidance rules out
  because such a handle is never dropped. One short-lived process per run has a
  clear owner, deadline, and clean-up. Date/Author: 2026-12-08, planning agent.
- D11. Decision: reject the alternative of a Java-owned live tier with a
  data-only corpus and a thin Rust replay. Rationale: the review's strongest
  alternative would remove the subprocess adapter and about a third of the
  Rust. It was rejected because harness failures would become Maven exit codes
  instead of typed inconclusive outcomes, which is the roadmap's first success
  criterion, and because Rust could not query the oracle on demand, which 1.1.2
  and later generated differential cases need. Using Galen's command-line
  distribution was also rejected: it has no seam for supplying observations
  without a browser. Date/Author: 2026-12-08, design review.
- D12. Decision: the candidate port has two operations, `recognize` and
  `evaluate`, and each `core` case carries an author's prediction that the
  test-only candidates are built from. Rationale: the first draft's port could
  only produce semantic disagreement, while the report counted four kinds, and
  its reference model had no stated source of bounds. Author predictions give a
  candidate that is independent of the oracle: the oracle's recorded structure
  is compared *against* the prediction, not used to build the model.
  Date/Author: 2026-12-08, design review.
- D13. Decision: the recorder seals the corpus; the hand-typed per-case hash
  is dropped. Rationale: a hash typed beside the text it covers detects nothing
  and ignored the observation. A recorder-written seal binds each answer to its
  whole query and makes staleness visible without Java. Date/Author:
  2026-12-08, design review.
- D14. Decision: the oracle port returns a result that is total over the
  requested cases by construction, separating whole-batch failures from
  per-case failures. Rationale: a list of pairs permits missing, duplicate, and
  unknown identifiers and forces batch failures to be copied into every case.
  Date/Author: 2026-12-08, design review.
- D15. Decision: the adapter writes its response to a file as one line per
  query; standard output and error go to files; class-path verification happens
  in the Rust adapter at every launch. Rationale: avoids pipe deadlock and log
  pollution, names the culprit when a batch dies part-way, and closes the gap
  between build-time verification and run time. It also keeps checksum logic in
  tested Rust instead of an unlinted Makefile recipe. Date/Author: 2026-12-08,
  design review.
- D16. Decision: recording and verification are separate entry points selected
  by test-name filters (`record::` and `live::`), and verification never
  writes. Rationale: if one filter covered both, verification would re-record
  and always pass. Date/Author: 2026-12-08, design review.
- D17. Decision: Maven stays the resolver, with committed settings.
  Rationale: the review asked whether a committed list of URLs and digests with
  plain `javac` would remove Maven's build-time code execution. It would, at
  the cost of hand-maintaining a transitive closure of several dozen jars.
  Maven with pinned plugins, Central-only settings, strict checksums, and a
  cleared environment is the smaller maintenance burden; `EP-M0` records the
  closure so the choice can be revisited with evidence. Date/Author:
  2026-12-08, planning agent.
- D18. Decision: `docs/users-guide.md` is not changed.
  Rationale: no behaviour a library consumer can observe changes, and the guide
  currently describes a project template. Contributor-facing material goes in
  the developers' guide. Date/Author: 2026-12-08, design review.

- D19. Decision: exclude the corpus directory from CodeScene, and leave it in
  CodeRabbit review. Rationale: owner requirement. The corpus is test data and
  oracle-written records, not code whose health should be scored or trended;
  counting it would distort hotspot and change-coupling results every time it
  is re-recorded. CodeRabbit review stays on because a changed case or answer
  is exactly what a reviewer should see. The repository has no CodeScene
  configuration file today, and whole-path exclusion may be a project setting
  that only the owner can change, so `EP-M2` confirms the mechanism against
  CodeScene's current documentation before choosing it. Date/Author:
  2026-12-08, owner.

- D20. Decision: mark roadmap 1.1.1 complete and deliver the merged harness,
  with the CodeScene project exclusion checked in the first post-landing
  analysis. Rationale: on 2026-12-11 the owner directed a follow-up pull
  request that checks the roadmap item and finalizes this record. The
  completion evidence existed at merge: all eleven gates, 7/7 live tests, green
  hosted CI, and a clean local delta; the CodeScene exclusion is an external
  project setting, so its confirmation is recorded as a post-landing check
  rather than a delivery blocker. Date/Author: 2026-12-11, owner instruction
  recorded by the implementation agent.

## Outcomes & retrospective

Implementation status (2026-12-11): delivered and merged. Pull request #12
squashed into `main` as `e16dcc4`; the post-merge `Coverage (main)` run
succeeded. The harness, Java adapter, pin verification, 65-case corpus,
acceptance evidence, behavioural scenarios, and documentation are implemented
and in the delivered tree. The recorded tier replays every answer without Java,
the live tier re-asks every case with no drift, recording is deterministic, and
the full eleven-gate commit suite passed on the final head. On the owner's
instruction (D20) roadmap 1.1.1 is checked. The CodeScene project exclusion
remains an external setting to verify in the first post-landing analysis; the
repository still has no committed CodeScene configuration.

### Result against the purpose

The harness now answers all three questions the plan set. The recorded tier
replays all 65 committed answers without Java; the reference candidate agrees
with every comparable case (59), while quirks and unmodelled cases are reported
but not compared, and every required partition has an eligible case. The live
tier re-asks all 65 questions of the pinned Galen 2.4.4 build on OpenJDK 21 and
reports no drift. The negative controls have exact footprints: the
exclusive-upper mutant disagrees only where an inclusive upper bound is met
(including `dim-width-range-720`), the exclusive-lower mutant only at inclusive
lower bounds, the accept-everything candidate only on rejected sources, and the
flipped-flag candidate only on accepted dimensions with an upper bound. A
seeded classifier fault that maps a non-zero exit to a rejection is caught by
the exit-status table. A hand edit of one observation is caught by the seal
even before the semantic checks.

### Evidence

- Final commit-gate run (2026-12-09, HEAD `ec557f8` plus the staged tree):
  `make check-fmt`, `make lint`, `make typecheck`, `make test`, `make test-ui`,
  `make test-workflow-contracts`, `make spelling`, `make markdownlint`,
  `make nixie`, `make audit`, and `make rust-audit` all exited 0. Logs are under
  `/tmp/*-gallus-1-1-1-galen-core-v1-oracle-harness-and-corpus.out`.
- `make test` ran 91 tests: 91 passed, 7 skipped (the ignored `live::` and
  `record::` tests); the all-feature doctest run passed.
- `make oracle-verify` ran 6 live tests: all passed. They re-asked every case,
  confirmed reverse-order agreement, reported `oracle_timeout` at a
  one-millisecond deadline, reported `pin_mismatch` for an in-memory manifest
  change, and reported `oracle_unavailable` for a missing Java program.
- `make oracle-record` recorded all 64 cases from the pinned Galen 2.4.4 build
  on OpenJDK 21.0.13.1 and wrote four expected files plus `manifest.json`. A
  second run passed and left the corpus unchanged.
- Cross-runtime: identical 130 response lines on JDK 21 and JDK 27 apart from
  the informational runtime header fields. Reverse query order: zero
  differences across the 64 answers.
- Seal: a temporary edit of `dim-width-range-720`'s observation made the
  recorded tier fail with `BrokenSeal` naming `cases/dimension-semantics.json`;
  the edit was reverted.
- Assessment remediation (2026-12-09): the classifier now fails every requested
  case when any answer is missing; the recorder refuses a non-quarantined case
  failure; a core line-mode `visible` syntax case brings the corpus to 65 cases
  (26 line-mode syntax: 22 core and 4 quirk; 35 validation; 4 page-structure),
  giving 59 comparable cases and a 16/16 structural denominator; and the
  witness property now draws ordered 32-bit pairs and checks the
  exclusive-lower as well as the exclusive-upper mutant. On this tree
  `make test` ran 94 tests (94 passed, 8 skipped), `make oracle-verify` passed
  7/7, and an altered live answer for `syntax-visible-line` with a matching
  updated seal made `live::verify_recorded` fail naming that case; the recorded
  answer was then restored.
- Pre-merge-check remediation (2026-12-10): the witness range filters excluded
  cases; the header pin and inconsistent-observation rules have default-tier
  tests; wire parsing moved to `wire.rs`; the answer-variant and live
  uniqueness tests were strengthened; Java package and class documentation was
  added; and the developer guide and repository layout were updated. The
  height-range witness regression fails when the exclusion filter is removed
  (exit 100, naming the missing height at-upper witness), and the rename
  recording regression loads the resulting corpus and keeps non-JSON expected
  files. On this tree `make test` ran 103 tests (103 passed, 8 skipped) and all
  eleven commit gates pass.
- Final delivery (2026-12-11): PR #12 merged as squash `e16dcc4` from accepted
  head `428893f`; hosted `build-test` passed on that head, `mergeStateStatus`
  was CLEAN, all 25 review threads were resolved, and the post-merge
  `Coverage (main)` run succeeded. The final tree carried 103 passing tests (8
  skipped), 7/7 live tests, and the eleven-gate suite. Roadmap 1.1.1 was
  checked by the follow-up pull request on the owner's instruction (D20).
- Red/green evidence: the exact red command output for each milestone was not
  preserved in this record, so the per-milestone red/green claim is unverified.
  The later seeded classifier fault, broken-seal demonstration, and
  recorded-tier failure after the adapter digest change were observed and are
  recorded above.
- Seeded classifier fault: mapping a non-zero exit to a rejected answer made
  the exit-status test fail on the exit-137 and signalled rows; the fault was
  reverted.

### Lessons for task 1.1.2

- Model Galen's fixed-point comparison, not an idealized one: bounds are
  decimal strings plus precision, and Galen scales a double and truncates
  toward zero.
- Reuse the witness catalogue and the `at_upper`/`at_lower` controls; they
  distinguish a plausible exclusive-bound implementation at a single point.
- The page double is deliberately narrow. Add a capability to the adapter
  before adding a feature that needs it, and classify an unsupported operation
  as a harness outcome, not a rejection.
- The four recorded quirks are Galen behaviour, not profile promises; do not
  let a later parser treat them as admitted syntax.

Measured against `dde1d47` (excluding this plan and generated files): 56
changed files, about 582 lines of hand-authored test data, about 212 lines of
configuration (including `clippy.toml`), and about 473 lines of documentation.
The test data, configuration, and documentation budgets are respected. Files
are one over the 55-file trigger: the 400-line rule forced the comparison tests
into their own `compare_tests.rs` during lint repair. Code is about 7,726 net
lines, well above the 2,700-line tolerance. Both exceptions and the
owner-review note are recorded under `Surprises & discoveries`.

## Context and orientation

The inspected base revision is `dde1d47` on `origin/main` ("Add Gallus product
and architecture documents"). The working branch was created from it and holds
only this plan.

### What exists

The repository is a single Cargo package, `gallus` 0.1.0, edition 2024, with no
workspace, no features, and no dependencies of any kind. `src/lib.rs` contains
a crate comment and `pub const fn greet() -> &'static str`. `tests/stub.rs`
contains one placeholder test whose module comment says to delete it once real
tests exist; it does not call `greet()`. A code-graph index of the tree shows
twelve files and no other Rust symbols.

The Rust toolchain is pinned to `nightly-2026-12-03` in `rust-toolchain.toml`,
using the Cranelift code generator and the mold linker for development builds.
`clippy.toml` sets a cognitive-complexity threshold of 9, a 70-line function
limit, at most four function arguments, and disallows reading or writing
environment variables through `std::env`. `Cargo.toml` denies, among others,
`expect_used`, `unwrap_used`, `indexing_slicing`, `string_slice`,
`float_arithmetic`, the lossy cast lints, `print_stdout`, `print_stderr`, and
`missing_docs`. These apply to test binaries too, apart from the test-only
allowance for `expect`, which does not cover helper functions outside a
`#[test]` function.

### Gates as they really are

`make all` runs `check-fmt`, `lint`, `test`, `test-ui`,
`test-workflow-contracts`, then `spelling`. `make typecheck` exists (it runs
`cargo check --all-targets --all-features`) but is not part of `all`.
`make markdownlint` and `make nixie` exist and are not part of `all`.
`make test` uses `cargo nextest` when available and then runs doctests.
`make test-ui` is a deliberate no-op while no `tests/compile_*.rs` exists.
`make lint` runs `shellcheck` over tracked `*.sh` files only, so shell inside a
Makefile recipe is not linted. Hosted CI (`.github/workflows/ci.yml`) runs on
`ubuntu-latest`, provisions no Java, and exercises tests through the coverage
action, not `make test`. No Makefile target mentions Java, Verus, or Kani.

### What the upstream documents say about this task

`docs/roadmap.md` lists 1.1.1 as unchecked, with no deferral attached, and
1.1.2 as its only direct dependant. All 29 roadmap checkboxes are unchecked,
which matches the tree. `docs/gallus-design.md` §7 pins Galen by commit, asks
for the runtime, dependency manifest, configuration, locale, properties,
section filters, and adapter revision to be recorded, and names the
239/240/720/721 witnesses and the exclusive-upper-bound negative control.
`docs/terms-of-reference.md` requires "the revision, runtime, licence
provenance, harness inputs, and normalized outputs" to be recorded for the
pinned Galen dependency. `docs/context.md` defines *compatibility profile*,
*syntax oracle*, *semantic oracle*, *conformance corpus*, *differential
discrepancy*, and the four run statuses `passed`, `failed`, `inconclusive`, and
`error`.

### Reconciled stale or inconsistent statements

- `docs/gallus-design.md` §13 says no ExecPlan skill was available when the
  design was written and asks the implementer to use the then-current template.
  That skill is now available and this plan follows it.
- Design Table 1 cites tree `464fa01`; the current base is `dde1d47`, which
  added only documents. No design statement about the scaffold is falsified.
- The design names a Galen commit only; no document names a release. Decision
  D1 reconciles this.
- `docs/context.md` does not define *witness*, *canonical observation*,
  *negative control*, or *harness failure*, though the design uses the first
  three. `EP-M5` adds them.
- `docs/context.md` uses `passed` and `failed` for run statuses, and calls a
  crash an `error`. This plan uses passed and failed for one oracle verdict on
  one predicate, and follows design §7.2 in treating an oracle crash as an
  inconclusive *harness* outcome. `EP-M5` states the two layers explicitly in
  `docs/context.md` so the words are not confused.
- `docs/gallus-design.md` §7.2 asks for held-out cases; the roadmap schedules
  them in 4.2.2, not here.
- `docs/users-guide.md` describes a rendered project template, while
  `README.md` says it covers current scaffold commands. Out of scope (D18).
- `docs/context.md` calls `galen-core-v1` a *proposed* profile. This task does
  not change that status (decision D8).

### What Galen does at the pin

These facts come from reading Galen's source at the pinned commit. They are
predictions until `EP-M0` and later milestones confirm them by execution.

- `Range.holds` treats `a to b` as inclusive at both ends, `>` and `<` as
  strict, and `>=` and `<=` as inclusive. `~ n` becomes `n - d to n + d`, where
  `d` is the configuration property `galen.range.approximation`, default 2.
- Range bounds are fixed-point: an integer value and a decimal precision.
- `SpecReader.read(String)` reads one specification line.
  `PageSpecReader.read(InputStream, ...)` reads a whole specification and
  always constructs a Rhino script executor. Both signal a syntax error with
  `com.galenframework.parser.SyntaxException`.
- `PageValidation.check(objectName, spec)` returns a `ValidationResult` whose
  `error` is null on success and otherwise carries messages such as
  `"object" width is 721px which is not in range of 240 to 720px`,
  `"object" is absent on page`, and `"object" is not visible on page`.
- The check that an element is present and displayed before measuring it is
  governed by the property `galen.spec.global.visibility`, default true.

### Host tools

Installed on the planning host: `java` and `javac` 21.0.13 (Red Hat build),
`javac` 27.0.1 under `/usr/lib/jvm/java-latest-openjdk`, Maven 3.9.9,
`cargo-nextest`, `kani`, `uv`, and rootless Podman. Not installed: Verus. The
repository configures none of Java, Maven, Kani, or Verus today.

### Signposts

Documents: `docs/gallus-design.md` §§4–7 and §12.1,
`docs/terms-of-reference.md` §6–§8, `docs/context.md` §5 and §8,
`docs/developers-guide.md`, `docs/repository-layout.md`,
`docs/rust-testing-with-rstest-fixtures.md` (fixture scope, `#[once]` cautions,
`#[timeout]` limits, file-driven cases),
`docs/reliable-testing-in-rust-via-dependency-injection.md` (subprocess seam,
`env_clear`), `docs/rust-doctest-dry-guide.md` (why a test binary avoids
doctest obligations),
`docs/complexity-antipatterns-and-refactoring-strategies.md` (bumpy-road and
long-method shapes to avoid in the classifier),
`docs/documentation-style-guide.md` (decision-record template and naming), and
`docs/scripting-standards.md` (applies only if a script is added; this plan
adds none).

Skills for the implementer: `execplans`, `rust-router`, `rust-unit-testing`,
`rust-errors`, `proptest`, `nextest`, `hexagonal-architecture`,
`arch-supply-chain`, `arch-decision-records`, `en-gb-oxendict-style`,
`commit-message`, and `pr-creation`. Load `rust-verification` and `verus` only
if decision D5 is overturned. Use the `codegraph` tools for code navigation.

## Conformance basis

Upstream artefacts, all read at `dde1d47`:

- `docs/terms-of-reference.md`, draft v0.1 dated 2026-12-06: goal G3,
  success criterion S3, constraint C3, and the pinned-Galen dependency row.
- `docs/gallus-design.md`, draft v0.1, revision 2026-12-06: requirement R3,
  gap GAP1, obligations V1 and V2, §5.1, §5.2, §6, §7.1, §7.2, and §12.1.
- `docs/context.md`, companion draft v0.1: vocabulary in §5 and §8.
- `docs/roadmap.md`: task 1.1.1 and its dependant 1.1.2.
- `AGENTS.md` and the guides under `docs/` as governing standards.
- No accepted decision record exists. This plan proposes the first (D7).

Derived requirements:

- `REQ-pin`: the oracle's identity (commit, artefact coordinates, digest of
  every jar, digest of the adapter sources) and runtime inputs (Java feature
  release, Galen properties, locale, time zone, encoding, empty section filter)
  are recorded and enforced; the full JDK vendor and version are recorded as
  information.
- `REQ-provenance`: every corpus case states its origin and licence.
- `REQ-sources`: the corpus holds sources Galen accepts and sources Galen
  rejects, for absolute width and height ranges and for `visible`.
- `REQ-structures`: Galen's parsed result for each accepted source is recorded
  in a normalized form with a stated schema.
- `REQ-observations`: one observation record format feeds both the oracle and
  every candidate, and is covered by the seal.
- `REQ-partition`: every exchange with the oracle is classified as exactly one
  of acceptance, rejection, or harness failure.
- `REQ-control`: the inclusive-bound witnesses expose the exclusive-bound
  evaluator.

Observed gaps at the base: `GAP-no-oracle` (nothing can query Galen),
`GAP-no-corpus` (no recorded reference), and `GAP-no-control` (no evidence that
a comparison would detect a wrong evaluator).

Trace links:

```plaintext
G3 -> R3 -> design §7.1 pin -> REQ-pin -> EP-M2 -> AC-pin
ToR pinned-Galen row -> REQ-provenance -> EP-M3 -> AC-provenance
C3 -> V1 -> REQ-sources -> EP-M3, EP-M4 -> AC-syntax
C3 -> V2 -> REQ-structures -> EP-M2, EP-M3 -> AC-structure
design §6, §7.1 -> REQ-observations -> EP-M2, EP-M4 -> AC-observation
design §7.2 harness outcomes -> REQ-partition -> EP-M1, EP-M2 -> AC-partition
design §7.1 negative control -> V2 -> REQ-control -> EP-M1, EP-M4 -> AC-control
GAP-no-oracle -> EP-M2 -> AC-pin, AC-live
GAP-no-corpus (S3 baseline) -> EP-M3 -> AC-seal, AC-syntax
GAP-no-control -> EP-M1, EP-M4 -> AC-control
```

The `AC-` identifiers are defined in `Validation and acceptance`.

This task supplies the first evidence toward V1 and V2. It does not discharge
them: V1 and V2 concern agreement between *Gallus* and Galen, and Gallus has no
parser or evaluator yet. GAP1 stays open until 1.1.2 and 1.2.1.

## Verification plan

### Abstract model

A *query* is one of two kinds. A *syntax query* is a source text read either as
one specification line or as a whole page specification. A *validation query*
is one specification line, an object name, and an observation.

An *observation* says, for one object: whether it is present, whether it is
displayed, and, when present, its area as integer left, top, width, and height
in CSS pixels. This is Galen's view of a page; it is deliberately narrower than
the design's future `ObservationSet`.

A *syntax answer* is `accepted` with a normalized structure, or `rejected` with
a diagnostic. A *validation answer* is `passed`, or `failed` with a reason
(`out_of_range`, `absent`, `not_visible`, or `other`) and Galen's message text,
or `rejected` when the specification line does not parse. A rejected validation
query counts in the rejection partition, never in the semantic one.

A *normalized structure* for a specification line is its kind (`width`,
`height`, or `visible`) and, for a dimension, a range: an optional lower and an
optional upper bound, each a decimal string with its precision and an inclusive
flag, a unit, and the form the author wrote (`exact`, `between`, `greater_than`,
`greater_than_or_equals`, `less_than`, `less_than_or_equals`, or
`approximate`). Exact is stored as two equal inclusive bounds; approximate is
stored as the bounds Galen computed, with the form retained. For a page
specification it is the ordered object names with locator type and value, the
ordered section names, and each object's ordered specification structures. Only
map ordering and Java object identity are removed. Of a diagnostic, the line
number is compared; Galen's prose is kept for information.

A *case failure* is `oracle_exception` (Galen raised something other than a
syntax error), `unsupported_operation` (the adapter's page double was asked for
something it does not model), or `protocol_violation` (a response line that is
not a well-formed answer for its query). A *batch failure* is
`oracle_unavailable` (no runnable Java or no oracle build), `oracle_timeout`,
`oracle_crash` (the process ended before answering every query, naming the
query in progress), or `pin_mismatch` (the class path, adapter digest, Java
feature release, or echoed configuration differs from the manifest). Together
these are the *harness failures*.

A *comparison* of an oracle result with a candidate's answer is `agree`,
`discrepancy` with a kind (recognition: the candidate rejected what the oracle
accepted; rejection: the candidate accepted what the oracle rejected;
structural: both accepted but the structures differ; semantic: the verdicts
differ), or `inconclusive` carrying the harness failure.

Each `core` case carries an *author's prediction*, written before the oracle is
consulted: for a syntax case, accepted with a structure or rejected; for a
validation case, the structure to evaluate and the witness class (`below_lower`,
`at_lower`, `inside`, `at_upper`, `above_upper`, `absent`, or
`not_displayed`). A `quirk` case carries no prediction.

The *reference model* evaluates a predicted structure against an observation:
absent gives failed-absent; present but not displayed gives failed-not-visible;
otherwise `visible` passes, and a dimension passes exactly when every present
bound is satisfied by the measured value, compared in 64-bit integers. The
model handles integer bounds only; a case with a decimal bound is recorded but
marked `unmodelled` and excluded from model comparison. The *mutant family* is
the reference model with every inclusive upper bound, every inclusive lower
bound, or both, treated as exclusive.

Malformed inputs are classified, not panicked on: bytes that are not a
well-formed response line become `protocol_violation`; a corpus with a
duplicate identifier, a missing or orphan expected record, a broken seal, or a
`core` case without a prediction is a corpus error that fails the run.

### Invariants and lemmas

- `INV-partition` (establishes `REQ-partition`): the pipeline from launch to
  answer is total and single-valued. A launch attempt yields a process outcome
  or `oracle_unavailable`. For every process outcome (exit status or signal,
  response bytes, whether the deadline passed, whether a size limit was
  exceeded) the classifier returns either one batch failure or, for each
  requested case exactly once, one answer or one case failure. The identity
  check then yields the same result or `pin_mismatch`. No stage panics.
- `INV-no-false-rejection` (establishes `REQ-partition`): `rejected` is
  produced only from a response line that says so for that query. Timeouts,
  crashes, missing or duplicate lines, non-zero exits, and malformed output
  never produce an answer of any kind.
- `INV-inconclusive-is-not-agreement` (establishes `REQ-partition`): a harness
  failure always compares as `inconclusive`, whatever the candidate answered,
  and is excluded from every agreement count and denominator. A run fails,
  instead of passing vacuously, when any of these partitions has no eligible
  case: accepted syntax, rejected syntax, structure, passing semantics, failing
  semantics, `visible`.
- `INV-corpus-integrity` (establishes `REQ-provenance`, `REQ-pin`,
  `REQ-observations`): case identifiers are unique; every case has exactly one
  expected record and the reverse; every case has an origin and a licence; every
  `core` case has a prediction; the manifest's seal matches the digests of
  every case file and expected file; each expected record's query digest
  matches the canonical form of its case's whole query, observation included.
- `INV-witness-partition` (establishes `REQ-sources`, `REQ-control`): for
  every inclusive bound in a `core` semantic case set there is an at-bound
  witness and a witness just outside it; the central width range has all seven
  witness classes.
- `L-witness-adequacy` (establishes `REQ-control`): for all 32-bit integers
  `lo <= hi`, evaluated in 64-bit arithmetic so that `lo - 1` and `hi + 1`
  cannot overflow, the reference model for `lo to hi` gives fail, pass, pass,
  fail at `lo - 1`, `lo`, `hi`, `hi + 1`; the exclusive-upper mutant differs
  from it at `hi` and nowhere else among the four; the exclusive-lower mutant
  differs at `lo` and nowhere else; when `lo = hi` the two coincide.
- `L-oracle-inclusive` (establishes `REQ-control`): the pinned Galen build's
  answers for `width 240 to 720 px` at 239, 240, 720, 721 are fail, pass, pass,
  fail. This is an empirical claim, discharged by recording and live
  verification, not by reasoning.
- `L-prediction-agrees` (establishes `REQ-structures`, `REQ-sources`): for
  every `core` case the oracle's recorded answer agrees with the author's
  prediction and, for validation cases, with the reference model.
- `L-control-detected` (establishes `REQ-control`): comparing the recorded
  answers with the exclusive-upper mutant yields a semantic discrepancy for
  exactly the `core` cases whose witness class is `at_upper` on an inclusive
  upper bound, a set that includes `dim-width-range-720`; likewise `at_lower`
  for the exclusive-lower mutant. A candidate that accepts every source yields
  a rejection discrepancy for exactly the rejected `core` syntax cases. A
  candidate whose predicted structures have the upper inclusive flag flipped
  yields a structural discrepancy for exactly the accepted `core` dimension
  cases with an upper bound.

### Axioms (trusted, not verified here)

- `AXIOM-galen-authority`: the pinned Galen build's behaviour defines correct
  answers within the profile (`docs/gallus-design.md` §2). Depends on: every
  expected file.
- `AXIOM-artefact-equivalence`: `galen-core` 2.4.4 on Maven Central was built
  from tag `galen-2.4.4`, and that tag differs from the pin only in `pom.xml`
  version fields. Source: GitHub's tag comparison and the release plugin's
  commit messages. Depends on: decision D1. Not verifiable here without a
  reproducible upstream build.
- `AXIOM-central-integrity`: a jar whose SHA-256 matches
  `tools/galen-oracle/SHA256SUMS` is the jar that was reviewed when that file
  was first written. Depends on: every launch.
- `AXIOM-jvm`: a JDK of the recorded feature release executes Java 8 bytecode
  as specified, identically across vendors and patch levels for the code paths
  used. Depends on: the live tier. Exercised, not proven, by `EP-M0` and by the
  cross-runtime check in `EP-M3`.
- `AXIOM-process`: the operating system delivers a child's exit status and
  honours a kill request. Depends on: the subprocess adapter. Exercised by the
  stub-launcher tests.

Repository-owned logic that builds on these interfaces (the page double, the
normalizer, the classifier, the configuration isolation) is verified against
the real Galen build in the live tier, not assumed.

### Methods per obligation

- Obligation: `INV-partition` and `INV-no-false-rejection`.
  Method: `rstest` tables per stage (launch, classify, identity), three
  `proptest` properties, and stub-launcher tests of the real subprocess path.
  Rationale: each stage's partition is small and explicit, so a table states it
  exactly; arbitrary bytes are a broad space where sampling finds parser
  panics; real child processes are needed to exercise kill and reap. Domain:
  exit status 0, 1, 137, or a signal; deadline passed or not; response empty,
  complete, cut short, oversized, containing a duplicate or unknown identifier,
  or belonging to another query. The three properties draw, respectively,
  well-formed responses built by construction, single structured mutations of
  well-formed responses, and raw bytes up to 4 KiB. Artefact:
  `tests/conformance/classify.rs`, `tests/conformance/java.rs`. Evidence:
  `cargo nextest run --test conformance classify java` fails first on missing
  symbols, then passes. The stub-launcher tests run in the ordinary tier on
  Unix hosts: a launcher script written to a temporary directory that sleeps
  yields `oracle_timeout` and a reaped child; one that exits 3 yields
  `oracle_crash`; one that writes an oversized response yields
  `protocol_violation`; a launcher path that does not exist, and an empty
  oracle directory, each yield `oracle_unavailable`. Non-vacuity: a
  completeness test enumerates every answer and every failure variant and
  asserts each is produced by at least one committed row, counted per stage.
  Each property is over one class by construction, so no case is filtered and
  reaching each class is guaranteed. Negative control: seed one fault, mapping
  a non-zero exit to `rejected`; the exit-status row must fail; revert, and
  record the transcript in `Artefacts and notes`.
- Obligation: `INV-inconclusive-is-not-agreement`.
  Method: `rstest` table over the full product of oracle results and candidate
  answers, plus an `insta` snapshot of the rendered agreement report.
  Rationale: the product is finite and can be enumerated completely. Artefact:
  `tests/conformance/compare.rs`, `tests/conformance/report.rs`. Evidence:
  focused test run and a reviewed snapshot. Non-vacuity: one test feeds a run
  in which every case is a harness failure and asserts the run fails with zero
  agreements; one test per required partition empties it and asserts the run
  fails naming that partition.
- Obligation: `INV-corpus-integrity`.
  Method: named `rstest` cases over the committed corpus and over small
  in-memory corpora, each broken in exactly one way. Rationale: each integrity
  rule is a distinct, finite condition. Artefact:
  `tests/conformance/corpus.rs`. Evidence: focused test run. Non-vacuity: one
  broken corpus per rule (duplicate identifier, missing expected record, orphan
  expected record, missing licence, `core` case without prediction, case file
  changed after sealing, expected file changed after sealing, observation
  changed after recording) must each be rejected with its own error variant.
- Obligation: `INV-witness-partition`.
  Method: a test over the committed corpus computed from the authors' witness
  classes and predicted structures. Rationale: the classes are a finite, named
  partition. Artefact: `tests/conformance/acceptance.rs`. Evidence: focused
  test run. Non-vacuity: this obligation is the non-vacuity guard for the
  corpus; a companion test removes the `at_upper` witness from an in-memory
  copy and asserts the check fails.
- Obligation: `L-witness-adequacy`.
  Method: exhaustive enumeration of all `-3 <= lo <= hi <= 12` in a
  deterministic test, plus a `proptest` property over `lo` and a non-negative
  `span` drawn from the 32-bit range, with `hi = lo + span` clamped by
  construction, evaluated in 64-bit integers. Rationale: see
  `Formal verification decision`. Artefact: `tests/conformance/model.rs`.
  Evidence: focused test run. Non-vacuity: no generated case is discarded; the
  enumeration covers negative, zero, and positive bounds and `lo = hi`; the
  fail, pass, pass, fail pattern is asserted directly, independently of the
  mutants, and the committed mutant family is the negative control.
- Obligation: `L-oracle-inclusive` and `L-prediction-agrees`.
  Method: recorded answers compared with predictions and the model in the
  recorded tier; the same answers re-derived from Galen in the live tier.
  Rationale: an empirical claim about an external system can only be
  established by observing that system. Artefact:
  `tests/conformance/acceptance.rs`, `tests/conformance/live.rs`. Evidence:
  `make test` and `make oracle-verify`. Non-vacuity: predictions are
  hand-authored and never produced from the oracle's output, so agreement is
  between two independent sources. The live tier fails on any identity
  difference, so a stale or misconfigured oracle cannot satisfy it; a live
  `oracle_unavailable` fails verification instead of skipping it.
- Obligation: `L-control-detected`.
  Method: named tests and behavioural scenarios comparing the recorded answers
  with each committed wrong candidate. Rationale: a finite set of named wrong
  implementations, each with an exactly predictable footprint. Artefact:
  `tests/features/oracle_harness.feature`, `tests/conformance/acceptance.rs`,
  `tests/conformance/bdd.rs`. Evidence: the scenarios pass; a snapshot lists
  the discrepancies. Non-vacuity: each assertion is equality between the set of
  disagreeing case identifiers and a set computed from the authors' witness
  classes, so both "no discrepancy" and "everything disagrees" fail; the
  expected set is asserted non-empty and to contain `dim-width-range-720`.

Seeds and regressions: `proptest` regression files under
`tests/conformance/proptest-regressions/` are committed when produced. The one
temporary seeded fault is applied and reverted within one working session and
never committed.

### Formal verification decision

Neither Verus nor Kani is planned for this task (decision D5).

Formal proof needs a small, stable, pure kernel of production logic. This task
has none. Its only evaluator is the reference model, test scaffolding that
1.1.2 deletes when the production evaluator arrives. A proof about it would
verify scaffolding against a specification that mirrors it. The property that
actually carries risk, that Galen's upper bound is inclusive, is empirical and
is settled by asking Galen, which no prover can do. The one statement
quantified over an unbounded domain, `L-witness-adequacy`, is a fact about four
comparisons; exhaustive enumeration over a small domain plus generated cases
across the 32-bit range is adequate assurance for scaffolding. Kani is rejected
for the same reason: bounded exhaustive exploration of throwaway code buys
nothing the enumeration does not.

What a proof would add: certainty for all integers, where the tests give
certainty for 136 ranges and sampled confidence beyond. What it would leave
unverified regardless: the oracle's behaviour, the Java adapter, the
classifier, and the subprocess boundary.

Verus becomes warranted in 1.1.2, when the production range type and evaluator
exist. The contractual kernel there is Galen's fixed-point comparison. The
sketch below is recorded so that 1.1.2 can design its range representation
around it. The statements are hypotheses about the eventual proof, not
commitments to a decomposition.

```plaintext
MODEL   A bound is a pair (value: int, precision: nat) denoting the rational
        value / 10^precision. A range has an optional lower and upper bound,
        each inclusive or exclusive.
REP     The executable bound type refines MODEL: its fields are machine
        integers, and every operation's result equals the MODEL result
        provided no intermediate value overflows. No-overflow is an explicit
        precondition, discharged by a checked constructor.
SPEC    holds(range, m) == every present bound b satisfies cmp(b, q(m, b)),
        where q(m, b) is the measurement m scaled by 10^precision(b) and
        truncated toward zero. Each bound uses its own precision.
PRE     lo <= hi for a two-bound range; the fate of lo > hi (rejected at
        construction, or an always-false range) must be decided and stated.
L-incl  With integer measurement m and precision 0, holds(lo to hi, m)
        <==> lo <= m && m <= hi.
L-trunc q is monotone in m, and holds depends on m only through q.
L-mut   An evaluator differing only by an exclusive upper bound differs from
        SPEC exactly when q(m, upper) == value(upper).
L-apx   ~ n with tolerance d equals (n - d) to (n + d), with n - d and n + d
        expressed at n's precision.
```

`L-incl` and `L-mut` alone follow by unfolding `SPEC` and would be the vacuous
kind of proof to avoid; the substance is in `REP` and `L-trunc`. Galen performs
the scaling in double-precision floating point before truncating to an `int`,
so 1.1.2 must first decide, from oracle evidence, the measurement domain over
which an exact rational model and Galen's floating computation agree. No
`assume`, `admit`, or trusted proof body is to be introduced to make any of
these compile ahead of that milestone.

### Suggested BDD features

The repository has no behaviour-driven development (BDD) runner yet. This plan
adds `rstest-bdd`, an authorized dependency, so the scenarios below are
adopted, not merely proposed. Path: `tests/features/oracle_harness.feature`,
bound by step definitions in `tests/conformance/bdd.rs`. They run in the
recorded tier, without Java.

```gherkin
Feature: Galen oracle harness for absolute dimensions and visible
  The harness reports what the pinned Galen build answered, and never
  mistakes its own failures for answers.

  Scenario: The reference evaluator agrees with the recorded oracle answers
    Given the recorded galen-core-v1 seed corpus
    And the reference evaluator
    When every core validation case is compared with its recorded answer
    Then no discrepancy is reported
    And every required partition has at least one eligible case

  Scenario: An exclusive upper bound is exposed at the boundary witnesses
    Given the recorded galen-core-v1 seed corpus
    And an evaluator that treats inclusive upper bounds as exclusive
    When every core validation case is compared with its recorded answer
    Then a semantic discrepancy is reported for exactly the at-upper witnesses
    And one of them is "dim-width-range-720"

  Scenario: A candidate that accepts everything is exposed
    Given the recorded galen-core-v1 seed corpus
    And a candidate that accepts every source
    When every core syntax case is compared with its recorded answer
    Then a rejection discrepancy is reported for exactly the rejected cases

  Scenario: A missing oracle runtime is inconclusive, not a rejection
    Given an oracle installation whose Java program does not exist
    When the harness asks the oracle about "width 240 to 720 px"
    Then the outcome is the harness failure "oracle_unavailable"
    And the comparison is inconclusive

  Scenario: A corpus changed after recording fails the run
    Given a copy of the corpus in which one observation was edited
    When the corpus is loaded
    Then loading fails with a broken-seal error naming that case file
```

Scenarios 1 to 3 link to `REQ-control`, `REQ-sources`, `EP-M4`, `AC-control`,
and `AC-syntax`. Scenario 4 links to `REQ-partition`, `EP-M2`, and
`AC-partition`. Scenario 5 links to `REQ-observations`, `EP-M3`, and `AC-seal`.
Runner command: `cargo nextest run --test conformance bdd`.

## Plan of work

The work is one vertical slice built in five steps after a feasibility probe.
The shape follows ports and adapters. The *domain* is pure: queries,
observations, answers, harness failures, comparison, the reference model, and
the report. It has no file, process, or clock access. Two *driven ports* face
outward: an oracle port ("answer this batch") and a candidate port ("recognize
this source" and "evaluate this validation query"). Adapters implement them: a
recorded-corpus adapter and a Java subprocess adapter for the oracle port; the
prediction-backed reference candidate and its wrong variants for the candidate
port. Tests are the composition root.

### `EP-M0` feasibility probe (prototype)

Question: does `galen-core` 2.4.4, resolved from Maven Central, run on JDK 21
and answer the central witnesses as predicted, under isolated configuration?

Create a throwaway Maven project under `target/galen-oracle-probe/` (inside
`target/`, so it is ignored by Git and by the code index) declaring the single
dependency `com.galenframework:galen-core:2.4.4`, with one class whose `main`
method does the following and prints each result:

1. Builds a page double holding one object named `object`; reads
   `width 240 to 720 px` with `SpecReader`; runs
   `new PageValidation(null, page, pageSpec, null, null).check("object", spec)`
   for widths 239, 240, 720, 721, then for an absent and a not-displayed
   element; reads `visible` and checks it against the same three states.
2. Reads a minimal whole specification (an `@objects` block, one section, one
   object with `visible` and a width range) with `PageSpecReader`, which starts
   Rhino.
3. Checks `width ~ 100 px` at 97 and 98 with the approximation property left
   at 2, then repeats with the property set to 5, to learn how Galen takes the
   property (command line, or a `galen.config` file).

Run it from an empty working directory with `user.home` set to another empty
directory, a cleared environment, `DISPLAY` unset, headless mode, and all
standard error captured. Then plant decoy `galen.config` files with a different
approximation in both directories and confirm whether they change the answers.
Run the whole probe on JDK 21 and again on JDK 27. Record: the answers;
everything written to standard error (reflective-access or logging warnings);
whether the process exits by itself (no lingering non-daemon thread); the
resolved jar count and total size; the `dependency:tree` output, confirming no
version ranges; and whether Maven's trusted-checksum support could cover
plugins.

Expected: fail, pass, pass, fail for the four widths; "is absent on page" and
"is not visible on page"; a successful whole-specification read; 97 fails and
98 passes at tolerance 2; identical answers on JDK 21 and 27.

Go: all answers match on JDK 21 and the process exits within ten seconds.
No-go: a start-up failure triggers the contingencies under `Risks` and needs
owner approval to change the runtime; a differing answer triggers the
oracle-disagreement tolerance. If decoy configuration cannot be neutralized
from the command line, the adapter instead writes an explicit `galen.config`
into its run directory; record which.

The probe is deleted afterwards. Its transcript goes in `Artefacts and notes`.
Nothing from it is committed.

### `EP-M1` pure comparison core and negative controls

Assigned: `REQ-partition`, the model half of `REQ-control`, `GAP-no-control`;
decisions D4, D5, D9, D12, D14.

Add the development dependencies listed in `Interfaces and dependencies` to
`Cargo.toml`. Create `tests/conformance/main.rs` with a module comment and
these modules, each with its own `//!` comment and each under 400 lines:
`domain.rs` (queries, observations, answers, failures), `structure.rs` (the
normalized structure and its serialized form), `classify.rs` (process outcome
to batch result), `compare.rs` (oracle result and candidate answer to
comparison), `model.rs` (reference model and mutant family), `candidate.rs`
(the candidate port and the prediction-backed candidates, including the
accept-everything and flipped-flag variants), and `report.rs` (counts by kind
with denominators, rendered as text).

Red first: write the `rstest` tables for `INV-partition` (classify stage),
`INV-no-false-rejection`, and `INV-inconclusive-is-not-agreement`, the three
classifier properties, and the enumeration and property for
`L-witness-adequacy`, before the functions they call exist. Confirm each
failure is a missing symbol or a failing assertion for the intended reason.
Implement the smallest code that passes. Then refactor so each function reads
as a sequence of named steps; the classifier is a short dispatcher over named
predicates, not one long conditional.

Delete `tests/stub.rs` in the same commit that adds the first real test.

In this milestone the oracle port is exercised only with answers constructed in
tests. No corpus file and no Java exist yet.

### `EP-M2` oracle adapter, pinning, and the six central witnesses

Assigned: `REQ-pin`, `REQ-observations`, part of `REQ-structures`, the rest of
`REQ-partition`, `GAP-no-oracle`; decisions D1, D2, D3, D10, D13, D15, D16, D17.

Add `tools/galen-oracle/`: a `pom.xml` declaring `galen-core` 2.4.4, every
plugin version pinned, compiler release 17, and a build directory of
`target/galen-oracle/` at the repository root; a `settings.xml` naming Maven
Central as the only repository; and the Java adapter sources.

The adapter is started as
`java <flags> -cp <lib>/*:<classes> <Main> <request-file> <response-file>`. It
reads one JSON request document (protocol version plus a list of queries with
identifiers). It writes the response file as JSON Lines: first a header line
echoing the Galen artefact version, the Java feature release and full version,
the effective Galen properties, locale, time zone, and encoding; then, for each
query in order, a `started` line naming the query and then its answer line,
flushing after each. Every answer is one of the syntax answers, the validation
answers, `oracle_exception`, or `unsupported_operation`. It supplies its own
`Page` and `PageElement` implementations built from the observation; every
method not needed by width, height, or `visible` throws a dedicated exception
reported as `unsupported_operation`. It sorts all keys and collections it
normalizes, writes UTF-8 with `\n` line endings, emits numbers only as integers
or strings, starts a watchdog that halts the process at its own deadline, and
exits explicitly when finished.

Add Makefile targets. `oracle-build` runs Maven with the committed settings,
strict checksums, and a cleared environment, compiling the adapter and copying
every resolved jar into `target/galen-oracle/lib/`. It does no checksum logic
of its own. `oracle-record` and `oracle-verify` depend on it; their commands
are in `Concrete steps`.

Add the Rust side. `corpus.rs` loads the manifest, cases, and expected files
through `cap-std` and `camino`, rooted at the corpus directory, and checks
`INV-corpus-integrity`. `recorded.rs` is the oracle port backed by expected
files. `java.rs` is the oracle port backed by the subprocess; it is constructed
from an explicit installation value (the Java program to run and the oracle
build directory), so tests can point it at a temporary directory. Before every
launch it hashes every jar in the class path and the tracked adapter sources
and compares them, in both directions, with `tools/galen-oracle/SHA256SUMS` and
the manifest; a difference is `pin_mismatch`, and a missing directory or
program is `oracle_unavailable`. It creates a fresh run directory under
`target/galen-oracle/run-<pid>-<serial>/`, clears the child's environment, and
passes explicit flags for encoding (UTF-8), language and country (`en`, `GB`),
time zone (UTC), headless mode, an empty `user.home`, and the Galen properties.
It redirects the child's standard output and error to files in the run
directory, waits with a deadline (default 60 seconds), kills and reaps the
child on expiry, reads at most a fixed number of response bytes (default 4
MiB), and hands the outcome to the classifier. It then checks the header
against the manifest. A bounded tail of the standard error file is quoted in
`oracle_crash`.

Add `record.rs` with one ignored test, `record::write_expected`, the only code
that writes expected files and the seal, and `live.rs` with ignored tests named
`live::...`. Add a nextest override that places
`binary(conformance) & test(/^(live|record)::/)` in a group with one thread. Add
`*.snap.new` to `.gitignore`.

Exclude the corpus from CodeScene in the same commit that first adds it
(decision D19). First confirm, from CodeScene's current documentation, how a
path is excluded from analysis. If a repository file can do it, add that file
for `tests/conformance/corpus/**`. If exclusion is only a project setting, give
the owner the exact pattern to enter and record that the setting was applied. A
rule set in `.codescene/code-health-rules.json` that merely zeroes rule weights
for the path is not sufficient by itself, because it leaves the files in
hotspot and trend analysis. Add no CodeRabbit path filter.

Create the corpus skeleton under `tests/conformance/corpus/galen-core-v1/` with
the six central width witnesses, `visible` in its three states, and the syntax
cases `width 240 to 720 px` (accepted) and `width 240 to 720 px trailing`. A
case file entry looks like this:

```json
{
  "id": "dim-width-range-720",
  "disposition": "core",
  "tags": ["dimension", "width", "between"],
  "origin": {"kind": "synthetic"},
  "licence": "ISC",
  "query": {
    "kind": "validate",
    "spec": "width 240 to 720 px",
    "object": "object",
    "observation": {
      "present": true,
      "displayed": true,
      "area": {"left": 0, "top": 0, "width": 720, "height": 100}
    }
  },
  "prediction": {
    "kind": "validation",
    "witness": "at_upper",
    "structure": {
      "kind": "width",
      "form": "between",
      "unit": "css_px",
      "lower": {"value": "240", "precision": 0, "inclusive": true},
      "upper": {"value": "720", "precision": 0, "inclusive": true}
    }
  }
}
```

and the recorder writes the matching expected entry:

```json
{
  "id": "dim-width-range-720",
  "query_sha256": "<digest of the canonical query>",
  "answer": {"kind": "passed"}
}
```

The manifest holds the format version, the profile name, the Galen commit and
artefact coordinates, the enforced identity (Java feature release, class-path
digest, adapter digest, Galen properties, locale, time zone, encoding, empty
section filter), the informational runtime (full JDK vendor and version), and
the seal (a digest for every case file and expected file).

The first creation of `SHA256SUMS` is a deliberate reviewed step: confirm the
`galen-core-2.4.4.jar` digest against the checksum Maven Central publishes
beside it, generate the file from `target/galen-oracle/lib/`, and record the
jar count and the confirmation in `Artefacts and notes` for the owner to review.

Red first: the corpus integrity tests against broken in-memory corpora; the
stub-launcher tests; the launch and identity tables. End state:
`make oracle-build` and `make oracle-record` succeed on the host; the six
central witnesses are recorded and match the predictions; `make test` passes
without Java.

### `EP-M3` seed corpus breadth

Assigned: `REQ-provenance`, `REQ-sources`, the rest of `REQ-structures`,
`GAP-no-corpus`; decisions D8, D9.

Author the remaining cases, each with its prediction where `core`, then record.
About sixty cases in total, in four case files (`dimension-syntax.json`,
`dimension-semantics.json`, `visible.json`, `page-structure.json`):

- Dimension syntax, accepted, `core`: exact (`width 240px`, `height 40 px`),
  between, each of `>`, `<`, `>=`, `<=`, `~`, and one decimal bound.
- Dimension syntax, rejected, `core`: trailing text after a complete range
  (including upstream's `width 10 to 40 px 1234 px`), a missing unit
  (`width 100`), a missing upper bound, `width240px`, a malformed number, and
  an unknown specification word.
- Quirks, at most four, recorded whichever way Galen answers: `width > 100`,
  text before the first digit, a negative bound, and `visible` followed by an
  argument.
- Dimension semantics, `core`: the seven witness classes for the central
  width range; the same for one height range; for each of `>=`, `<=`, exact, and
  `~`, an at-bound witness and one just outside each inclusive bound; for `>`
  and `<`, one either side of the strict bound.
- Dimension semantics, `unmodelled`: two witnesses either side of a decimal
  bound, recorded for 1.1.2 and excluded from model comparison.
- `visible`: present and displayed, absent, and present but not displayed.
- Page structure, at most four: a minimal whole specification; the same with
  broken indentation; upstream's `syntax-error.gspec` case with its expected
  line number; and one with an unknown predicate.

Upstream-derived cases are re-read from the raw upstream files at the pinned
commit before being copied; nothing is transcribed from a summary. Add the
corpus `README.md`, `LICENSE-APACHE-2.0`, and `PROVENANCE.md`.

Where a prediction and the oracle disagree, record the disagreement in
`Surprises & discoveries`, then correct the prediction, or reclassify the case
as a quirk with a reason, never the expected file. A case whose answer is
`oracle_exception` or `unsupported_operation` is given a `quarantine` field
with a written reason; its expected record holds that failure, and it is
excluded from every count except the quarantined count.

Run two determinism checks and record them: record again with the queries in
reversed order and require identical answers; run the adapter once under JDK 27
with a different host locale and time zone, with the same explicit flags, and
require an identical response apart from the informational header fields.

### `EP-M4` recorded replay, live verification, and behavioural acceptance

Assigned: the oracle half of `REQ-control`, `REQ-sources`; closes the three
gaps.

Add `acceptance.rs`: load the committed corpus through the recorded adapter;
assert `INV-witness-partition`; compare every `core` case with the
prediction-backed reference candidate and assert no discrepancy
(`L-prediction-agrees`); compare with each wrong candidate and assert the exact
disagreeing sets (`L-control-detected`); snapshot the rendered agreement report
(recognition, rejection, structural, and semantic counts with denominators,
plus inconclusive, quirk, unmodelled, and quarantined counts) and the
normalized structure for `width 240 to 720 px`.

Complete `live.rs`: every case's live answer equals its recorded answer; a live
`oracle_unavailable` fails; a batch with a one-millisecond deadline yields
`oracle_timeout`; a manifest altered in memory to expect a different
approximation yields `pin_mismatch`.

Add `tests/features/oracle_harness.feature` and `bdd.rs`. Apply and revert the
one seeded classifier fault and record its transcript. Run the full gate
sequence.

### `EP-M5` documentation and delivery closure

Add `docs/adrs/adr-0001-galen-oracle-harness.md`, status `Proposed`, following
the template in `docs/documentation-style-guide.md`: the pin and its executable
artefact; the enforced and informational runtime identity; the two tiers; the
outcome classification; the corpus record format, the seal, and the meaning of
the format version; the security boundary for old dependencies and Maven
plugins; and the rejected alternatives (D1, D2, D11, D17).

Update `docs/gallus-design.md`: §7.1 names the artefact beside the commit and
references the decision record; §7.2 lists the harness-failure names actually
used; §5.2 gains a short pointer to the recorded quirk cases without changing
the grammar; the verification section gains the carried-forward proof sketch,
since it constrains the range representation in 1.1.2.

Update `docs/context.md` with definitions for *witness*, *canonical
observation*, *negative control*, *harness failure*, and *author's prediction*,
and a sentence separating a predicate verdict from a run status.

Add a "Galen oracle harness" section to `docs/developers-guide.md` after
`## Tooling`: prerequisites (a JDK of feature release 21, Maven, first-run
network access to Maven Central); the three targets; when `make oracle-verify`
is required (any change to the corpus, the adapter, or the pin); how to add a
case and write its prediction; the rule that expected files and the seal are
never hand-edited; how to update the pin; how to accept a snapshot; and the
reuse policy (the conformance test binary owns the harness; later tasks add
candidates through the candidate port; a second consumer outside that binary
triggers promotion under the abstraction policy).

Update `docs/repository-layout.md` for `tests/conformance/`, `tests/features/`,
`tools/galen-oracle/`, and `docs/adrs/`. Register the decision record and this
plan in `docs/contents.md`.

Search for claims made stale by this work (`grep -rn "stub" docs README.md`,
and any statement that no corpus or harness exists), excluding
`docs/execplans/documentation-foundation.md`.

Run the full gates plus `make markdownlint` and `make nixie`. Tick roadmap
1.1.1 only after every acceptance item is evidenced. Complete
`Outcomes & retrospective`.

## Milestones and plateaus

- `EP-M0`. Outcome: a recorded go or no-go; repository unchanged.
  Requirements: de-risks `REQ-pin`. Evidence: probe transcript. Conformance: no
  tracked file changed; no dependency added. Recovery: delete
  `target/galen-oracle-probe/`. Remaining: everything. Compatibility: none.
- `EP-M1`. Outcome: the pure core and negative controls pass in ordinary
  gates. Requirements: `REQ-partition` (classification), model half of
  `REQ-control`. Evidence: classify, compare, and model tests. Conformance: no
  `src/` change; only authorized dependencies; design §4 module boundary kept;
  no persisted format yet. Recovery: revert the milestone's commits;
  `tests/stub.rs` returns with them. Remaining: no oracle, no corpus.
  Compatibility: none.
- `EP-M2`. Outcome: the pinned oracle can be built, asked, and recorded; the
  central witnesses are committed and sealed. Requirements: `REQ-pin`,
  `REQ-observations`, `REQ-partition`. Evidence: `AC-pin`, `AC-partition`,
  `AC-observation`, `AC-codescene`. Conformance: Java absent from `make test`;
  corpus format introduced and versioned (a persisted format, approved by this
  plan and recorded in the decision record); no trust boundary beyond a local
  child process. Recovery: `rm -rf target/galen-oracle` and rerun
  `make oracle-build`; discard a bad recording with
  `git checkout -- tests/conformance/corpus`. Remaining: corpus breadth.
  Compatibility: none.
- `EP-M3`. Outcome: the seed corpus is complete, attributed, and sealed.
  Requirements: `REQ-provenance`, `REQ-sources`, `REQ-structures`. Evidence:
  `AC-provenance`, `AC-seal`, `AC-structure`, determinism checks. Conformance:
  no expected file hand-edited; upstream attribution present. Recovery: as
  `EP-M2`. Remaining: acceptance wiring. Compatibility: none.
- `EP-M4`. Outcome: acceptance passes in both tiers. Requirements:
  `REQ-control`; closes `GAP-no-oracle`, `GAP-no-corpus`, `GAP-no-control`.
  Evidence: `AC-syntax`, `AC-control`, `AC-live`. Conformance: trace links
  current; no unapproved interface. Recovery: revert the milestone's commits.
  Remaining: documentation. Compatibility: none.
- `EP-M5`. Outcome: documents agree with the tree; roadmap 1.1.1 ticked.
  Requirements: documentation duties in `AGENTS.md`. Evidence: documentation
  gates. Conformance: design and context updated; decision record proposed, not
  self-accepted. Recovery: revert documentation commits. Remaining: owner
  acceptance of the decision record; held-out cases (roadmap 4.2.2); hosted
  live job (D6). Compatibility: none.

No milestone introduces an alias, shim, wrapper, or parallel interface.

## Concrete steps

All commands run from the repository root. Gate output is captured with `tee`;
`pipefail` is set so a failing gate cannot look successful. Full gates are
delegated to the `scrutineer` agent, which runs them one after another. New
files are staged with `git add` before `make spelling`, which checks tracked
files only.

`EP-M0`, for each of JDK 21 and JDK 27 (`JAVA` naming the program):

```sh
mvn -q -f target/galen-oracle-probe/pom.xml package dependency:copy-dependencies
P="$PWD/target/galen-oracle-probe"
W="$(mktemp -d)"; H="$(mktemp -d)"
( cd "$W" && env -i "$JAVA" -Djava.awt.headless=true -Duser.home="$H" \
    -cp "$P/target/classes:$P/target/dependency/*" Probe ) 2> "$P/stderr.txt"
```

```plaintext
Expected: FAIL, PASS, PASS, FAIL for widths 239, 240, 720, 721, the failures
reading "which is not in range of 240 to 720px"; then "is absent on page" and
"is not visible on page"; the visible checks; a successful whole-specification
read; the approximation results; exit status 0 within ten seconds.
```

`EP-M1`:

```sh
cargo nextest run --test conformance classify compare model candidate report
```

```plaintext
Red:   error[E0425] or E0432 naming the missing classifier, comparison, or
       model symbol; then assertion failures naming the expected result.
Green: all selected tests pass.
```

`EP-M2` and `EP-M3`. The two targets run these commands under the Makefile's
development flags, so no second dependency build is triggered:

```sh
make oracle-build
# make oracle-record runs:
cargo nextest run --test conformance --run-ignored only -E 'test(=record::write_expected)'
# make oracle-verify runs:
cargo nextest run --test conformance --run-ignored only -E 'test(/^live::/)'
```

```sh
make oracle-record 2>&1 | tee /tmp/oracle-record-gallus-1-1-1-galen-core-v1-oracle-harness-and-corpus.out
git status --short tests/conformance/corpus
cargo nextest run --test conformance corpus recorded java
```

```plaintext
Expected: a second oracle-record leaves `git status` clean. Where nextest is
unavailable the targets fall back to
`cargo test --test conformance record:: -- --ignored` and
`cargo test --test conformance live:: -- --ignored --test-threads=1`.
```

`EP-M4`:

```sh
cargo nextest run --test conformance acceptance bdd
make oracle-verify 2>&1 | tee /tmp/oracle-verify-gallus-1-1-1-galen-core-v1-oracle-harness-and-corpus.out
```

Snapshots are accepted with `cargo insta review` where `cargo-insta` is
installed, or otherwise by inspecting the generated `.snap.new` file and
renaming it; an unreviewed snapshot is never committed.

Gate sequence for every milestone that changes tracked files, in order:

```sh
set -o pipefail
B=1-1-1-galen-core-v1-oracle-harness-and-corpus
make fmt
make check-fmt 2>&1 | tee /tmp/check-fmt-gallus-$B.out
make lint 2>&1 | tee /tmp/lint-gallus-$B.out
make typecheck 2>&1 | tee /tmp/typecheck-gallus-$B.out
make test 2>&1 | tee /tmp/test-gallus-$B.out
make test-ui 2>&1 | tee /tmp/test-ui-gallus-$B.out
make test-workflow-contracts 2>&1 | tee /tmp/test-workflow-contracts-gallus-$B.out
make spelling 2>&1 | tee /tmp/spelling-gallus-$B.out
make markdownlint 2>&1 | tee /tmp/markdownlint-gallus-$B.out
make nixie 2>&1 | tee /tmp/nixie-gallus-$B.out
```

`make test-ui` is expected to print its intentional no-op message. This plan
adds no diagram, so `make nixie` is expected to pass trivially.

## Validation and acceptance

Acceptance items, each a behaviour a person can observe:

- `AC-partition`. `cargo nextest run --test conformance classify java` passes
  on a machine without Java. The completeness test shows every answer and every
  harness failure produced by a committed row. The stub-launcher tests show
  `oracle_timeout` with the child reaped, `oracle_crash`, `protocol_violation`,
  and `oracle_unavailable`. The scenario "A missing oracle runtime is
  inconclusive, not a rejection" passes.
- `AC-control`. The scenarios "An exclusive upper bound is exposed at the
  boundary witnesses" and "A candidate that accepts everything is exposed"
  pass. The committed snapshot shows a semantic discrepancy for
  `dim-width-range-720` under the exclusive-upper mutant and none for the
  reference candidate.
- `AC-syntax`. Every `core` form (exact, between, each comparison, `~`,
  `visible`) has an accepted case, and every rejection class listed in `EP-M3`
  has a case whose recorded answer is `rejected`; the partition test passes.
  Quirk cases are reported, not counted.
- `AC-structure`. Each accepted `core` source has a recorded normalized
  structure equal to its author's prediction; a snapshot shows the structure for
  `width 240 to 720 px` with both bounds inclusive and unit `css_px`.
- `AC-observation`. One observation type is consumed by both the Java
  subprocess adapter and the candidates (shown by the types in
  `Interfaces and dependencies`), and editing an observation in a copy of the
  corpus breaks the seal (scenario 5).
- `AC-pin`. A committed test that appends a byte to a jar in a temporary copy
  of the class path, and one that adds an extra jar, each yield `pin_mismatch`.
  `make oracle-verify` passes on a JDK of feature release 21 and reports
  `pin_mismatch` when the manifest is altered in memory.
- `AC-seal`. `make test` fails with a broken-seal error after any case file or
  expected file is edited by hand, demonstrated on a temporary copy by a
  committed test, and once on the real corpus with the transcript recorded and
  the edit reverted.
- `AC-codescene`. The corpus path is excluded from CodeScene: either the
  committed configuration names `tests/conformance/corpus/**`, or the owner has
  confirmed the project setting, and the first CodeScene analysis after the
  corpus lands reports no corpus file. No CodeRabbit configuration excludes the
  corpus.
- `AC-provenance`. Every case has an origin and licence; the integrity test
  rejects a case without them; `PROVENANCE.md` lists each upstream-derived case
  with repository, commit, path, and changes made.
- `AC-live`. `make oracle-verify` reports every case's live answer equal to
  its recorded answer and leaves `git status` clean. With one expected answer
  altered by hand and the seal updated to match, it fails naming that case and
  does not rewrite the file.

Red-Green-Refactor evidence was intended to be recorded per milestone in
`Artefacts and notes`. The exact red commands and failures for each milestone
were not preserved, so that per-milestone claim is unverified; the seeded
faults and gate failures recorded elsewhere are the executed evidence.

Quality criteria:

- Tests: `make test` passes without Java; `tests/stub.rs` is gone; no test is
  ignored except the `live::` and `record::` tests, each with a reason string.
- Verification: every obligation in `Methods per obligation` is discharged
  and its non-vacuity evidence recorded.
- Lint and types: `make lint` and `make typecheck` pass with no new lint
  suppression.
- Formatting and prose: `make check-fmt`, `make markdownlint`, and
  `make spelling` pass.
- Performance: no threshold. The recorded tier should add only seconds to
  `make test`; a live batch should finish well inside its 60-second deadline.
- Security: no network use at oracle run time; old dependencies confined to
  `target/`; Maven run with a cleared environment; `make audit` still passes
  for Rust dependencies.

Host-only checks, separate from ordinary gates: `make oracle-build`,
`make oracle-record`, and `make oracle-verify` need a JDK of feature release
21, Maven, and, on first run, network access to Maven Central. Hosted CI does
not run them.

Owner-only decisions and actions:

- Approve this plan.
- Accept or change decision D7 (decision record). Decisions D1 (artefact),
  D2 (runtime), D5 (no proof now), D6 (no hosted live job), D8 (quirk
  disposition), and D9 (what counts as rejection) were accepted on 2026-12-08.
- Apply the CodeScene project exclusion for `tests/conformance/corpus/**` if
  `EP-M2` finds it cannot be set from a repository file.
- Review the first `tools/galen-oracle/SHA256SUMS` when `EP-M2` produces it.
- Approve any runtime change if `EP-M0` fails on JDK 21.
- Accept the proposed decision record after `EP-M5`.
- Optionally archive `target/galen-oracle/lib/` outside the repository as a
  hedge against Maven Central availability.

No command must be run by the owner for implementation to proceed; the JDK and
Maven the owner installed are sufficient.

At each milestone boundary the conformance check from `Milestones and plateaus`
is recorded in `Progress`. An unapproved design departure sets the status to
`BLOCKED`.

## Idempotence and recovery

Every step can be repeated. `make oracle-build` rebuilds into
`target/galen-oracle/`. `make oracle-record` is deterministic: a second run
must leave the working tree unchanged, and a difference is itself a finding to
record and resolve before committing. Maven's download cache under `~/.m2` is
shared and is not deleted; the class-path digest protects against a stale
entry. Run directories under `target/galen-oracle/run-<pid>-<serial>/` are
removed after a successful run and kept after a failure for diagnosis;
`make clean` removes them.

Nothing destructive is planned. The only deletion is `tests/stub.rs`,
recoverable with `git revert`. The corpus is recovered with
`git checkout -- tests/conformance/corpus`. Build output is removed with
`rm -rf target/galen-oracle target/galen-oracle-probe`. If a Java process is
ever left running, it belongs to this work only if its command line names
`target/galen-oracle`; only such a process may be ended, and other agents'
processes are left alone.

If a milestone is abandoned part-way, revert its commits; each milestone is
committed separately so the previous plateau is one revert away. If disk space
on `/` or `/tmp` runs out, stop and tell the owner.

## Artefacts and notes

Reconnaissance evidence obtained during planning (revision `dde1d47`):

```plaintext
$ java -version
openjdk version "21.0.13.1" 2026-11-17 LTS (Red_Hat-21.0.13.1.2-1)
$ mvn -v
Apache Maven 3.9.9; Java version: 21.0.13.1, runtime /usr/lib/jvm/java-21-openjdk
$ /usr/lib/jvm/java-latest-openjdk/bin/javac -version
javac 27.0.1.1
javac --release 8 (JDK 21 and JDK 27): exit 0, "source value 8 is obsolete"
```

```plaintext
Galen pin 6c7dc1f11d097e6aa49c45d6a77ee688741657a4, 2019-03-10,
"[maven-release-plugin] prepare for next development iteration";
parent da05404 is tag galen-2.4.4; comparison: ahead by 1, six files, all
pom.xml version fields. Maven Central galen-core: latest release 2.4.4.
Root pom: Java source and target 1.8, Selenium 3.14.0, Rhino 1.7.7.2,
Jackson 2.9.7, Apache License 2.0; no NOTICE file upstream.
```

Design review outcome (2026-12-08): three independent reviews returned
"revise", "proceed with conditions", and "proceed with conditions". Every
finding rated as a design flaw was accepted and applied; see D11 to D18.

Implementation evidence (probe transcript, red and green runs, the seeded
fault, checksum creation, determinism checks, live verification) is appended
here by milestone.

### `EP-M0` probe transcript (2026-12-08)

A throwaway Maven project under `target/galen-oracle-probe/` declared
`com.galenframework:galen-core:2.4.4`, compiled release 17, and constructed a
page double with one object. It was run from an empty working directory with
`env -i`, `-Djava.awt.headless=true`, and `-Duser.home` pointing at an empty
directory.

```plaintext
JDK 21.0.13.1, clean directories:
  width-239=FAIL "object" width is 239px which is not in range of 240 to 720px
  width-240=PASS
  width-720=PASS
  width-721=FAIL "object" width is 721px which is not in range of 240 to 720px
  width-absent=FAIL "object" is absent on page
  width-hidden=FAIL "object" is not visible on page
  visible-present=PASS
  visible-absent=FAIL "object" is absent on page
  visible-hidden=FAIL "object" is not visible on page
  approx2-97=FAIL ... range of 98 to 102px; approx2-98=PASS
  approx5-95=PASS; approx5-94=FAIL ... range of 95 to 105px
  whole specification: section=Main section; object=object; spec=visible;
  spec=width 240 to 720 px
  exit=0, standard error empty

JDK 27.0.1.1, clean directories: byte-for-byte identical answer lines apart
from java.version, exit=0, standard error empty.

JDK 27 with decoy galen.config in the run directory (approximation 5,
visibility false) and .galen.config in user.home (approximation 7):
  range.approximation=5, visibility=false
  width-absent=FAIL "object" width is 0px which is not in range of 240 to 720px
  width-hidden=PASS
  explicit GalenConfig.setProperty reinstated approximation 2 for the later
  checks. This proved both that ambient configuration changes semantics and
  that an explicit property write neutralizes it.
```

Resolved closure: 38 jars, 15 MiB; no version ranges in `dependency:tree`. The
probe was then deleted from the working tree; nothing from it is tracked.

### Pin creation (2026-12-09)

`make oracle-build` resolved the committed closure into
`target/galen-oracle/lib/` (38 jars). `tools/galen-oracle/SHA256SUMS` was
generated from that directory, sorted by file name. The reviewed
`galen-core-2.4.4.jar` digest is
`c74839260840a66b0aaaa16749e907b18f8b886a00a05836a90b8023fac589a2`; its SHA-1,
`ad44db6b2278cea05795e3470d4a699db9d2914c`, equals the checksum Maven Central
publishes beside the artefact and that `--strict-checksums` verified during
resolution. The corpus then held 64 cases: 25 line-mode syntax (21 core, 4
quirk), 35 validation (33 modelled, 2 unmodelled), and 4 page-structure cases.
The assessment remediation below adds one line-mode `visible` case.

### Implementation evidence (2026-12-09)

- `cargo check --test conformance` passed cleanly after the module splits. The
  conformance test binary compiles with no warnings under the development flags.
- `make oracle-record` recorded all 64 cases from the pinned Galen 2.4.4 build
  on OpenJDK 21.0.13.1 and wrote four expected files plus `manifest.json`. The
  recorder's one test passed. A second `make oracle-record` passed and left
  `git status --short tests/conformance/corpus` with no unstaged change, so
  recording is deterministic.
- `make test` ran 91 tests: 91 passed, 7 skipped (the ignored `live::` and
  `record::` tests), and the all-feature doctest run passed. Snapshots for the
  agreement report, the exclusive-upper report, the central width structure,
  and the report unit test were reviewed and accepted.
- `make oracle-verify` ran 6 live tests: all passed. They re-asked every case,
  confirmed reverse-order agreement, reported `oracle_timeout` at a
  one-millisecond deadline, reported `pin_mismatch` for an in-memory manifest
  change, and reported `oracle_unavailable` for a missing Java program.
- Seed demonstration: a temporary edit of `dim-width-range-720`'s observation
  to width 721 made the recorded tier fail with
  `BrokenSeal { path: "cases/dimension-semantics.json", recorded: "03fd6467…",
  actual: "9aec49fa…" }`.
  The edit was reverted with `git checkout --`.
- Assessment remediation (2026-12-09): the classifier now fails every requested
  case when any answer is missing; the recorder refuses a non-quarantined case
  failure; a core line-mode `visible` syntax case brings the corpus to 65 cases
  (26 line-mode syntax: 22 core and 4 quirk; 35 validation; 4 page-structure),
  giving 59 comparable cases and a 16/16 structural denominator; and the
  witness property now draws ordered 32-bit pairs and checks the
  exclusive-lower as well as the exclusive-upper mutant. On this tree
  `make test` ran 94 tests (94 passed, 8 skipped), `make oracle-verify` passed
  7/7, and an altered live answer for `syntax-visible-line` with a matching
  updated seal made `live::verify_recorded` fail naming that case; the recorded
  answer was then restored.
- Red/green evidence: the exact red command output for each milestone was not
  preserved in this record, so the per-milestone red/green claim is unverified.
  The later seeded classifier fault, broken-seal demonstration, and
  recorded-tier failure after the adapter digest change were observed and are
  recorded above.
- Seeded classifier fault: mapping a non-zero exit to a rejected answer made
  `classify_tests::a_non_zero_exit_never_yields_an_answer` fail on the exit-137
  and signalled rows with
  `expected oracle_crash, got Ok(BatchAnswers { … Rejected … })`. The fault was
  reverted; the test and source are intact.

### Determinism checks (2026-12-09)

- Query order: the full 64-case batch was answered in file order and in reverse
  order through the adapter. The per-identifier answer maps were identical;
  there were zero differences.
- Runtime: the same batch was answered by JDK 21.0.13.1 and JDK 27.0.1.1 with
  the same explicit flags. The 130 response lines were identical apart from the
  header's informational `java_feature`, `java_version`, and `java_vendor`
  fields; standard error was empty in both runs.

### Full-corpus prediction probe (2026-12-09)

Before the Rust recorder existed, the planned 64 cases were copied to a scratch
directory and sent to the rebuilt adapter in one batch. A Python comparison
checked every accepted syntax structure, every rejection, and every modelled
semantic verdict against the author's prediction and the integer reference
model. It reported zero mismatches and two unmodelled decimal cases. The
adapter header echoed `java_vendor: Red Hat, Inc.`, the enforced properties,
`en_GB`, `UTC`, and `UTF-8`; standard error was empty. The scratch copy was
deleted; the committed cases were not adjusted to the oracle.

## Interfaces and dependencies

Development dependencies to add to `Cargo.toml` under `[dev-dependencies]`,
with caret requirements at the versions current on 2026-12-08:

- `rstest = "0.29.1"`: fixtures and parameterized cases.
- `rstest-bdd = "0.6.0"` and `rstest-bdd-macros = "0.6.0"`: the feature file.
- `googletest = "0.14.4"`: matcher assertions for structured values.
- `pretty_assertions = "1.4.1"`: readable diffs for record equality.
- `insta = "1.49.0"`: snapshots of the report and normalized structures.
- `proptest = "1.12.0"`: the classifier and witness properties.
- `serde = "1.0.229"` (with `derive`) and `serde_json = "1.0.157"`: corpus and
  protocol records.
- `thiserror = "2.0.21"`: the failure and corpus-error enums.
- `camino = "1.2.6"` and `cap-std = "4.0.3"`: corpus and build-directory file
  access.
- `tempfile = "3.27.0"`: temporary directories for stub launchers and tampered
  copies.
- `wait-timeout = "0.2.1"`: a deadline on the child process.
- `sha2 = "0.10"` (exact patch chosen at implementation): the seal, query
  digests, and class-path verification.

No `[dependencies]` entry is added; the library still depends on nothing.

Maven: `com.galenframework:galen-core:2.4.4` and its transitive closure, fixed
by `tools/galen-oracle/SHA256SUMS`. JSON handling in the adapter uses the
Jackson version Galen already brings. Tools: a JDK of feature release 21 and
Maven 3.9 on the host, for the live tier only. `cargo-insta` is optional and is
not installed by this plan.

The shapes below must exist at the end of `EP-M4`. They are private to the test
binary; names may be refined, but the distinctions may not be collapsed.

```rust
pub(crate) enum SyntaxAnswer {
    Accepted(NormalizedStructure),
    Rejected(Diagnostic),
}

pub(crate) enum ValidationAnswer {
    Passed,
    Failed { reason: FailureReason, messages: Vec<String> },
    Rejected(Diagnostic),
}

pub(crate) enum OracleAnswer {
    Syntax(SyntaxAnswer),
    Validation(ValidationAnswer),
}

/// Why one case has no answer. Never evidence about the input.
#[derive(Debug, Clone, thiserror::Error)]
pub(crate) enum CaseFailure {
    #[error("the oracle raised a non-syntax exception: {0}")]
    OracleException(String),
    #[error("the page double does not model: {0}")]
    UnsupportedOperation(String),
    #[error("the oracle response is malformed: {0}")]
    ProtocolViolation(String),
}

/// Why a whole batch has no answers. Never evidence about the input.
#[derive(Debug, Clone, thiserror::Error)]
pub(crate) enum BatchFailure {
    #[error("the oracle is unavailable: {0}")]
    OracleUnavailable(String),
    #[error("the oracle exceeded its deadline")]
    OracleTimeout,
    #[error("the oracle ended abnormally: {detail}")]
    OracleCrash { in_progress: Option<CaseId>, detail: String },
    #[error("the oracle identity differs from the corpus manifest: {0}")]
    PinMismatch(String),
}

/// One answer or case failure for every requested case, by construction.
pub(crate) struct BatchAnswers { /* keyed by CaseId; total over the request */ }

/// Driven port: obtain the oracle's answers for a batch of identified queries.
pub(crate) trait Oracle {
    fn answer(&self, batch: &Batch) -> Result<BatchAnswers, BatchFailure>;
}

/// Driven port: what a candidate implementation says.
pub(crate) trait Candidate {
    fn recognize(&self, query: &SyntaxQuery) -> SyntaxAnswer;
    fn evaluate(&self, query: &ValidationQuery) -> ValidationAnswer;
}

pub(crate) enum Comparison {
    Agree,
    Discrepancy(DiscrepancyKind),
    Inconclusive(HarnessFailure),
}

/// Pure: what the child process did, before any interpretation.
pub(crate) struct ProcessOutcome {
    pub(crate) status: ExitKind,
    pub(crate) response: Vec<u8>,
    pub(crate) stderr_tail: String,
    pub(crate) is_deadline_exceeded: bool,
    pub(crate) is_response_truncated: bool,
}

pub(crate) fn classify(outcome: &ProcessOutcome, batch: &Batch) -> Result<BatchAnswers, BatchFailure>;
pub(crate) fn check_identity(header: &Header, manifest: &Manifest) -> Result<(), BatchFailure>;
```

`HarnessFailure` is the sum of `CaseFailure` and `BatchFailure`. A `Batch` is a
list of queries each carrying its `CaseId`, with unique identifiers enforced at
construction.

Reuse policy: the conformance test binary owns these types. The recorded and
Java adapters are the only implementations of `Oracle`; the prediction-backed
candidates are the only implementations of `Candidate` until 1.1.2 adds one
backed by the production parser and evaluator. Nothing outside
`tests/conformance/` may parse expected files or re-implement classification; a
second consumer means promoting the harness under the abstraction policy in
`AGENTS.md`, not copying it. A repository sweep found no existing equivalent to
reuse: the tree contains only the `greet()` stub.

The adapter protocol and the corpus files carry separate format versions
(`gallus.oracle-protocol/1` and `gallus.oracle-corpus/1`). A version identifies
how to interpret a record; it is not a promise to read older formats, and a
change to it rewrites the corpus in the same commit. The normalized range
fields deliberately mirror the illustrative `gallus.ir/1` range in
`docs/gallus-design.md` §6 so that 1.1.2 can project its IR onto them.

## Revision note

- 2026-12-08: Initial draft from reconnaissance at `dde1d47`.
- 2026-12-08: Revised after an expert design review by three independent
  reviewers. The candidate port gained syntax recognition and is now fed by
  hand-authored predictions, making it independent of the oracle. The oracle
  port's result became total over the requested cases. A recorder-written seal
  replaced hand-typed hashes. The subprocess boundary now uses files, not
  pipes, with class-path verification at every launch. Runtime identity is
  enforced at feature-release level only. Recording and verification became
  separate entry points. The mutant-detection obligation was restated per
  witness class. The feasibility probe was widened. One milestone was split in
  two and the code and data budgets were re-based. A consolidated out-of-scope
  list, worked record examples, and an improved proof sketch for 1.1.2 were
  added, and the users' guide edit was dropped. No implementation has started;
  all milestones remain.
- 2026-12-08: Recorded the owner's acceptance of decisions D1, D2, D5, D6, D8,
  and D9. Decision D7 and approval to begin implementation remain open. No
  scope, obligation, or milestone changed.
- 2026-12-08: Added the owner's requirement that the corpus be excluded from
  CodeScene and kept in CodeRabbit review (decision D19), with a step in
  `EP-M2`, the acceptance item `AC-codescene`, and an owner action if the
  exclusion is a project setting. No other scope changed.
- 2026-12-09: Implementation complete. Recorded and live evidence, the final
  eleven-gate run, and the two tolerance exceptions are recorded. No scope
  changed.
- 2026-12-11: Implementation delivered. PR #12 merged as squash `e16dcc4` after
  five review-remediation rounds; the post-merge coverage run then succeeded.
  Roadmap 1.1.1 is checked on the owner's instruction (D20), with the CodeScene
  project exclusion to verify in the first post-landing analysis.
