# 1.1.1 Establish the pinned `galen-core-v1` oracle harness and seed corpus

This ExecPlan (execution plan) is a living document. The sections `Constraints`,
`Tolerances`, `Risks`, `Progress`, `Surprises & discoveries`, `Decision log`,
`Outcomes & retrospective`, `Conformance basis`, and `Verification plan` must
be kept up to date as work proceeds.

Status: DRAFT (expert design review in progress; not yet ready for approval)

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
   at exactly the witness that matters, for a deliberately wrong evaluator that
   treats an upper bound as exclusive.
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
harness must report that single disagreement. If it reports nothing, the
harness cannot tell a right implementation from a plausible wrong one, and the
task has failed.

The harness must also never confuse three different things: Galen accepted the
input, Galen rejected the input, and the harness itself failed to obtain an
answer (Java missing, a crash, a timeout, malformed output). The third is never
evidence about the input.

This plan adds no parser, no typed intermediate representation (IR), no Python
package, no browser adapter, and no public Rust interface. The `greet()` stub
is untouched. Existing behaviour is preserved except that `tests/stub.rs`,
whose own comment says to delete it once real tests exist, is removed.

## Constraints

- Implementation begins only after the owner approves this plan. No standing
  instruction authorizes earlier execution.
- The roadmap checkbox for 1.1.1 in `docs/roadmap.md` stays unchecked until
  every acceptance item in `Validation and acceptance` has passed and its
  evidence is recorded here. Planning does not tick it.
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
  `tests/conformance/corpus/galen-core-v1/expected/` are written only by
  `make oracle-record` from the pinned Galen build. A golden expectation is
  never weakened to make a check pass (`docs/gallus-design.md` §13).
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
  which is the one permitted form of environment configuration.
- Dependencies use caret requirements only. The authorized additions are
  listed in `Interfaces and dependencies`; anything else needs escalation.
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
  `tests/conformance/corpus/galen-core-v1/cases/` and the corpus manifest.
- Configuration: `Cargo.toml`, `.config/nextest.toml`,
  `tools/galen-oracle/pom.xml`, `.gitignore`, and `typos.local.toml`.
- Documentation: everything under `docs/` except `docs/execplans/`, plus
  `README.md`, corpus `README.md`, and licence or provenance notices.
- Generated and excluded from all budgets: `Cargo.lock`,
  `tools/galen-oracle/SHA256SUMS`, oracle-written files under
  `tests/conformance/corpus/galen-core-v1/expected/`, `insta` snapshot files
  (`*.snap`), and the verbatim Apache-2.0 licence text.

No comparable history exists for sizing. The only prior plan,
`docs/execplans/documentation-foundation.md`, was documentation-only, set no
size, time, or iteration budget, and forbade code. The budgets below are
therefore first estimates from the survey in `Context and orientation`, with
about one third contingency, and repeated pressure on them is a signal to
revisit scope, not to raise them.

- Files: more than 45 changed non-ExecPlan, non-generated files.
- Code: more than 1,900 net lines. Estimate: about 1,050 lines of Rust across
  nine modules, 330 of Java, 40 of Gherkin, 30 of Makefile.
- Test data: more than 900 net lines. Estimate: about 80 cases at roughly
  eight lines each.
- Configuration: more than 220 net lines. Estimate: about 25 in `Cargo.toml`,
  10 in nextest configuration, 110 in `pom.xml`.
- Documentation: more than 480 net lines. Estimate: about 110 for the decision
  record, 90 for the developers' guide, 60 across the design, context, layout,
  contents, and users' guide, and 60 for corpus provenance.
- Interface: any need for a `pub` item in `src/`, or for a Cargo feature.
- Dependencies: any crate, Maven artefact, or tool not listed in
  `Interfaces and dependencies`.
- Architecture: any need to run Java during `make test`, to hand-edit an
  expected file, to build Galen from source, or to change the pinned Galen
  identity.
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
  limits, the bundled Rhino 1.7.7.2 script engine, or Selenium classes loading
  at start-up). Severity: high. Likelihood: medium. Mitigation: `EP-M0` proves
  the six central witnesses on JDK 21 before any Rust is written. Contingency,
  in order: JDK 27 (installed), then a Java 8 container under rootless Podman.
  Either contingency changes the recorded runtime and needs owner approval.
- Risk: the committed expected answers drift from Galen, or are edited by
  hand, and ordinary gates keep passing because they only replay the record.
  Severity: high. Likelihood: low. Mitigation: `make oracle-verify` re-asks
  every question and fails on any difference; the developers' guide makes it a
  required check for any change touching the corpus, the adapter, or the pin.
  Residual gap: no hosted job runs it (see decision D6).
- Risk: Galen reads ambient configuration (a `galen.config` file in the
  working directory or home directory), which changes the `~` tolerance and
  whether visibility is checked. Severity: medium. Likelihood: medium.
  Mitigation: the child runs in an empty temporary working directory with
  `user.home` pointing at another empty directory, a cleared environment, and
  explicit property values; the adapter echoes the effective values and the
  harness rejects a mismatch.
- Risk: Maven resolves a different transitive jar than the one recorded.
  Severity: medium. Likelihood: low. Mitigation:
  `tools/galen-oracle/SHA256SUMS` lists every resolved jar, and
  `make oracle-build` fails unless the resolved set matches it exactly in both
  directions.
- Risk: old transitive dependencies (Selenium 3.14.0, Jackson 2.9.7) carry
  known vulnerabilities. Severity: low. Likelihood: high. Mitigation: they run
  only on a developer machine, on repository-controlled input, with no network
  use at run time and no installation outside `target/`. They never ship. The
  decision record states this boundary.
- Risk: the corpus encodes Galen's parsing quirks (for example a missing `px`
  accepted after `>`), and a later reader mistakes a recorded quirk for a
  feature the profile promises. Severity: medium. Likelihood: medium.
  Mitigation: every case carries a `disposition` of `core` or `quirk`; this
  task records what Galen does and explicitly does not decide profile admission
  (decision D8).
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
- [x] (2026-12-08) Initial draft written.
- [ ] Expert design review applied (in progress; findings not yet folded in).
- [ ] Plan approved by the owner, including decisions D1, D2, D5, D6, and D7.
- [ ] `EP-M0` feasibility probe: pinned Galen answers the six central
  witnesses on the recorded JDK.
- [ ] `EP-M1` pure comparison core and negative control pass without Java.
- [ ] `EP-M2` oracle adapter, build pinning, and recorded seed corpus.
- [ ] `EP-M3` recorded replay, live verification, and behavioural acceptance.
- [ ] `EP-M4` documentation, decision record, and delivery closure; roadmap
  1.1.1 ticked.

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
  CSS pixels for this slice; fractional measurements are out of scope here and
  belong to browser correspondence (roadmap 1.2.1).
- Observation: Galen's range parser is more permissive than the illustrative
  grammar in `docs/gallus-design.md` §5.2. Evidence (by reading source, to be
  confirmed by the oracle in `EP-M2`): `width > 100` parses without `px`;
  non-numeric text before the first digit is skipped; a leading `-` is
  accepted. Impact: recorded as `quirk` cases; the design grammar is not
  changed by this task (decision D8).
