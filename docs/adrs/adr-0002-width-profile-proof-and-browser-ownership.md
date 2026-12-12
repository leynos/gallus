# ADR 0002: Width profile, proof linkage, and browser ownership

Status: Proposed. Owner acceptance required.

## Context

Roadmap task 1.1.2 delivers one Python call that checks a real page's width
against a Galen-compatible contract. The pinned `galen-core-v1` harness (ADR
0001) supplies syntax and semantic answers, but it does not measure a browser,
expose a Python API, or prove the production classifier. The admitted slice
must fit the first Python workflow without claiming height, visibility,
fractional widths, other engines, warm reuse, or parallel scheduling.

## Decision

In the context of the first Python width check, facing a Galen oracle that
accepts reversed bounds and a browser that reports fractional geometry, we
decided:

1. Admit exactly one `width` predicate per compiled contract, written as
   `width L to U px` or `width L px`, with inclusive integer bounds in
   `0..=2,147,483,647`. Reject reversed bounds, fractional bounds, comparison
   and approximate forms, `height`, `visible`, percentages, nested sections,
   multiple declarations, and empty selections before any browser starts.
2. Keep the classifier in `src/width.rs` as a pure kernel with checked
   constructors. Verify it with Verus through a generated file whose executable
   bodies are copied verbatim from production; widen the two data types' fields
   only in the generated copy so specifications can name their contents. Run
   the proof as the host-only `make verify-width` lane, outside ordinary gates.
3. Wrap agent-browser 0.45.0 as a process adapter. Each case owns one unique
   session, namespace, home directory, daemon, and browser tree; it sends one
   `batch --json --bail` request with argument vectors and fixed scripts, waits
   for the readiness marker and two stable frames, performs one read-only probe
   pass, and closes within a five-second cleanup budget. Cleanup failure
   quarantines the adapter; there are no retries, no queue, and no warm reuse.
4. Pin Chrome for Testing 159.0.8154.6 and its matching driver for both the
   Selenium reference lane and the agent-browser lane, provisioned under
   `target/` from committed SHA-256 checksums.
5. Put the Python boundary in a separate workspace extension crate under
   `python/`, built from source with a pinned maturin into a local virtual
   environment. PyO3 never enters the core library's dependency graph, and no
   Java, JSON, process handle, or browser type crosses the domain boundary.

## Consequences

- The 1.1.2 profile deliberately refuses forms Galen accepts, including
  reversed ranges and duplicate declarations; the corpus records those
  distinctions as exclusions rather than weakening the recorded answers.
- Every case pays browser startup and teardown cost. Reuse remains future work
  behind a fixture restoration contract.
- The proof establishes integer interval membership and positive violation
  distances only. It does not prove Galen, browser layout, parsing, formatting,
  subprocess behaviour, or the Python bindings; those are tested at their real
  interfaces.
- The host lanes are declared for Linux x86-64 with the pinned browser, JDK 21,
  Verus, Z3, and maturin. A changed browser or verifier release is a reviewed
  pin change.

## Alternatives rejected

- Importing agent-browser as a Rust library: the inspected revision exposes no
  public Rust library target.
- Driving Playwright directly for the first slice: it would add a second
  browser protocol before the process adapter is established.
- Rounding fractional browser widths into the integer domain: the design
  excludes them from compatibility evaluation rather than inventing a value.
- Reusing one session for several cases: it would make isolation depend on an
  unproved reset.
- A PyO3 feature on the core crate: it would put Python linking and
  extension-module flags into every ordinary Rust gate.

## References

- [Technical design](../gallus-design.md), §§3–7, 9, 11, 12
- [ADR 0001: Galen oracle harness](adr-0001-galen-oracle-harness.md)
- Roadmap task 1.1.2
- ExecPlan `docs/execplans/1-1-2-python-native-real-page-width-check.md`
