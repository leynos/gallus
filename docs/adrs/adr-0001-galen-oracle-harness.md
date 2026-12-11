# Architectural decision record (ADR) 0001: Galen oracle harness

## Status

Proposed.

## Date

2026-12-09.

## Context and problem statement

Gallus promises that a declared subset of Galen's specification language means
the same thing as in Galen. That needs a reference implementation, a way to ask
it questions, and a record of its answers; the design named only a commit, and
the repository began with a scaffold.

These choices are hard to reverse once later tasks build on the corpus: they
fix the oracle's identity, runtime, recorded-answer shape, and the boundary
between ordinary checks and the development-only live tier.

## Decision drivers

- Roadmap 1.1.1 needs a pinned oracle and a seed corpus for absolute dimensions
  and `visible`.
- Roadmap 1.3.1 requires ordinary checks to pass without Java.
- A deliberately wrong evaluator must be exposed at inclusive boundaries.
- Oracle disagreements, harness failures, and ordinary rejections must never
  be confused.
- The corpus must state provenance and licence for every case.
- The repository is unreleased and has no external consumers, so no
  compatibility machinery is warranted.

## Requirements

### Functional requirements

- Ask the pinned Galen build syntax questions and validation questions with
  controlled page observations.
- Replay committed answers without Java.
- Re-ask every question live and report drift.
- Expose an exclusive-upper-bound evaluator at the 720-pixel witness.
- Keep quirk cases separate from the compatibility claim.

### Technical requirements

- Pin the oracle by commit and executable artefact, with every resolved jar
  verified.
- Record the enforced runtime and configuration, and the informational full
  runtime.
- Keep all Java and Maven use outside `src/` and outside ordinary gates.
- Fail closed: a missing runtime, timeout, crash, or malformed response is a
  harness failure, never an answer.

## Options considered

### Option A: Java owns the live tier and Rust replays data only

A Java runner would emit data for a thin Rust replay, removing the subprocess
adapter, but harness failures become Maven exit codes and Rust cannot query the
oracle on demand.

### Option B: Build Galen from source at the pinned commit

This reproduces the source pin, but drags in a Node.js 6 download and
decade-old build plugins to reproduce a jar that Maven Central publishes with a
checksum.

### Option C: A subprocess adapter with recorded and live tiers

Rust launches a short-lived Java child, passes a JSON Lines protocol, and
classifies the result. The same comparison core serves a recorded adapter in
ordinary gates and the live adapter in `make oracle-verify`. Chosen.

### Option D: Use Galen's command-line distribution

It has no seam for supplying observations without a browser.

| Topic                    | Option A    | Option B    | Option C         | Option D |
| ------------------------ | ----------- | ----------- | ---------------- | -------- |
| Typed harness failures   | Maven exits | Maven exits | Yes              | No       |
| On-demand oracle queries | No          | Possible    | Yes              | No       |
| Reproducible build cost  | Low         | High        | Low              | Low      |
| Observation seam         | Data only   | Java        | Java page double | None     |

_Table 1: Comparison of oracle harness options._

## Decision outcome / proposed direction

1. **Pin.** The source pin is `6c7dc1f11d097e6aa49c45d6a77ee688741657a4`; its
   executable form is `com.galenframework:galen-core:2.4.4` from Maven Central.
   The commit is one step after tag `galen-2.4.4`, and only `pom.xml` version
   fields differ. Both identities are recorded.
2. **Runtime.** OpenJDK feature release 21 is enforced. The full Java version
   and vendor are recorded as information only, so a patch or vendor update
   does not break verification. The adapter compiles with `--release 17`. JDK
   27 is the first contingency; a Java 8 container is the documented fallback.
3. **Two tiers.** The recorded tier replays committed answers in ordinary
   gates without Java. The live tier runs only through `make oracle-verify` and
   `make oracle-record`, as separate entry points, so verification never writes.
4. **Outcome classification.** `SyntaxException` is the only rejection; any
   other exception is `oracle_exception`, an unsupported page-double operation
   is `unsupported_operation`, and a malformed response line is
   `protocol_violation`. Launch failures are `oracle_unavailable`,
   `oracle_timeout`, `oracle_crash`, or `pin_mismatch`. Harness failures are
   inconclusive and excluded from agreement counts.
5. **Corpus format.** `gallus.oracle-corpus/1` records hand-authored cases and
   recorder-written expected files. Every case states an origin and licence; a
   `core` case carries a pre-oracle prediction, a `quirk` none. Each expected
   record binds the digest of its whole query, observation included.
6. **Integrity.** Every launch verifies the jar set against
   `tools/galen-oracle/SHA256SUMS` in both directions, then checks class-path,
   adapter-source, and checksum-list digests against the manifest. The
   Java-free tier recomputes the latter two while loading the corpus. The
   echoed protocol, versions, properties, locale, time zone, encoding, and
   section filter must match.
7. **Isolation.** The child runs in a fresh directory with a cleared
   environment, an empty `user.home`, and explicit properties. The adapter also
   sets enforced properties after configuration load, because an ambient
   `galen.config` changes answers.
8. **No hosted live job.** Hosted CI provisions no JDK, so the seal is the
   non-Java protection against staleness. A hosted live job should be added
   before roadmap 1.3.2 publishes a live conformance matrix.

## Goals and non-goals

- Goals:
  - A pinned, verifiable oracle with a sealed, attributed corpus.
  - Negative controls that expose plausible wrong evaluators.
- Non-goals:
  - A Galen parser, typed IR, production evaluator, Python package, or browser
    adapter. These belong to roadmap 1.1.2 and later.
  - Deciding what the `galen-core-v1` profile admits.
  - Held-out cases, grammar-generated sources, and real HTML fixtures.
  - Any Verus or Kani proof for a test-only model.

## Known risks and limitations

- Galen 2.4.4 brings old dependencies such as Selenium 3.14.0 and Jackson
  2.9.7. They run only on a developer machine, on repository-controlled input,
  with no run-time network use, and stay in `target/`.
- Maven plugins are pinned by version, not digest. Maven 3.9's trusted
  checksums can cover plugins but need a local-repository summary file. The
  project pins plugin versions, verifies the run-time class path in Rust, and
  accepts the residual build-time risk for a developer-only tool.
- A determined hand edit of both an expected file and the seal is caught only
  by the live tier, which no hosted job runs.
- The corpus encodes Galen's parsing quirks. Every case is therefore
  classified `core` or `quirk`; quirks are excluded from agreement counts and
  reported separately.

## Outstanding decisions

- The owner has not yet accepted this record; its status stays `Proposed`.
- A hosted live-oracle job remains a follow-up before roadmap 1.3.2.

## Architectural rationale

The harness is one integration-test binary organized as ports and adapters. The
pure domain has no file, process, or clock access; the oracle port has recorded
and Java adapters; the candidate port has prediction-backed candidates. This
keeps policy separate from adapters and makes fallibility explicit, adding no
public Rust interface or library code. A second consumer triggers the
`AGENTS.md` abstraction policy rather than copying.

## References

- [Technical design](../gallus-design.md) §§4–7 and §12.1.
- [GIST roadmap](../roadmap.md) task 1.1.1.
- [Domain context](../context.md) §5 and §8.
- [Developers' guide](../developers-guide.md), "Galen oracle harness".
- [Corpus provenance](../../tests/conformance/corpus/galen-core-v1/PROVENANCE.md).