- Observation: the host had no Java when planning began; the owner then
  installed OpenJDK 21.0.13 (default `java`, `javac`, and Maven 3.9.9 runtime)
  and OpenJDK 27.0.1 (with compiler). JDK 21 is the oldest available on Rocky
  10. Both compilers accept `--release 8` with an obsolescence warning. Impact:
  decision D2.
- Observation: Verus is not installed on the host and the repository
  configures neither Verus nor Kani (Kani is installed but unwired). Impact:
  decision D5.
- Observation: `AGENTS.md` says the nextest configuration serializes
  compiler-spawning tests, but only the `ui` profile does. Impact: the
  live-oracle tests need their own serialized test group.

## Decision log

- D1. Decision: use `com.galenframework:galen-core:2.4.4` from Maven Central
  as the executable form of the design's pin
  `6c7dc1f11d097e6aa49c45d6a77ee688741657a4`, and record both identities.
  Rationale: the pin has no published build, and it differs from tag
  `galen-2.4.4` only in `pom.xml` version fields, so the compiled classes are
  the same code. The rejected alternative, building Galen from source at the
  pin, drags in a Node.js 6 download through `frontend-maven-plugin`,
  decade-old Maven plugins, and a build that upstream only ran on JDK 8, all to
  reproduce a jar that already exists with a published checksum. This is a
  clarification of `docs/gallus-design.md` §7.1, which names only the commit;
  `EP-M4` records it there and in the decision record. Needs owner acceptance.
  Date/Author: 2026-12-08, planning agent.
- D2. Decision: record OpenJDK 21 (the host default, an LTS release, and the
  JDK Maven runs on) as the oracle runtime; compile the adapter with
  `--release 17`. Rationale: JDK 21 is the oldest release available on the host
  platform and is what `java` and `mvn` resolve to, so the recorded runtime
  matches what a contributor gets by default. JDK 27 is kept as the first
  contingency. The runtime's vendor and version are written into every expected
  file, so a different runtime is visible, not silent. Needs owner acceptance.
  Date/Author: 2026-12-08, planning agent.
- D3. Decision: two tiers. The *recorded* tier replays committed oracle
  answers and runs in ordinary gates without Java. The *live* tier asks the
  pinned Galen build and runs only through `make oracle-verify` and
  `make oracle-record`. Rationale: roadmap 1.3.1 forbids Java in normal checks,
  and hosted CI provisions no JDK. Recording alone would let drift hide;
  live-only would make every gate depend on Java. The two tiers share one
  comparison core, so the recorded tier cannot quietly use different rules.
  Date/Author: 2026-12-08, planning agent.
- D4. Decision: the harness is one integration-test binary,
  `tests/conformance/main.rs`, organized as ports and adapters, not a new crate
  and not a feature-gated module in `src/`. Rationale: `docs/gallus-design.md`
  §4 says to keep components as modules until a packaging boundary is
  demonstrated. A test binary adds no public interface, no doctest obligations,
  and no compiled code in the library. The rejected alternative, a
  `conformance` Cargo feature inside the crate, would let later comparisons see
  crate internals but would add a feature and public surface before any
  consumer exists. Task 1.1.2 supplies the first real candidate and may promote
  the harness under the abstraction policy in `AGENTS.md` if the test-binary
  boundary then proves too narrow. Date/Author: 2026-12-08, planning agent.
- D5. Decision: no Verus or Kani proof in this task. The witness lemma is
  discharged by exhaustive enumeration over a small domain plus a `proptest`
  property; its statement is recorded for reuse. Rationale: see
  `Formal verification decision`. In short, the only evaluator this task
  contains is a test-only reference model that 1.1.2 replaces; the authority
  for inclusivity is Galen's observed behaviour, which no proof reaches; and
  wiring a prover (pin files, Makefile target, contract tests) for a
  four-comparison fact about scaffolding would be an artificial obligation.
  Needs owner acceptance, since the brief asks for Verus wherever contractual
  logic warrants it. Date/Author: 2026-12-08, planning agent.
- D6. Decision: no hosted CI job runs the live oracle in this task.
  Rationale: it would need JDK and Maven provisioning, a dependency cache,
  network access to Maven Central, and updates to the workflow contract checks,
  which is a separate reviewable change. The cost is that drift is caught only
  when someone runs `make oracle-verify`. Recommended follow-up: add the hosted
  job before roadmap 1.3.2 publishes a live conformance matrix. Needs owner
  acceptance. Date/Author: 2026-12-08, planning agent.
- D7. Decision: record the oracle contract as a proposed decision record,
  `docs/adrs/adr-0001-galen-oracle-harness.md`, covering D1, D2, D3, the
  outcome classification, and the corpus record format. Rationale:
  `docs/gallus-design.md` §13 names the Galen compatibility contract as a
  decision-record candidate, and these choices are hard to reverse once later
  tasks build on the corpus. Its status stays `Proposed` until the owner
  accepts it; this plan does not self-accept. Date/Author: 2026-12-08, planning
  agent.
- D8. Decision: this task records what Galen does; it does not decide what
  `galen-core-v1` admits. Cases are tagged `core` (the forms named in design
  §5.1 and §5.2) or `quirk` (anything Galen accepts or rejects surprisingly).
  Rationale: profile admission is a product decision tied to the parser in
  1.1.2 and 1.2.1. Recording quirks now is cheap and prevents a parser from
  being written against the illustrative grammar alone. Date/Author:
  2026-12-08, planning agent.
- D9. Decision: only an upstream `SyntaxException` counts as *rejection*. Any
  other exception from Galen while reading or validating is reported as the
  harness failure `oracle_exception`, with the case quarantined and explained.
  Rationale: Galen throws `IllegalArgumentException` and `NullPointerException`
  on some inputs. Treating every exception as "Galen said no" would turn
  harness bugs and upstream crashes into negative syntax evidence, which
  `docs/gallus-design.md` §7.2 forbids. Date/Author: 2026-12-08, planning agent.
- D10. Decision: the adapter answers a whole batch in one Java process, and
  the harness never keeps a process alive between test functions. Rationale:
  starting a Java process per case would cost about a second each for roughly
  eighty cases. A shared long-lived process would need a process-wide handle,
  which the fixture guidance rules out because such a handle is never dropped.
  One short-lived process per verification run has a clear owner, deadline, and
  clean-up. Date/Author: 2026-12-08, planning agent.

## Outcomes & retrospective

Not yet started. At completion this section will compare the result with the
purpose above, list every discovery reconciled with the documents in
`Conformance basis`, and record lessons for task 1.1.2.

## Context and orientation

