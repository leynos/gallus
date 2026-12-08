# Gallus documentation foundation – execution record

Status: documentation complete and locally validated at reviewed heads
`fb5a055d0bc0213831a85d6164aab7fbfe5bd730` and
`3839d3cacb26c6cef38bd9fd0a9fc33bf2388c63`; publication is recorded by the pull
request carrying this file. This record authorizes no runtime implementation.
Date: 2026-12-06. Audience: maintainers reviewing the documentation change.

## Outcome and authority

The project request authorizes a technical design, terms of reference, context,
GIST roadmap, and df12 README for Gallus, with the Python library as the target
experience and the tagline “Taking the swagger out of fragile CSS”. Delivery
must use vertical slices. The design must contain example PEG syntax and name
Galen as the syntax and semantic oracle for the IR.

The source baseline is Gallus commit
`464fa01e795e11e0f16e9758d84cf6c9cfa022df`. The skill basis is
`leynos/df12-documentation-skills` commit
`2aa55237cdb7c81b1056a15dffff36260d9a28bd`: technical design, terms of
reference, roadmap, df12 README, copy, and PR creation, with their referenced
standards. No installed `execplans` skill was available; the repository's
planning rules govern this bounded record.

## Scope and acceptance

Create the five requested documents and update the documentation index. Keep
the existing scaffold and proposed functionality distinguishable. Do not add a
Python package, runtime dependencies, generated Galen corpus, or claimed
implementation evidence as part of this documentation task.

The deliverables are:

- [README](../../README.md).
- [Terms of reference](../terms-of-reference.md).
- [Context](../context.md).
- [Technical design](../gallus-design.md).
- [Roadmap](../roadmap.md).

The [documentation contents](../contents.md) provides discovery. Roadmap tasks
describe subsequent implementation and remain unchecked.

Acceptance requires consistent Python examples, explicit oracle
responsibilities, end-to-end slice outcomes, valid document links, valid
example syntax, and the applicable documentation gates. This record retains
unavailable checks as limitations rather than inventing successful runs.

## Plan and completed work

- [x] Inspect the baseline, repository instructions, and current df12 skills.
- [x] Establish a shared API, goal IDs, terminology, and design outline.
- [x] Verify relevant Galen, agent-browser, PEG, PyO3, and strategy interfaces
  against primary sources; pin implementation-specific references.
- [x] Draft standalone Python and PEG examples, then the documentation suite.
- [x] Cross-review oracle coverage, lifecycle ownership, strategy semantics,
  statuses, source provenance, and requirement traceability.
- [x] Validate documentation and retain the limits of local execution.

## Decision log

- Use `docs/gallus-design.md` to follow the repository's design filename
  convention.
- Make the first slice a Python check against a real browser, with syntax and
  semantic oracle witnesses inside the slice. Do not schedule component
  completion as separate product phases.
- Distinguish case identity, contract evaluation identity, and observation
  identity so resource and evidence reuse cannot silently change an assertion.
- Add a concrete-case shrink-tree route for mandatory breakpoint probes and
  saved failures, not only randomly generated inputs.
- Make fresh adapter configuration explicit and define bounded staged dynamic
  binding, cancellation-report retrieval, and independent replay.
- Keep the spelling gate's newly generated configuration in a separate base
  pull request, as `AGENTS.md` requires. Stack the documentation change on it.
- Use tables for component ownership and lifecycle transitions. The new design
  introduces no Mermaid diagram; repository-wide diagram validation still ran.
- Omit mandatory breakpoint combinations that violate a declared constraint,
  report each omission in the run report and manifest, and require every valid
  mandatory probe to run (design §8.1).
- Remove the redundant `package.homepage` Cargo metadata key so Cargo's
  `redundant_homepage` manifest lint does not warn.
- State the design scope and document precedence in the design front matter
  (commit `3839d3c`).
- Apply the no-horizontal-overflow guard strictly above 768 CSS pixels, and
  name 767, 768, and 769 as roadmap boundary cases (commit `3839d3c`).

## Verification record

| Check                                                                                                                 | Result and scope                                                                                                                                           |
| --------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `make help`                                                                                                           | Passed; README contributor entrypoint exists.                                                                                                              |
| `mdtablefix` 0.6.1 with the Makefile's wrap, renumber, breaks, ellipsis, and fences flags                             | Passed across the Markdown selection at the reviewed head; 17 files unchanged.                                                                             |
| `make markdownlint` with `markdownlint-cli2` 0.23.2                                                                   | Passed: 17 files linted with 0 issues, including the pinned spelling gate; the generated `typos.toml` was unchanged.                                       |
| `make nixie` using the documented `merman-cli` renderer                                                               | Passed across the repository; the initial Node renderer attempt timed out on an existing style-guide diagram.                                              |
| `make test-workflow-contracts`                                                                                        | Passed with the repository's pinned shared checker.                                                                                                        |
| Python and JSON examples                                                                                              | Syntax parsing passed; the proposed Gallus API does not exist yet, so these were not runtime tests.                                                        |
| Local links, heading anchors, footnotes, and roadmap dependencies                                                     | Passed; all task IDs resolve and all 29 tasks remain unchecked.                                                                                            |
| Documented PEG fragment                                                                                               | `peg` 0.1.19 generated a C recognizer, which compiled and passed five positive and six negative recognition cases. This does not claim Galen conformance.  |
| `git diff --check`                                                                                                    | Passed.                                                                                                                                                    |
| `make check-fmt` at `fb5a055`                                                                                         | Passed: `cargo fmt --all -- --check` clean; the Markdown formatter reported 17 files unchanged.                                                            |
| `make lint` at `fb5a055`                                                                                              | Passed: `cargo doc`, Clippy with warnings denied, and Whitaker completed. The only notice is Whitaker's older-toolchain `unstable.embed-metadata` warning. |
| `make typecheck` at `fb5a055`                                                                                         | Passed.                                                                                                                                                    |
| `make test` at `fb5a055`                                                                                              | Passed: nextest ran one test (one passed); doctests ran zero tests with zero failures.                                                                     |
| `make test-ui` at `fb5a055`                                                                                           | Passed as an intentional no-op: no `tests/compile_*.rs` targets exist.                                                                                     |
| Hosted `make check-fmt` on `3968a7d`                                                                                  | Failed on Markdown formatter drift in `docs/terms-of-reference.md` and `docs/gallus-design.md`; commit `0f0d4a7` applied the pinned formatter output.      |
| `make check-fmt`, `make markdownlint`, `make nixie`, `make spelling`, and `make test-workflow-contracts` at `3839d3c` | Passed; the documentation-only commit reran these gates.                                                                                                   |

Table 1: Validation evidence and its practical boundaries.

The design's V1–V7 obligations remain future implementation work. The
documentation checks above do not discharge them. GitHub check results belong
to the published branch revision and should be read alongside this record.
Hosted CI on `fb5a055` and `3839d3c` passed, including `make check-fmt`, after
the formatter repair; the earlier hosted failure belongs to `3968a7d`.

## Handoff and recovery

Review the terms of reference and context before the design, then use the
roadmap to select a bounded implementation plan. The first slice targets
R1/R3/R5, GAP1, and V1–V3; it does not require completion of later language or
pool optimizations.

A documentation rollback can revert the focused documentation commit without
changing the runtime scaffold. Keep this record historical after publication;
subsequent API or scope decisions belong in the current design and their own
execution records.
