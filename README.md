# Gallus

Taking the swagger out of fragile CSS

Gallus is a planned Python library for testing responsive web layouts. Declare
layout contracts, explore viewport dimensions and device pixel ratios, and
reduce failures to cases that can be replayed. A Rust core will handle the
language, case generation, and browser pool behind the Python interface.

**Status: design stage.** The repository currently contains a Rust scaffold and
the design documents. The Python API below is a proposed interface; it does not
run against the current source. No Gallus Python package is available from this
repository yet.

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

## Python library experience

This **proposed example** shows the target workflow. It assumes a local fixture
server exposes `/checkout`, an element with ID `checkout`, and a readiness
marker named `data-test-ready`. The fixture and application revision identify
the state that a replay must restore.

```python
from gallus import BrowserViewPool, Contract, Scenario, ViewportSpace

contract = Contract.from_galen(
    """@objects
    checkout css #checkout

= Checkout =
    checkout:
        visible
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
space = ViewportSpace(
    width=(320, 1920),
    height=(480, 1200),
    dpr=(1.0, 1.5, 2.0),
    breakpoints=(640, 768, 1024),
)

with BrowserViewPool(engine="chromium", workers=2) as pool:
    report = pool.verify(
        scenario=scenario, contract=contract, space=space, cases=200, seed=7
    )
    report.write("artifacts/checkout")
    report.assert_passed()
```

`ViewportSpace` treats dimensions and device pixel ratio as a domain with its
own generation and shrinking rules. The generated case budget supplements
mandatory probes around the declared breakpoints. Galen's `visible` predicate
retains its compatibility semantics; viewport containment and occlusion need
separate checks.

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

These tests verify the scaffold. The first implementation slice must provide a
real browser check through Python before the project advertises layout testing
as available.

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
- [User guide](docs/users-guide.md) – current scaffold commands and tooling.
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