The inspected base revision is `dde1d47` on `origin/main` ("Add Gallus product
and architecture documents"). The working branch was created from it and holds
only this plan.

### What exists

The repository is a single Cargo package, `gallus` 0.1.0, edition 2024, with no
workspace, no features, and no dependencies of any kind. `src/lib.rs` contains
a crate comment and `pub const fn greet() -> &'static str`. `tests/stub.rs`
contains one placeholder test whose module comment says to delete it once real
tests exist. A code-graph index of the tree shows twelve files and no other
Rust symbols.

The Rust toolchain is pinned to `nightly-2026-12-03` in `rust-toolchain.toml`,
using the Cranelift code generator and the mold linker for development builds.
`clippy.toml` sets a cognitive-complexity threshold of 9, a 70-line function
limit, at most four function arguments, and disallows reading or writing
environment variables through `std::env`. `Cargo.toml` denies, among others,
`expect_used`, `unwrap_used`, `indexing_slicing`, `string_slice`,
`float_arithmetic`, the lossy cast lints, `print_stdout`, `print_stderr`, and
`missing_docs`. These apply to test binaries too, apart from the test-only
allowance for `expect`.

### Gates as they really are

`make all` runs `check-fmt`, `lint`, `test`, `test-ui`,
`test-workflow-contracts`, then `spelling`. `make typecheck` exists (it runs
`cargo check --all-targets --all-features`) but is not part of `all`.
`make markdownlint` and `make nixie` exist and are not part of `all`.
`make test` uses `cargo nextest` when available and then runs doctests.
`make test-ui` is a deliberate no-op while no `tests/compile_*.rs` exists.
Hosted CI (`.github/workflows/ci.yml`) runs on `ubuntu-latest`, provisions no
Java, and exercises tests through the coverage action, not `make test`. No
Makefile target mentions Java, Verus, or Kani.

### What the upstream documents say about this task

`docs/roadmap.md` lists 1.1.1 as unchecked, with no deferral attached, and
1.1.2 as its only direct dependant. All 29 roadmap checkboxes are unchecked,
which matches the tree. `docs/gallus-design.md` §7 pins Galen by commit, asks
for the runtime, dependency manifest, configuration, locale, and adapter
revision to be recorded, and names the 239/240/720/721 witnesses and the
exclusive-upper-bound negative control. `docs/terms-of-reference.md` requires
"the revision, runtime, licence provenance, harness inputs, and normalized
outputs" to be recorded for the pinned Galen dependency. `docs/context.md`
defines *compatibility profile*, *syntax oracle*, *semantic oracle*,
*conformance corpus*, *differential discrepancy*, and the four statuses
`passed`, `failed`, `inconclusive`, and `error`.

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
  three. `EP-M4` adds them.
- `docs/gallus-design.md` §7.2 asks for held-out cases; the roadmap schedules
  them in 4.2.2, not here. They are out of scope, and the corpus layout must
  not prevent them.
- `docs/users-guide.md` still describes a rendered project template, not
  Gallus, while `README.md` says it covers current scaffold commands. Fixing
  that mismatch is outside this task; `EP-M4` adds only the new Makefile
  targets to its target list.
- `docs/context.md` calls `galen-core-v1` a *proposed* profile. This task does
  not change that status (decision D8).

### What Galen does at the pin

These facts come from reading Galen's source at the pinned commit. They are
predictions until `EP-M0` and `EP-M2` confirm them by execution.

- `Range.holds` treats `a to b` as inclusive at both ends, `>` and `<` as
  strict, and `>=` and `<=` as inclusive. `~ n` becomes `n - d to n + d`, where
  `d` is the configuration property `galen.range.approximation`, default 2.
- Range bounds are fixed-point: an integer value and a decimal precision.
- `SpecReader.read(String)` reads one specification line.
  `PageSpecReader.read(InputStream, ...)` reads a whole specification. Both
  signal a syntax error with `com.galenframework.parser.SyntaxException`.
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
`commit-message`, and `pr-creation`. Load `rust-verification` only if decision
D5 is overturned. Use the `codegraph` tools for code navigation.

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

- `REQ-pin`: the oracle's identity (commit, artefact coordinates, checksum of
  every jar) and runtime inputs (JDK vendor and version, properties, locale,
  time zone, encoding, adapter revision) are recorded and checked.
- `REQ-provenance`: every corpus case states its origin and licence.
- `REQ-sources`: the corpus holds sources Galen accepts and sources Galen
  rejects, for absolute width and height ranges and for `visible`.
- `REQ-structures`: Galen's parsed result for each accepted source is recorded
  in a normalized form.
