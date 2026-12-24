# Repository layout

This document describes the generated repository layout. It is the canonical
reference for where source code, tests, configuration, automation, and
long-lived documentation belong.

## Top-level tree

The tree below shows the generated repository structure. It is intentionally
compact and omits build output such as `target/`.

```plaintext
.
├── .cargo/
│   └── config.toml
├── .config/
│   └── nextest.toml
├── .github/
│   ├── cv005.toml
│   ├── dependabot.yml
│   └── workflows/
│       ├── ci.yml
│       ├── coverage-backstop.yml
│       ├── coverage-main.yml
│       ├── delayed-pr-comment.yml
│       ├── dependabot-automerge.yml
│       ├── mutation-testing.yml

├── docs/
│   ├── adrs/
│   │   ├── adr-0001-galen-oracle-harness.md
│   │   └── adr-0002-width-profile-proof-and-browser-ownership.md
│   ├── contents.md
│   ├── developers-guide.md
│   ├── repository-layout.md
│   ├── users-guide.md
│   └── ...
├── python/
│   ├── Cargo.toml
│   ├── pyproject.toml
│   ├── requirements-dev.txt
│   └── src/
├── scripts/
│   ├── build-tools-common.sh
│   ├── check-build-tools.sh
│   ├── install-build-tools.sh
│   ├── render_width_proof.py
│   ├── serve_width_fixtures.py
│   ├── width-make-config.mk
│   ├── width-make-targets.mk
│   ├── width_correspondence.py
│   ├── width_correspondence_checks.py
│   ├── width_correspondence_compare.py
│   └── width_correspondence_config.py
├── src/
│   ├── agent_browser/
│   ├── case/
│   ├── contract/
│   ├── lib.rs
│   └── width.rs
├── tests/
│   ├── conformance/
│   │   ├── corpus/galen-core-v1/
│   │   ├── main.rs
│   │   └── ...
│   ├── features/
│   │   ├── oracle_harness.feature
│   │   └── width.feature
│   ├── fixtures/width/
│   ├── python/
│   └── scripts/
├── tools/
│   ├── chrome-for-testing/
│   │   ├── README.md
│   │   └── SHA256SUMS
│   ├── galen-oracle/
│   │   ├── SHA256SUMS
│   │   ├── pom.xml
│   │   ├── settings.xml
│   │   └── src/main/java/
│   └── mold/
│       ├── SHA256SUMS
│       └── VERSION
├── verification/
│   └── width_obligations.vrs
├── .yamllint-estate.yml
├── .yamllint.yml
├── AGENTS.md
├── Cargo.toml
├── LICENSE
├── Makefile
├── README.md
├── clippy.toml
├── codecov.yml
└── rust-toolchain.toml
```

## Path responsibilities

- `.cargo/config.toml`: Configures Cargo defaults for local development,
  including the Linux linker and the thread development flag.
- `.config/nextest.toml`: Bounds test runs with per-test and whole-run timeouts
  and serializes compiler-spawning tests in a `nested-cargo` group.
- `.github/cv005.toml`: Selects the workflows and output policy for the shared
  CV-005 contract checker.
- `.github/dependabot.yml`: Configures grouped dependency updates, cooldowns,
  and `rust-toolchain` tracking.
- `.github/workflows/ci.yml`: Runs the generated project's continuous
  integration checks.
- `.github/workflows/coverage-backstop.yml`: Dispatches the coverage publisher
  daily, so a merge that fires no push event still reaches the ratchet baseline.
- `.github/workflows/coverage-main.yml`: Publishes main-branch coverage through
  the shared coverage workflow. It runs on push to `main` and on dispatch; the
  shared publisher contract permits no other trigger.
- `.github/workflows/delayed-pr-comment.yml`: Posts a requested comment after a
  validated delay, through the shared reusable workflow.
- `.github/workflows/dependabot-automerge.yml`: Delegates Dependabot pull
  requests to the shared automerge workflow with least-privilege permissions.
- `.github/workflows/mutation-testing.yml`: Runs scheduled mutation testing
  through the shared `mutation-cargo` reusable workflow.

- `docs/`: Holds long-lived reference documentation, guides, style rules, and
  design material.
- `docs/adrs/`: Holds Architecture Decision Records, named
  `adr-nnnn-title-slug.md`.
- `docs/contents.md`: Indexes the documentation set and should be updated when
  documentation files are added, renamed, or removed.
- `docs/users-guide.md`: Explains how to use the generated project and its
  public build and test commands.
