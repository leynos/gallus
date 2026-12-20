# Gallus

Taking the swagger out of fragile CSS

Gallus is a Python library for testing responsive web layouts. Declare layout
contracts, explore viewport dimensions and device pixel ratios, and reduce
failures to cases that can be replayed. A Rust core handles compilation,
measurement classification, and browser ownership behind the Python interface.

**Status: first width slice implemented.** The Rust core compiles one
Galen-compatible width contract, measures a fresh Chromium page, and exposes
the result through a Python extension built from source. The supported subset
is one CSS-id object, one section, and one inclusive integer `width` range. The
wider Python API below remains proposed; see the
[user guide](docs/users-guide.md) for the delivered workflow and its limits.

______________________________________________________________________

## Why Gallus?

A layout can survive the usual desktop and mobile sizes, then fall apart a few
pixels between them. Gallus will turn those assumptions into explicit checks:

- Describe relationships such as an element's width or position in a contract.
- Explore a viewport space, including declared breakpoint boundaries.
- Keep the failing predicate fixed while shrinking a counterexample.
- Save the case, measurements, and environment needed to replay the failure.

The [technical design](docs/gallus-design.md) defines the limits of those
guarantees. A passing run covers the cases it checked; it cannot prove that
every possible layout works.

______________________________________________________________________

## First delivered slice

The implemented workflow checks one page at one viewport:

```python
from gallus import BrowserViewPool, Contract, Scenario, Viewport

contract = Contract.from_galen(
    """@objects
    checkout css #checkout

= Checkout =
    checkout:
        width 240 to 720 px
""",
    profile="galen-core-v1",
)
scenario = Scenario(
    url="http://127.0.0.1:8000/checkout",
    ready_selector="[data-test-ready]",
    fixture_id="checkout-empty-v1",
    app_revision="demo-v1",
)

with BrowserViewPool(engine="chromium", workers=1) as pool:
    result = pool.check(
        scenario=scenario,
        contract=contract,
        viewport=Viewport(width=1280, height=800, dpr=1.0),
    )
    result.assert_passed()
```

The profile rejects `visible`, `height`, fractional and comparison ranges,
nested and multiple declarations, reversed bounds and overflow before any
browser starts. `ViewportSpace`, `pool.verify`, shrinking, replay, warm reuse,
and other engines are planned later slices; they are not in this build. The
[user guide](docs/users-guide.md) covers prerequisites, the source build, the
typed exceptions, and the development lanes.

______________________________________________________________________

## Quick start for contributors

Clone the scaffold and inspect its supported commands:

```bash
git clone https://github.com/leynos/gallus.git
cd gallus
make help
```

The output lists the build, test, and documentation targets. Follow the
[developer guide](docs/developers-guide.md) to install the prerequisites for
the pinned Rust toolchain, then check the environment and run the scaffold
tests:

```bash
make check-build-tools
make test
```

These tests verify the Rust core and harness without requiring Java, a browser,
or Python. Build the local Python extension with `make width-extension` and run
its live checks with `make width-python`.

______________________________________________________________________

## Planned capabilities

- **Galen compatibility:** a versioned subset, with Galen as both syntax and
  semantic oracle for the intermediate representation and its evaluation.
- **Viewport strategies:** reusable spaces with breakpoint probes, reproducible
  generation, and counterexample shrinking.
- **Browser pooling:** exclusive leases, explicit fixture restoration, and
  bounded concurrency through an `agent-browser` adapter.
- **Failure evidence:** structured results and uncached replay, with explicit
  outcomes for unsupported checks and unstable pages.
- **Incremental delivery:** vertical slices that join the Python interface,
  parser, browser measurements, and result reporting for a usable outcome.

The [roadmap](docs/roadmap.md) sets the acceptance criteria. Performance claims
will require measurements; a Rust wrapper alone is not a benchmark.

______________________________________________________________________

## Learn more

- [Terms of reference](docs/terms-of-reference.md) – problem, scope, users, and
  success criteria.
- [Context](docs/context.md) – shared vocabulary and domain boundaries.
- [Technical design](docs/gallus-design.md) – Python contracts, grammar,
  intermediate representation, oracle, pool, and failure semantics.
- [GIST roadmap](docs/roadmap.md) – goals, ideas, steps, and tasks arranged as
  vertical slices.
- [User guide](docs/users-guide.md) – the Python width workflow, admitted Galen
  subset, results and failure interpretation.
- [Developer guide](docs/developers-guide.md) – contributor workflow and gates.
- [Documentation contents](docs/contents.md) – the complete documentation index.

______________________________________________________________________

## Licence

ISC – see [LICENSE](LICENSE).

______________________________________________________________________

## Contributing

Contributions are welcome. Start with the [roadmap](docs/roadmap.md), read the
[contributor instructions](AGENTS.md), and keep each change tied to a
verifiable user outcome. Small reproducible layout failures make useful test
cases.