- `REQ-observations`: one observation record format feeds both the oracle and
  any candidate evaluator.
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
ToR pinned-Galen row -> REQ-provenance -> EP-M2 -> AC-provenance
C3 -> V1 -> REQ-sources -> EP-M2, EP-M3 -> AC-syntax
C3 -> V2 -> REQ-structures, REQ-observations -> EP-M2, EP-M3 -> AC-structure
design §7.2 harness outcomes -> REQ-partition -> EP-M1, EP-M3 -> AC-partition
design §7.1 negative control -> V2 -> REQ-control -> EP-M1, EP-M3 -> AC-control
S3 baseline "corpus and harness not yet present" -> GAP-no-corpus -> EP-M2
```

The `AC-` identifiers are defined in `Validation and acceptance`.

This task supplies the first evidence toward V1 and V2. It does not discharge
them: V1 and V2 concern agreement between *Gallus* and Galen, and Gallus has no
parser or evaluator yet. GAP1 stays open until 1.1.2 and 1.2.1.

## Verification plan

### Abstract model

The model has four kinds of value.

A *query* is either a syntax query (a source text, read as one specification
line or as a whole page specification) or a validation query (one specification
line, an object name, and an observation).

An *observation* says, for one object: whether it is present, whether it is
displayed, and, when present, its area as integer left, top, width, and height
in CSS pixels.

An *oracle answer* is one of: `accepted` with a normalized structure;
`rejected` with a message and optional line; `passed`; or `failed` with
messages. A syntax query yields only the first two; a validation query yields
only the last two, or `rejected` if its specification line does not parse.

A *harness failure* is one of: `oracle_unavailable` (no launch descriptor or no
runnable Java), `oracle_timeout`, `oracle_crash` (the process ended abnormally
or before answering), `protocol_violation` (output that is not a well-formed
answer for a known query), `oracle_exception` (Galen raised something other
than a syntax error), `unsupported_operation` (the adapter's page double was
asked for something it does not model), and `pin_mismatch` (the adapter's
reported identity, runtime, or configuration differs from the corpus manifest).

An *exchange* is therefore `Result<OracleAnswer, HarnessFailure>`. A
*comparison* of an exchange with a candidate's answer yields `agree`,
`discrepancy` (with a kind: recognition, rejection, structural, or semantic), or
`inconclusive` carrying the harness failure.

The *reference model* for a range is a lower and an upper bound, each either
absent or a fixed-point number, and each marked inclusive or exclusive. Its
verdict on a present, displayed element of width `w` is: every present bound is
satisfied by `w`. The *mutant family* is the reference model with the upper
bound, the lower bound, or both, forced to exclusive.

Malformed inputs are handled by classification, not by panicking: bytes that
are not a well-formed answer become `protocol_violation`; a corpus case with no
expected file, a duplicate identifier, or a source hash that does not match its
text is a corpus error that fails the run.

### Invariants and lemmas

- `INV-partition` (establishes `REQ-partition`): the classifier is total and
  single-valued. For every process outcome (exit status or signal, standard
  output bytes, whether the deadline passed, whether output exceeded its size
  limit) and every query, it returns exactly one exchange value and never
  panics.
- `INV-no-false-rejection` (establishes `REQ-partition`): the classifier
  returns `rejected` only when the adapter's response for that query explicitly
  says so. Timeouts, crashes, missing responses, non-zero exits, and malformed
  output never produce `rejected`, `accepted`, `passed`, or `failed`.
- `INV-inconclusive-is-not-agreement` (establishes `REQ-partition`): a harness
  failure always compares as `inconclusive`, whatever the candidate answered,
  and is excluded from every agreement count and its denominator. A run with
  zero eligible cases in a required partition fails; it does not pass vacuously.
- `INV-corpus-integrity` (establishes `REQ-provenance`, `REQ-pin`): case
  identifiers are unique; every case has exactly one expected record and every
  expected record has a case; each case's recorded hash matches its source
  text; every expected record names the manifest's pin and runtime; every case
  has an origin and a licence.
- `INV-witness-partition` (establishes `REQ-sources`, `REQ-control`): the
  seed corpus contains, for the central range, a witness in each of the classes
  below-lower, at-lower, at-upper, above-upper, absent, and not displayed, and
  for each admitted range form at least one passing and one failing witness.
- `L-witness-adequacy` (establishes `REQ-control`): for every pair of integer
  bounds `lo <= hi`, the reference model for `lo to hi` gives fail, pass, pass,
  fail at `lo - 1`, `lo`, `hi`, `hi + 1`; the exclusive-upper mutant differs
  from it at `hi` and nowhere else among the four; the exclusive-lower mutant
  differs at `lo` and nowhere else; when `lo = hi` the two differences coincide
  at the single value.
- `L-oracle-inclusive` (establishes `REQ-control`): the pinned Galen build's
  recorded answers for `width 240 to 720 px` at 239, 240, 720, 721 are fail,
  pass, pass, fail. This is an empirical claim about the oracle, discharged by
  recording and live verification, not by reasoning.
- `L-control-detected` (establishes `REQ-control`): comparing the recorded
  answers with the exclusive-upper mutant yields exactly one discrepancy, of
  kind semantic, at width 720; comparing them with the reference model yields
  none.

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
  was written. Depends on: `make oracle-build`.
- `AXIOM-jvm`: the recorded JDK executes Java 8 bytecode as specified.
  Depends on: the live tier. Exercised, not proven, by `EP-M0`.
- `AXIOM-process`: the operating system delivers a child's exit status and
  honours a kill request. Depends on: the subprocess adapter. Exercised by the
  live timeout test.

Repository-owned logic that builds on these interfaces (the page double, the
normalizer, the classifier, the configuration isolation) is verified against
the real Galen build in the live tier, not assumed.

### Methods per obligation

- Obligation: `INV-partition` and `INV-no-false-rejection`.
  Method: a parameterized `rstest` table over the finite outcome partition,
  plus a `proptest` property over arbitrary output bytes and exit statuses.
  Rationale: the partition is small and explicit, so a table states it exactly;
  arbitrary bytes are a broad input space where sampling finds parser panics
  that a table would miss. Domain: exit status in `{0, 1, 2, 137}` or signal;
  deadline passed or not; output empty, truncated, oversized, valid,
  valid-for-another-query, or random bytes up to 4 KiB. Artefact:
  `tests/conformance/classify.rs` and its tests. Evidence:
  `cargo nextest run --test conformance classify` fails before the classifier
  exists (missing symbol), then passes. Non-vacuity: the table includes at
  least one row reaching each of the four answers and each of the seven
  failures, asserted by a completeness test that enumerates both enums. The
  property records, with `prop_assert!` on a counter, that generated cases
  reach both well-formed and malformed responses. Negative control: temporarily
  map a non-zero exit to `rejected`; the table row for exit status 1 must fail;
  revert.
- Obligation: `INV-inconclusive-is-not-agreement`.
  Method: `rstest` table over the product of exchange kinds and candidate
  answers, plus a snapshot of the rendered agreement report. Rationale: the
  product is finite (eleven exchange kinds by four candidate answers) and can
  be enumerated in full. Artefact: `tests/conformance/compare.rs`,
  `tests/conformance/report.rs`. Evidence: focused test run; snapshot review
  with `cargo insta review`. Non-vacuity: a test feeds a run in which every
  case is a harness failure and asserts the run is reported as failed with zero
  agreements, not passed.
- Obligation: `INV-corpus-integrity`.
  Method: named `rstest` cases over the committed corpus and over small
  in-memory corpora each broken in one way. Rationale: each integrity rule is a
  distinct, finite condition. Artefact: `tests/conformance/corpus.rs`.
  Evidence: focused test run. Non-vacuity: one deliberately broken corpus per
  rule (duplicate identifier, missing expected record, orphan expected record,
  hash mismatch, missing licence, wrong pin) must each be rejected with its own
  error variant.
- Obligation: `INV-witness-partition`.
  Method: a test that classifies every committed case and asserts each required
  class is non-empty. Artefact: `tests/conformance/acceptance.rs`. Non-vacuity:
  this obligation is itself the non-vacuity guard for the corpus; it fails if a
  class is emptied.
- Obligation: `L-witness-adequacy`.
  Method: exhaustive enumeration of all `0 <= lo <= hi <= 12` (91 ranges, four
  witnesses each, three mutants) in a deterministic test, plus a `proptest`
  property over `lo`, `hi` drawn from the whole `i32` range with `lo <= hi`
  built by construction, not by filtering. Rationale: see
  `Formal verification decision`. Artefact: `tests/conformance/model.rs`.
  Evidence: focused test run. Non-vacuity: bounds are constructed as `lo` and
  `lo + span`, so no case is discarded; the property classifies `span == 0` and
  `span > 0` and asserts both occur. Negative control: the mutant family *is*
  the control; in addition, replacing the reference model's `<=` with `<` must
  fail the enumeration; revert.
- Obligation: `L-oracle-inclusive`.
  Method: recorded answers checked in the recorded tier; the same answers
  re-derived in the live tier. Artefact: expected records for cases
  `dim-width-range-239`, `-240`, `-720`, `-721`;
  `tests/conformance/acceptance.rs`; `tests/conformance/live.rs`. Evidence:
  `make test` and `make oracle-verify`. Non-vacuity: the live tier fails if the
  adapter's echoed pin, runtime, or configuration differs from the manifest, so
  a stale or mis-configured oracle cannot satisfy it.
- Obligation: `L-control-detected`.
  Method: a behavioural scenario and a named test comparing the recorded
  answers with the reference model and with each mutant. Artefact:
  `tests/features/oracle_harness.feature`, `tests/conformance/acceptance.rs`.
  Evidence: the scenario passes; a snapshot shows the single discrepancy.
  Non-vacuity: the assertion is on the exact set of disagreeing case identifiers
  (`{dim-width-range-720}`), so both "no discrepancy" and "every case
  disagrees" fail.

Seeds and regressions: `proptest` regression files under
`tests/conformance/proptest-regressions/` are committed when produced.
Temporary seeded faults are applied and reverted within one working session and
are never committed; the transcript of each rejection is recorded in
`Artefacts and notes`.

### Formal verification decision

Neither Verus nor Kani is planned for this task (decision D5).

The candidate obligation is `L-witness-adequacy`, the only statement here that
quantifies over an unbounded domain. It is a fact about four comparisons. It
concerns the reference model, which is test scaffolding that task 1.1.2
replaces with the production evaluator. The property that actually carries
risk, that Galen's upper bound is inclusive, is empirical and is settled by
asking Galen, which no prover can do. A proof here would also require the
repository's first prover wiring (pinned version and checksum files, a Makefile
target, contract tests), which is a larger change than the lemma. Exhaustive
enumeration over a small domain plus generated cases across the full integer
range gives adequate assurance for scaffolding.

What a proof would add: certainty for all mathematical integers, where the
tests give certainty for 91 ranges and sampled confidence beyond. What it would
leave unverified regardless: the oracle's behaviour, the Java adapter, the
classifier, and the subprocess boundary.

Where Verus becomes warranted is recorded for the next task. When 1.1.2
introduces the production range type and evaluator, the contractual kernel is
Galen's fixed-point comparison: an observed measurement is truncated toward
zero at the range's precision and compared with integer bounds. The statements
to carry forward, as hypotheses about the eventual proof, are:

```plaintext
SPEC  holds(range, v) == forall present bound b in range: satisfies(b, v)
L1    inclusive bounds: holds(lo to hi, v) <==> lo <= v && v <= hi
L2    boundary witnesses: for lo <= hi, holds at lo and hi; fails at lo-1, hi+1
L3    mutation distinction: exclusive-upper differs from L1 exactly at v == hi
L4    truncation: scaling by 10^p then truncating toward zero is monotone,
      and holds depends on v only through the truncated value
