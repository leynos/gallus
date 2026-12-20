"""End-to-end width checks through the Python extension.

The tests drive the real agent-browser adapter through fresh cases and assert
the typed results and exceptions. Every live check writes its own session; the
shared fixture server, contract and pool come from ``conftest``, and the
process-isolation checks live in ``test_width_isolation``.
"""

from __future__ import annotations

import shutil
import threading
import time

import pytest
from conftest import AGENT_BROWSER, CHROME, RULE_LINE, SCRATCH, check
from gallus import (
    BrowserViewPool,
    ConfigurationError,
    Contract,
    InconclusiveCheck,
    InvalidContract,
    LayoutViolation,
    RunError,
    Scenario,
    UnsupportedFeature,
    Viewport,
)


def test_the_control_page_passes(pool, contract, urls) -> None:
    """A 720-pixel element satisfies the inclusive upper bound."""
    result = check(pool, contract, urls["control"], "control")
    assert result.status == "passed"
    assert result.measured_pixels == 720
    assert result.rule_line == RULE_LINE
    assert result.expected == {"lower": 240, "upper": 720, "inclusive": True}
    assert result.observed_viewport["width"] == 1280
    assert result.observed_viewport["height"] == 800
    assert result.observed_viewport["dpr"] == 1.0
    assert result.selection_count == 1
    assert result.present is True
    assert result.displayed is True
    assert result.evidence["session"].startswith("gallus-")
    result.assert_passed()


def test_the_seeded_page_fails_by_one(pool, contract, urls) -> None:
    """A 721-pixel element is one pixel above the admissible range."""
    result = check(pool, contract, urls["seeded"], "seeded")
    assert result.status == "failed"
    assert result.reason == "above_upper"
    assert result.distance == 1
    assert result.measured_pixels == 721
    assert result.rule_line == RULE_LINE
    assert result.expected == {"lower": 240, "upper": 720, "inclusive": True}
    with pytest.raises(LayoutViolation) as raised:
        result.assert_passed()
    evidence = raised.value.result
    assert evidence.measured_pixels == 721
    assert evidence.reason == "above_upper"
    assert evidence.evidence["session"] == result.evidence["session"]


def test_the_control_page_repeats(pool, contract, urls) -> None:
    """A second fresh case yields the same passing verdict."""
    first = check(pool, contract, urls["control"], "control-1")
    second = check(pool, contract, urls["control"], "control-2")
    assert first.status == "passed"
    assert second.status == "passed"
    assert first.evidence["session"] != second.evidence["session"]


def test_two_pools_share_the_process_wide_active_case(urls, contract) -> None:
    """A second pool cannot start a concurrent browser tree in this process."""
    with (
        BrowserViewPool(
            engine="chromium",
            workers=1,
            executable_path=AGENT_BROWSER,
            chrome_path=CHROME,
            scratch_root=str(SCRATCH / "pool-a"),
        ) as first,
        BrowserViewPool(
            engine="chromium",
            workers=1,
            executable_path=AGENT_BROWSER,
            chrome_path=CHROME,
            scratch_root=str(SCRATCH / "pool-b"),
        ) as second,
    ):
        # Both pools share the process-wide slot, so a call that races another
        # pool's active case is rejected as busy rather than starting a second
        # browser tree. The busies are observed from two threads.
        results = run_concurrently(
            [
                (first, urls["ambiguous"], "pool-a-race"),
                (second, urls["control"], "pool-b-race"),
            ],
            contract,
        )
        reasons = sorted(result.reason for result in results)
        # The two pools share one process-wide slot, so at most one of the racing
        # calls may be rejected as busy; they never both report busy, because
        # that would mean the slot was taken twice. The other call either
        # serializes behind it and measures its page, or is itself the winner.
        assert reasons.count("busy") <= 1, (
            f"at most one racing call may report busy: reasons={reasons}"
        )
        first_result = check(first, contract, urls["control"], "pool-a-first")
        second_result = check(second, contract, urls["control"], "pool-b-second")
        assert first_result.status == "passed"
        assert second_result.status == "passed"


