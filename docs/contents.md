# Documentation contents

[Documentation contents](contents.md) is the index for the generated project's
documentation set.

## Product direction and design

- [Terms of reference](terms-of-reference.md) defines Gallus's users, goals,
  scope, success criteria, constraints, and open questions.
- [Domain context](context.md) defines the shared language for contracts,
  viewport cases, conformance, shrinking, and browser ownership.
- [Technical design](gallus-design.md) specifies the proposed Python library,
  Galen syntax and semantic oracle, typed IR, and browser execution model.
- [GIST roadmap](roadmap.md) sequences usable vertical slices with hypotheses,
  acceptance criteria, and dependencies.
- [Phase 1 Logisphere review](expert-reviews/phase-1-logisphere.md) assesses
  the first experiments and the evidence needed for further work.

## Decision records

- [ADR 0001: Galen oracle harness](adrs/adr-0001-galen-oracle-harness.md)
  records the pinned oracle, its two tiers, the corpus format, and the outcome
  classification.
- [ADR 0002: Width profile, proof, and browser ownership](adrs/adr-0002-width-profile-proof-and-browser-ownership.md)
  records the admitted width domain, the Verus kernel linkage, the pinned
  browser, fresh-session ownership, and the separate Python extension.

## Project guides

- [Documentation execution record](execplans/documentation-foundation.md)
  records the initial documentation scope, decisions, and validation limits.
- [Oracle harness execution plan](execplans/1-1-1-galen-core-v1-oracle-harness-and-corpus.md)
  records the delivery of the pinned `galen-core-v1` harness and seed corpus.
- [Width check execution plan](execplans/1-1-2-python-native-real-page-width-check.md)
  records the approved implementation of the first Python width slice.
- [Issue #25 cancellation execution plan](execplans/issue-25-cancel-an-in-flight-width-case-promptly-with-a-partial-report.md)
  records the prompt cancellation, staged execution and verified cleanup work.

- [User guide](users-guide.md) explains how to use the generated project and
  its public build and test commands.
- [Migration guide: v0.1.0 to v0.2.0](v0-2-0-migration-guide.md) explains how
  to handle prompt cancellation, close-time cleanup verification, and admission
  withholding.
- [Developer guide](developers-guide.md) explains the local workflow and
  implementation tooling for contributors.
- [Repository layout](repository-layout.md) explains the generated project's
  top-level files, directories, and ownership boundaries.
- [Documentation style guide](documentation-style-guide.md) defines the
  spelling, structure, Markdown, Architecture Decision Record (ADR), Request
  for Comments (RFC), and roadmap conventions used by this documentation set.

## Rust reference material

- [Reliable testing in Rust via dependency injection](reliable-testing-in-rust-via-dependency-injection.md)
  explains how to keep tests deterministic by injecting environment, clock,
  filesystem, and other external dependencies.
- [Rust doctest Don't Repeat Yourself guide](rust-doctest-dry-guide.md)
  explains how to write maintainable, executable Rust documentation examples.
- [Rust testing with `rstest` fixtures](rust-testing-with-rstest-fixtures.md)
  explains fixture-based, parameterized, and asynchronous testing with `rstest`.

## Engineering practice

- [Complexity antipatterns and refactoring strategies](complexity-antipatterns-and-refactoring-strategies.md)
  explains cognitive complexity, the bumpy-road antipattern, and refactoring
  approaches for maintainable code.
- [Scripting standards](scripting-standards.md) explains the preferred Python
  scripting stack, command execution patterns, and test expectations for helper
  scripts.