L5    approximation: (~ n with delta d) == (n - d to n + d)
```

No `assume`, `admit`, or trusted proof body is to be introduced to make any of
these compile ahead of that milestone.

### Suggested BDD features

The repository has no behaviour-driven development (BDD) runner yet. This plan
adds `rstest-bdd`, an authorized dependency, so the scenarios below are
adopted, not merely proposed. Proposed path:
`tests/features/oracle_harness.feature`, bound by step definitions in
`tests/conformance/bdd.rs`. They run in the recorded tier, without Java.

```gherkin
Feature: Galen oracle harness for absolute dimensions and visible
  The harness reports what the pinned Galen build answered, and never
  mistakes its own failures for answers.

  Scenario: Inclusive bounds agree with the reference evaluator
    Given the recorded galen-core-v1 seed corpus
    And the reference range evaluator
    When every dimension witness is compared with the recorded oracle answers
    Then no discrepancy is reported
    And the agreement count equals the number of eligible witnesses

  Scenario: An exclusive upper bound is exposed at the boundary witness
    Given the recorded galen-core-v1 seed corpus
    And an evaluator that treats the upper bound as exclusive
    When every dimension witness is compared with the recorded oracle answers
    Then exactly one semantic discrepancy is reported
    And it is for the witness "dim-width-range-720"

  Scenario: A rejected source is recorded as rejection
    Given the recorded answer for the source "width 240 to 720 px trailing"
    When the answer is classified
    Then it is a rejection with a message

  Scenario: A missing oracle runtime is inconclusive, not a rejection
    Given a launch descriptor that names a Java program which does not exist
    When the harness asks the oracle about "width 240 to 720 px"
    Then the outcome is the harness failure "oracle_unavailable"
    And the comparison is inconclusive

  Scenario: A corpus case without a recorded answer fails the run
    Given a corpus in which one case has no expected record
    When the corpus is loaded
    Then loading fails with a missing-expectation error naming that case
```

Scenarios 1 and 2 link to `REQ-control`, `EP-M3`, and `AC-control`. Scenarios 3
and 4 link to `REQ-partition`, `EP-M3`, and `AC-partition`. Scenario 5 links to
`REQ-provenance`, `EP-M3`, and `AC-provenance`. Runner command:
`cargo nextest run --test conformance bdd`.

## Plan of work

The work is one vertical slice built in four steps after a feasibility probe.
The shape follows ports and adapters. The *domain* is pure: queries,
observations, answers, harness failures, comparison, the reference model, and
the report. It has no file, process, or clock access. Two *driven ports* face
outward: an oracle port ("answer these queries") and a candidate port
("evaluate this validation query"). Adapters implement them: a recorded-corpus
adapter and a Java subprocess adapter for the oracle port; the reference model
and its mutants for the candidate port. Tests are the composition root.

### `EP-M0` feasibility probe (prototype)

Question: does `galen-core` 2.4.4, resolved from Maven Central, run on JDK 21
and answer the six central witnesses as predicted, under isolated configuration?

Create a throwaway Maven project under `target/galen-oracle-probe/` (inside
`target/`, so it is ignored by Git and by the code index). It declares the
single dependency `com.galenframework:galen-core:2.4.4` and one class with a
`main` method that: builds a page double holding one object named `object`;
reads `width 240 to 720 px` with `SpecReader`; runs
`new PageValidation(null, page, pageSpec, null, null).check("object", spec)`
for widths 239, 240, 720, 721, then for an absent and a not-displayed element;
reads `visible` and checks it against the same three element states; and prints
each result's error messages or `PASS`.

Expected observations: `FAIL`, `PASS`, `PASS`, `FAIL` for the four widths; an
"is absent on page" message; an "is not visible on page" message. Also confirm
that running from an empty working directory with `-Duser.home` set to an empty
directory, and with
`-Dgalen.range.approximation=2 -Dgalen.spec.global.visibility=true`, gives the
same answers, and note whether Galen honours those properties from the command
line or needs a `galen.config` file written into the working directory. Record
the resolved jar count and total size.

Go: all six answers match and the process exits within ten seconds. No-go: a
start-up failure or a differing answer. A start-up failure triggers the
contingencies under `Risks` and needs owner approval to change the runtime. A
differing answer triggers the oracle-disagreement tolerance.

The probe is deleted afterwards (`rm -rf target/galen-oracle-probe`). Its
transcript goes in `Artefacts and notes`. Nothing from it is committed.

### `EP-M1` pure comparison core and negative control

Assigned: `REQ-partition`, `REQ-control` (model half), `GAP-no-control`;
decisions D4, D5, D9.

Add the development dependencies listed in `Interfaces and dependencies` to
`Cargo.toml`. Create the integration-test binary `tests/conformance/main.rs`
with a module comment and these modules, each with its own `//!` comment and
each well under 400 lines: `domain.rs` (queries, observations, answers, harness
failures, exchange), `classify.rs` (process outcome to exchange), `compare.rs`
(exchange and candidate answer to comparison), `model.rs` (reference range
model, mutant family, candidate port), and `report.rs` (counts by kind with
denominators, rendered as text).