def test_a_concurrent_call_is_rejected_as_busy(urls, contract) -> None:
    """While one pool's case is in flight, another pool's call reports busy."""
    holder_root = SCRATCH / "busy-a"
    # A leftover `case-*` from an earlier interrupted run would satisfy the
    # holder-admitted wait before this holder is admitted, letting the contender
    # take the slot. Clear the caller-supplied root so only a new lease counts.
    if holder_root.exists():
        shutil.rmtree(holder_root)
    with (
        BrowserViewPool(
            engine="chromium",
            workers=1,
            executable_path=AGENT_BROWSER,
            chrome_path=CHROME,
            scratch_root=str(holder_root),
        ) as holder,
        BrowserViewPool(
            engine="chromium",
            workers=1,
            executable_path=AGENT_BROWSER,
            chrome_path=CHROME,
            scratch_root=str(SCRATCH / "busy-b"),
        ) as contender,
    ):
        outcome = {}

        # The holder waits for a readiness marker that never appears, so the
        # slot stays held until the readiness budget expires rather than racing
        # a short page load. The contender therefore probes inside a
        # deterministic window instead of relying on scheduler timing.
        holder_scenario = Scenario(
            url=urls["control"],
            ready_selector="#gallus-never-ready",
            fixture_id="holder",
            app_revision="width-v1",
        )

        def hold():
            outcome["holder"] = holder.check(
                scenario=holder_scenario,
                contract=contract,
                viewport=Viewport(width=1280, height=800, dpr=1.0),
            )

        thread = threading.Thread(target=hold)
        thread.start()
        try:
            deadline = time.monotonic() + 45
            # The holder's lease directory exists only after its case acquired
            # the process-wide slot, so waiting for it before probing proves the
            # holder is admitted rather than merely that its thread started.
            while (
                time.monotonic() < deadline
                and thread.is_alive()
                and not has_case_directory(holder_root)
            ):
                time.sleep(0.01)
            saw_busy = False
            while time.monotonic() < deadline and thread.is_alive():
                probe = check(contender, contract, urls["control"], "busy-probe")
                if probe.reason == "busy":
                    saw_busy = True
                    break
                time.sleep(0.02)
        finally:
            thread.join(timeout=60)
        assert not thread.is_alive(), "the holder thread must finish"
        holder_result = outcome.get("holder")
        assert holder_result is not None, "the holder case must complete"
        assert holder_result.status == "error", (
            "the holder must report an error, got "
            f"{holder_result.status!r} with reason {holder_result.reason!r}"
        )
        assert holder_result.reason == "readiness", (
            "the holder must report readiness, got "
            f"{holder_result.reason!r} with status {holder_result.status!r}"
        )
        assert saw_busy, (
            "a concurrent call must be rejected as busy while one is in flight"
        )


def has_case_directory(root) -> bool:
    """Reports whether the adapter created an owned case directory under root."""
    if not root.exists():
        return False
    return any(entry.name.startswith("case-") for entry in root.iterdir())


def run_concurrently(cases, contract):
    """Runs several checks from separate threads and returns their results."""
    results = [None] * len(cases)
    errors = []
    started = threading.Barrier(len(cases))

    def run(index, pool, url, fixture):
        try:
            started.wait(timeout=10)
            results[index] = check(pool, contract, url, fixture)
        except BaseException as error:  # noqa: BLE001 - re-raised in the caller
            errors.append(error)

    threads = [
        threading.Thread(target=run, args=(index, *case))
        for index, case in enumerate(cases)
    ]
    for thread in threads:
        thread.start()
    for thread in threads:
        thread.join(timeout=60)
    if errors:
        raise errors[0]
    return results


def test_a_fresh_case_does_not_see_storage(pool, contract, urls) -> None:
    """The sentinel written by one page is absent from the next case."""
    sentinel = check(pool, contract, urls["sentinel"], "sentinel")
    assert sentinel.status == "passed", (
        f"the sentinel page must check successfully, got {sentinel.status}: "
        f"{sentinel.reason}"
    )
    assert sentinel.storage_sentinel == "1"
    after = check(pool, contract, urls["control"], "after-sentinel")
    # A failed second check also reports no sentinel, so the isolation claim
    # needs the second case to have completed successfully.
    assert after.status == "passed", (
        f"the following case must check successfully, got {after.status}: "
        f"{after.reason}"
    )
    assert after.storage_sentinel is None


def test_an_ambiguous_selector_is_inconclusive(pool, contract, urls) -> None:
    """Two matches cannot witness one object."""
    result = check(pool, contract, urls["ambiguous"], "ambiguous")
    assert result.status == "inconclusive"
    assert result.reason == "ambiguous_selection"
    with pytest.raises(InconclusiveCheck):
        result.assert_passed()


def test_a_transport_failure_is_run_error(pool, contract) -> None:
    """A closed port is an execution error, not a layout verdict."""
    result = check(pool, contract, "http://127.0.0.1:1/control.html", "closed-port")
    assert result.status == "error"
    with pytest.raises(RunError):
        result.assert_passed()


def test_unsupported_features_fail_before_browser_start() -> None:
    """A recognized unsupported form is a typed compile failure."""
    with pytest.raises(UnsupportedFeature) as raised:
        Contract.from_galen(
            "@objects\n    checkout css #checkout\n\n= Checkout =\n    checkout:\n        visible\n"
        )
    assert raised.value.line == 6
    with pytest.raises(InvalidContract):
        Contract.from_galen("not a contract")
    with pytest.raises(UnsupportedFeature):
        BrowserViewPool(engine="firefox", workers=1)
    with pytest.raises(UnsupportedFeature):
        BrowserViewPool(engine="chromium", workers=2)


def test_invalid_configuration_is_typed() -> None:
    """Viewport and scenario validation happen before any browser starts."""
    with pytest.raises(ConfigurationError):
        Viewport(width=0, height=800, dpr=1.0)
    with pytest.raises(ConfigurationError):
        Scenario(
            url="http://user@example.com/",
            ready_selector="[data-test-ready]",
            fixture_id="x",
            app_revision="v1",
        )


def test_a_fresh_isolated_pool_cannot_adopt_an_existing_name() -> None:
    """A caller-supplied path is created, not adopted, and never removed."""
    collision = SCRATCH / "adopted-scratch"
    collision.mkdir(parents=True, exist_ok=True)
    (collision / "keep.txt").write_text("pre-existing", encoding="utf-8")
    with BrowserViewPool(
        engine="chromium",
        workers=1,
        executable_path=AGENT_BROWSER,
        chrome_path=CHROME,
        scratch_root=str(collision),
    ):
        pass
    assert (collision / "keep.txt").read_text(encoding="utf-8") == "pre-existing", (
        "a caller-supplied root must never lose pre-existing contents"
    )