- `docs/developers-guide.md`: Explains the contributor workflow and local
  tooling used to work on the generated project.

- `docs/repository-layout.md`: Documents the repository tree and path
  responsibilities.

- `src/lib.rs`: Contains the library crate root and exported public API
  surface.
- `src/contract/`: Compiles the admitted `galen-core-v1` source into the typed
  contract, with located syntax, unsupported-feature, duplicate,
  reversed-bound, and overflow errors.
- `src/width.rs`: The production width kernel: checked pixel and range
  constructors and the total inclusive classifier.
- `src/case/`: The browser-independent case algebra: validated inputs, typed
  measurement evidence, the result precedence rules, and the pure evaluator.
- `src/agent_browser/`: The process adapter that owns one fresh agent-browser
  session per case, runs staged setup, readiness and probe batches, cancels
  through a per-invocation token, retains verified cleanup ownership in a
  supervisor, and quarantines after cleanup failure.
- `python/`: The separate PyO3 extension crate and its maturin build. It depends
  on the core library but is not part of the core library's dependency graph.
- `verification/`: The Verus interval specification and lemmas used by
  `make verify-width`; the generated proof file lives under `target/`.

- `scripts/`: Holds the build-tool installer, the read-only checker, the width
  proof renderer, the fixture server, the Makefile fragments, and the
  Python/Selenium correspondence script with its bounded check modules.
- `tests/`: Holds integration and behavioural tests that exercise public
  behaviour.
- `tests/conformance/`: Holds the `galen-core-v1` oracle harness as one
  integration-test binary, plus its committed corpus. The corpus source is test
  data and oracle-written records; `expected/` and the manifest seal are
  written only by `make oracle-record`. The same binary holds the production
  candidate, the live Selenium reference lane, the live adapter lane, and the
  width behavioural scenarios.
- `tests/fixtures/width/`: Holds the committed control, seeded, sentinel, and
  ambiguous pages, plus their digest manifest.
- `tests/python/`: Holds the end-to-end Python width checks, including the
  interruption and exception paths and a forwarded real-CLI readiness
  interruption check.
- `tests/scripts/`: Holds unit tests for the development scripts, run by
  `make test-scripts`.
- `tests/features/`: Holds Gherkin feature files bound to step definitions by
  `rstest-bdd`.
- `tools/galen-oracle/`: Holds the development-only Java adapter, its JUnit
  tests, its Maven build and settings, and the checksums of every resolved jar.
  Nothing here is a runtime dependency of the library.
- `tools/chrome-for-testing/`: Pins the Chrome for Testing release and the
  checksums that `make width-tools` verifies.
- `tools/mold/`: Pins the `mold` release version and the checksums the
  installer verifies.
- `.yamllint.yml`: Extends the shared estate configuration with local ignores
  only.
- `.yamllint-estate.yml`: Shared strict yamllint base, copied from the estate
  and not edited locally.
- `AGENTS.md`: Provides repository-specific working instructions for agents and
  contributors.
- `Cargo.toml`: Defines package metadata, dependencies, lint policy, and Cargo
  configuration.
- `LICENSE`: Records the project licence text.
- `Makefile`: Provides the public build, lint, test, coverage, and
  documentation validation commands.
- `README.md`: Introduces the project and gives the shortest useful
  getting-started path.
- `clippy.toml`: Configures Clippy lint behaviour that is not expressed
  directly in `Cargo.toml`.
- `codecov.yml`: Configures coverage reporting behaviour.
- `rust-toolchain.toml`: Pins the Rust toolchain channel and required
  components.

## Ownership boundaries

- Keep generated source code under `src/`. Add modules below `src/` when a
  feature grows beyond a small entrypoint or crate root.
- Keep black-box integration tests and externally observable workflow tests
  under `tests/`.
- Keep reusable documentation under `docs/`. Update `docs/contents.md` whenever
  a documentation file is added, renamed, or removed.
- Keep build and validation entrypoints in `Makefile`; prefer adding or
  extending a Make target over documenting an ad hoc command.
- Keep continuous integration workflow changes under `.github/workflows/` and
  dependency-update policy under `.github/dependabot.yml`.
- Do not commit generated build output such as `target/`, coverage artefacts,
  or local editor state.

## Updating this document

Update this document when the repository gains a new top-level directory, a new
long-lived documentation category, a new workflow file, or a changed ownership
boundary that would otherwise make the tree misleading.