Red first: write the `rstest` tables for `INV-partition`,
`INV-no-false-rejection`, and `INV-inconclusive-is-not-agreement`, and the
enumeration and property for `L-witness-adequacy`, before the functions they
call exist. Run the focused command and confirm the failure is a missing symbol
or a failing assertion for the intended reason. Then implement the smallest
code that passes. Then refactor so each function reads as a sequence of named
steps; the classifier in particular should be a short dispatcher over named
predicates, not one long conditional.

Delete `tests/stub.rs` in the same commit that adds the first real test, as its
own comment instructs.

In this milestone the oracle port is exercised only with in-memory answers
constructed in tests. No corpus file and no Java exist yet.

Focused commands and results are in `Concrete steps`. End state: `make test`
passes without Java; the negative-control transcript is recorded.

### `EP-M2` oracle adapter, build pinning, and recorded seed corpus

Assigned: `REQ-pin`, `REQ-provenance`, `REQ-sources`, `REQ-structures`,
`REQ-observations`, `GAP-no-oracle`, `GAP-no-corpus`; decisions D1, D2, D3, D8,
D9, D10.

Add `tools/galen-oracle/`: a `pom.xml` declaring `galen-core` 2.4.4, pinned
plugin versions, compiler release 17, and a build directory of
`target/galen-oracle/` at the repository root; and Java sources for the
adapter. The adapter reads one JSON request document (a list of queries with
identifiers) from a file named on its command line and writes one JSON response
document. For each query it returns one of the four answers or one of the
adapter-side harness failures (`oracle_exception`, `unsupported_operation`). It
supplies its own `Page` and `PageElement` implementations built from the
observation record; every method not needed by width, height, or `visible`
throws a dedicated exception that the adapter reports as
`unsupported_operation`. Its response header echoes the Galen artefact version,
the JDK vendor and version, the effective Galen properties, locale, time zone,
encoding, and the adapter's own revision string.

Normalization keeps what matters and drops only incidentals: for a
specification line, the kind (`width`, `height`, `visible`), and for ranges the
bound values as decimal strings with their precision, which bounds are present,
and whether each is inclusive; for a page specification, object names with
locator type and value, section names in order, and each object's
specifications in order. Map ordering and Java object identities are the only
things removed.

Add Makefile targets `oracle-build`, `oracle-record`, and `oracle-verify`.
`oracle-build` runs Maven to compile the adapter and copy every resolved jar
into `target/galen-oracle/lib/`, then fails unless `sha256sum` of that
directory equals `tools/galen-oracle/SHA256SUMS` exactly, in both directions,
and finally writes `target/galen-oracle/launch.json` naming the absolute Java
program and class path. `oracle-record` depends on `oracle-build` and rewrites
the expected files. `oracle-verify` depends on `oracle-build` and runs the live
tests. The first creation of `SHA256SUMS` is a reviewed, deliberate step
recorded in `Artefacts and notes`; afterwards the file changes only with the
pin.

Create the corpus under `tests/conformance/corpus/galen-core-v1/`:

- `manifest.json`: profile name, Galen pin (commit and artefact coordinates),
  recorded runtime and configuration, adapter revision, and the corpus format
  version.
- `cases/`: hand-authored inputs, one JSON file per feature partition
  (`dimension-syntax.json`, `dimension-semantics.json`, `visible.json`,
  `page-structure.json`). Each case has an identifier, a query, a SHA-256 of
  its source text, feature tags, a `disposition` of `core` or `quirk`, an origin
  (`synthetic`, or an upstream path and commit), and a licence.
- `expected/`: one file per case file, written only by `make oracle-record`,
  holding each case's answer and the echoed pin and runtime.
- `README.md`, `LICENSE-APACHE-2.0`, and `PROVENANCE.md`: what the corpus is,
  how to regenerate it, and attribution for upstream-derived cases.

Seed content, about eighty cases:

- Dimension syntax, accepted: exact (`width 240px`, `height 40 px`), range
  (`width 240 to 720 px`), each comparison (`>`, `<`, `>=`, `<=`), `~`, and one
  decimal bound.
- Dimension syntax, rejected: trailing text after a complete range
  (`width 240 to 720 px trailing`, and upstream's `width 10 to 40 px 1234 px`),
  a missing unit (`width 100`), a missing upper bound, `width240px`, a
  malformed number, and an unknown specification word.
- Quirks, recorded whichever way Galen answers: `width > 100`, text before
  the first digit, a negative bound, and `visible` followed by an argument.
- Dimension semantics: the six central witnesses for width; the same for
  height; a passing and a failing witness for each comparison and for `~`
  either side of its tolerance.
- `visible`: present and displayed, absent, and present but not displayed.
- Page structure: a minimal whole specification with an `@objects` block, one
  named section, and one object carrying `visible` and a width range; the same
  with broken indentation; and upstream's `syntax-error.gspec` case with its
  expected line number.

Upstream-derived cases are re-read from the raw upstream files at the pinned
commit before being copied; nothing is transcribed from a summary.

Add the Rust side: `corpus.rs` (load and check `INV-corpus-integrity`, using
`cap-std` and `camino` for filesystem access rooted at the corpus directory),
`recorded.rs` (the oracle port backed by expected files), and `java.rs` (the
oracle port backed by the subprocess). The subprocess adapter reads
`launch.json`, clears the child's environment, sets an empty temporary working
directory and home directory, writes the request file, waits with a deadline
(default 60 seconds for a batch), reads at most a fixed number of output bytes
(default 4 MiB), kills and reaps the child on expiry, and hands the outcome to
the classifier from `EP-M1`. It then compares the response header with the
manifest and reports `pin_mismatch` on any difference. A missing `launch.json`
or a missing Java program yields `oracle_unavailable`.

Red first: corpus integrity tests against deliberately broken in-memory
corpora; a test that a missing launch descriptor gives `oracle_unavailable`.
The live tests are written in this milestone and marked
`#[ignore = "requires the pinned Galen oracle; run make oracle-verify"]`. Add a
nextest test group that runs them one at a time.

End state: `make oracle-build` and `make oracle-record` succeed on the host;
the committed corpus holds oracle-written answers; `make test` still passes
without Java.

### `EP-M3` recorded replay, live verification, and behavioural acceptance

Assigned: `REQ-control` (oracle half), `REQ-sources`, `REQ-partition`; closes
all three gaps.

Add `acceptance.rs`: load the committed corpus through the recorded adapter;
assert `INV-witness-partition`; compare every dimension and `visible` witness
with the reference model and assert no discrepancy; compare with each mutant
and assert the exact set of disagreeing identifiers; snapshot the rendered
agreement report (separate recognition, rejection, structural, and semantic
counts with denominators, plus inconclusive and quarantined counts).

Add `live.rs` (ignored tests): every case's live answer equals its recorded
answer; a batch run with a one-millisecond deadline yields `oracle_timeout`; a
launch with a class name that does not exist yields `oracle_crash`; a manifest
altered in memory to expect a different approximation value yields
`pin_mismatch`.

Add `tests/features/oracle_harness.feature` and `bdd.rs` with the scenarios from
`Suggested BDD features`.

Run the negative controls listed in `Verification plan` and record their
transcripts. Run the full gate sequence.

End state: every `AC-` item passes; the harness visibly rejects the
exclusive-bound evaluator using oracle-recorded answers.

### `EP-M4` documentation and delivery closure

Add `docs/adrs/adr-0001-galen-oracle-harness.md`, status `Proposed`, following
the template in `docs/documentation-style-guide.md`: the pin and its executable
artefact, the recorded runtime and configuration, the two tiers, the outcome
classification, the corpus record format and its interpretation version, the
security boundary for old dependencies, and the rejected alternatives.

Update `docs/gallus-design.md` §7.1 to name the artefact beside the commit and
reference the decision record, and §7.2 to list the harness-failure names
actually used. Add a short note to §5.2 pointing at the recorded quirk cases
without changing the grammar. Record in the design the carried-forward proof
statements from `Formal verification decision`, since they constrain the range
representation in 1.1.2.

Update `docs/context.md` with definitions for *witness*, *canonical
observation*, *negative control*, and *harness failure*.

Add a "Galen oracle harness" section to `docs/developers-guide.md` after
`## Tooling`: prerequisites (JDK 21, Maven, first-run network access to Maven
Central), the three targets, when `make oracle-verify` is required, how to add
a case, the rule that expected files are never hand-edited, how to update the
pin, and the reuse policy for the harness (owned by the conformance test
binary; later tasks add candidates through the candidate port; a second
consumer outside that binary triggers promotion under the abstraction policy).

Update `docs/repository-layout.md` for `tests/conformance/`, `tests/features/`,
`tools/galen-oracle/`, and `docs/adrs/`. Register the decision record and this
plan in `docs/contents.md`. Add the three targets to the target list in
`docs/users-guide.md`, stating that they are for contributors and that library
users never need Java; no other users' guide change is warranted because no
library behaviour changes.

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
- `EP-M1`. Outcome: the pure core and negative control pass in ordinary gates.
  Requirements: `REQ-partition`, model half of `REQ-control`. Evidence:
  `AC-partition` (table and property), `L-witness-adequacy` tests. Conformance:
  no `src/` change; only authorized dependencies; design §4 module boundary
  kept; no persisted format yet. Recovery: revert the milestone's commits;
  `tests/stub.rs` returns with them. Remaining: no oracle, no corpus.
  Compatibility: none.
- `EP-M2`. Outcome: the pinned oracle can be built, asked, and recorded; the
  seed corpus is committed. Requirements: `REQ-pin`, `REQ-provenance`,
  `REQ-sources`, `REQ-structures`, `REQ-observations`. Evidence: `AC-pin`,
  `AC-provenance`. Conformance: Java absent from `make test`; corpus format
  introduced and versioned (a persisted format, approved by this plan and
  recorded in the decision record); no trust boundary beyond a local child
  process. Recovery: `rm -rf target/galen-oracle` and rerun
  `make oracle-build`; a bad recording is discarded with
  `git checkout -- tests/conformance/corpus`. Remaining: acceptance wiring.
  Compatibility: none.
- `EP-M3`. Outcome: acceptance passes in both tiers. Requirements:
  `REQ-control`, closes `GAP-no-oracle`, `GAP-no-corpus`, `GAP-no-control`.
  Evidence: `AC-syntax`, `AC-structure`, `AC-control`, live verification.
  Conformance: trace links current; no unapproved interface. Recovery: revert
  the milestone's commits. Remaining: documentation. Compatibility: none.
- `EP-M4`. Outcome: documents agree with the tree; roadmap 1.1.1 ticked.
  Requirements: documentation duties in `AGENTS.md`. Evidence: documentation
  gates. Conformance: design and context updated; decision record proposed, not
  self-accepted. Recovery: revert documentation commits. Remaining: owner
  acceptance of the decision record; held-out cases (roadmap 4.2.2); hosted
  live job (D6). Compatibility: none.

No milestone introduces an alias, shim, wrapper, or parallel interface.

## Concrete steps

All commands run from the repository root. Gate output is captured with `tee`;
`pipefail` is set so a failing gate cannot look successful. Full gates are
delegated to the `scrutineer` agent, which runs them one after another.

`EP-M0`:

```sh
mvn -q -f target/galen-oracle-probe/pom.xml package dependency:copy-dependencies
java -Duser.home="$(mktemp -d)" -Dgalen.range.approximation=2 \
  -Dgalen.spec.global.visibility=true \
  -cp 'target/galen-oracle-probe/target/classes:target/galen-oracle-probe/target/dependency/*' \
  Probe
```

```plaintext
Expected: six lines; widths 239 and 721 report "which is not in range of 240
to 720px"; 240 and 720 report PASS; then "is absent on page" and "is not
visible on page"; exit status 0.
```

`EP-M1`:

```sh
cargo nextest run --test conformance classify compare model
```

```plaintext
Red:   error[E0425] or E0432 naming the missing classifier, comparison, or
       model symbol; then, once stubs exist, assertion failures naming the
       expected exchange or comparison.
Green: all classify, compare, and model tests pass.
```

`EP-M2`:

```sh
make oracle-build 2>&1 | tee /tmp/oracle-build-gallus-1-1-1-galen-core-v1-oracle-harness-and-corpus.out
make oracle-record 2>&1 | tee /tmp/oracle-record-gallus-1-1-1-galen-core-v1-oracle-harness-and-corpus.out
git status --short tests/conformance/corpus
cargo nextest run --test conformance corpus recorded java
```

```plaintext
Expected: oracle-build ends with the checksum comparison reporting no
difference; oracle-record writes one expected file per case file; a second
oracle-record leaves `git status` clean (recording is deterministic).
```

`EP-M3`:

```sh
cargo nextest run --test conformance acceptance bdd
make oracle-verify 2>&1 | tee /tmp/oracle-verify-gallus-1-1-1-galen-core-v1-oracle-harness-and-corpus.out
```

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

`make test-ui` is expected to print its intentional no-op message. `make nixie`
applies only when a Markdown file with a diagram changes; this plan adds no
diagram, so it is expected to pass trivially.

## Validation and acceptance

Acceptance items, each a behaviour a person can observe:

- `AC-partition`. `cargo nextest run --test conformance classify compare`
  passes. The table has a row for each of the four answers and each of the
  seven harness failures. The scenario "A missing oracle runtime is
  inconclusive, not a rejection" passes on a machine without Java.
- `AC-control`. The scenario "An exclusive upper bound is exposed at the
  boundary witness" passes, and the committed snapshot shows one semantic
  discrepancy for `dim-width-range-720` and none for the reference model.
- `AC-syntax`. The recorded corpus contains at least one accepted and one
  rejected source for each of: exact, range, each comparison, and `visible`;
  the partition test passes.
- `AC-structure`. Each accepted `core` source has a recorded normalized
  structure stating kind and, for ranges, bounds with precision and
  inclusivity; a snapshot shows the structure for `width 240 to 720 px`.
- `AC-pin`. `make oracle-build` fails if any resolved jar differs from, is
  missing from, or is extra to `tools/galen-oracle/SHA256SUMS` (demonstrated by
  temporarily appending a byte to one copied jar). `make oracle-verify` passes
  on the recorded runtime and reports `pin_mismatch` when the manifest is
  altered in memory.
- `AC-provenance`. Every case has an origin and licence; the integrity test
  rejects a case without them; `PROVENANCE.md` lists each upstream-derived case
  with repository, commit, path, and changes made.
- Live verification. `make oracle-verify` reports every case's live answer
  equal to its recorded answer, and the timeout and crash tests report
  `oracle_timeout` and `oracle_crash`.

Red-Green-Refactor evidence is recorded per milestone in `Artefacts and notes`:
the red command and its failure, the green run, and the gate run after
refactoring.

Quality criteria:

- Tests: `make test` passes without Java; `tests/stub.rs` is gone; no test is
  ignored except the live-oracle tests, each with a reason string.
- Verification: every obligation in `Methods per obligation` is discharged
  and its negative control recorded.
- Lint and types: `make lint` and `make typecheck` pass with no new lint
  suppression.
- Formatting and prose: `make check-fmt`, `make markdownlint`, and
  `make spelling` pass.
- Performance: no threshold. The recorded tier should add only seconds to
  `make test`; a live batch should finish well inside its 60-second deadline.
- Security: no network use at oracle run time; old dependencies confined to
  `target/`; `make audit` still passes for Rust dependencies.

Host-only and owner-only checks, separate from ordinary gates:

- `make oracle-build`, `make oracle-record`, and `make oracle-verify` need
  JDK 21, Maven, and, on first run, network access to Maven Central. They are
  not run by hosted CI.
- Only the owner can: approve this plan; accept decisions D1, D2, D5, D6, and
  D7; accept the proposed decision record; and approve any runtime change if
  `EP-M0` fails on JDK 21.

At each milestone boundary the conformance check from `Milestones and plateaus`
is recorded in `Progress`. An unapproved design departure sets the status to
`BLOCKED`.

## Idempotence and recovery

Every step can be repeated. `make oracle-build` rebuilds into
`target/galen-oracle/` and re-checks checksums. `make oracle-record` is
deterministic: a second run must leave the working tree unchanged, and a
difference is itself a finding (non-deterministic oracle output) to record and
resolve before committing. Maven's download cache under `~/.m2` is shared and
is not deleted; the checksum comparison protects against a stale entry.

Nothing destructive is planned. The only deletion is `tests/stub.rs`,
recoverable with `git revert`. The corpus is recovered with
`git checkout -- tests/conformance/corpus`. Build output is removed with
`rm -rf target/galen-oracle target/galen-oracle-probe`.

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

Implementation evidence (probe transcript, red and green runs, negative
controls, checksum creation, live verification) is appended here by milestone.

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
- `thiserror = "2.0.21"`: the harness-failure and corpus-error enums.
- `camino = "1.2.6"` and `cap-std = "4.0.3"`: corpus file access.
- `tempfile = "3.27.0"`: the child's empty working and home directories.
- `wait-timeout = "0.2.1"`: a deadline on the child process.
- `sha2 = "0.10"` (exact patch chosen at implementation): case source hashes.

No `[dependencies]` entry is added; the library still depends on nothing.

Maven: `com.galenframework:galen-core:2.4.4` and its transitive closure, fixed
by `tools/galen-oracle/SHA256SUMS`. JSON handling in the adapter uses the
Jackson version Galen already brings. Tools: JDK 21 and Maven 3.9 on the host,
for the live tier only.

The shapes below must exist at the end of `EP-M3`. They are private to the test
binary; names may be refined, but the distinctions may not be collapsed.

```rust
/// What the pinned oracle said about one query.
pub(crate) enum OracleAnswer {
    Accepted(NormalizedStructure),
    Rejected(Diagnostic),
    Passed,
    Failed(Vec<String>),
}

/// Why the harness has no answer. Never evidence about the input.
#[derive(Debug, thiserror::Error)]
pub(crate) enum HarnessFailure {
    #[error("the oracle is unavailable: {0}")]
    OracleUnavailable(String),
    #[error("the oracle exceeded its deadline")]
    OracleTimeout,
    #[error("the oracle ended abnormally: {0}")]
    OracleCrash(String),
    #[error("the oracle response is malformed: {0}")]
    ProtocolViolation(String),
    #[error("the oracle raised a non-syntax exception: {0}")]
    OracleException(String),
    #[error("the page double does not model: {0}")]
    UnsupportedOperation(String),
    #[error("the oracle identity differs from the corpus manifest: {0}")]
    PinMismatch(String),
}

pub(crate) type Exchange = Result<OracleAnswer, HarnessFailure>;

/// Driven port: obtain the oracle's answers for a batch of queries.
pub(crate) trait Oracle {
    fn answer(&self, queries: &[Query]) -> Vec<(CaseId, Exchange)>;
}

/// Driven port: a candidate's verdict for one validation query.
pub(crate) trait Candidate {
    fn evaluate(&self, query: &ValidationQuery) -> CandidateAnswer;
}

pub(crate) enum Comparison {
    Agree,
    Discrepancy(DiscrepancyKind),
    Inconclusive(HarnessFailure),
}

/// Pure: what the child process did, before any interpretation.
pub(crate) struct ProcessOutcome {
    pub(crate) status: ExitKind,
    pub(crate) stdout: Vec<u8>,
    pub(crate) is_deadline_exceeded: bool,
    pub(crate) is_output_truncated: bool,
}

pub(crate) fn classify(outcome: &ProcessOutcome, queries: &[Query]) -> Vec<(CaseId, Exchange)>;
pub(crate) fn compare(exchange: &Exchange, candidate: &CandidateAnswer) -> Comparison;
```

Reuse policy: the conformance test binary owns these types. The recorded and
Java adapters are the only implementations of `Oracle`; the reference model and
its mutants are the only implementations of `Candidate` until 1.1.2 adds one
backed by the production evaluator. Nothing outside `tests/conformance/` may
parse expected files or re-implement classification; a second consumer means
promoting the harness under the abstraction policy in `AGENTS.md`, not copying
it. A repository sweep found no existing equivalent to reuse: the tree contains
only the `greet()` stub.

The adapter protocol and the corpus files carry a format version
(`gallus.oracle/1`). The version identifies how to interpret a record; it is
not a promise to read older formats, and a change to it rewrites the corpus in
the same commit.

## Revision note

- 2026-12-08: Initial draft from reconnaissance at `dde1d47`. An expert design
  review is in progress and its findings are not yet reflected. No
  implementation has started; all milestones remain.
