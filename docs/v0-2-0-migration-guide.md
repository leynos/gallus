# Migration guide: v0.1.0 to v0.2.0

## Who should read this

Callers of `BrowserViewPool.check()` and `BrowserViewPool.close()` should read
this guide. The Python width check now cancels an in-flight native case
promptly, returns a partial report on interruption, and verifies browser
cleanup before releasing the pool's owned scratch root. Cleanup that cannot be
verified keeps process-wide browser admission withheld and prevents another
pool from starting a new case until the process ends.

## Impact at a glance

| Priority           | Area                     | What to do                                                                                               |
| ------------------ | ------------------------ | -------------------------------------------------------------------------------------------------------- |
| Required           | Interrupted `check()`    | Catch `RunCancelled` and read optional `report` with `getattr` when a session was leased.                |
| Required if called | `close()` and `__exit__` | Catch `RunError` when cleanup is unverified and treat the retained scratch root as owned for inspection. |
| Required if called | Closed pool              | Catch `RunError` raised when calling `check()` after the pool is closed.                                 |
| Review if enabled  | Process-wide admission   | Treat a busy result on another pool as potential evidence that an earlier cleanup could not be verified. |

_Table 1: Required and review migration obligations for v0.2.0._

## 1. Handle prompt cancellation in `check()`

`BrowserViewPool.check()` now raises `RunCancelled`, a `KeyboardInterrupt`
subclass, as soon as the pending interrupt is observed. It stops the readiness
wait or probe process group promptly and attaches the latest validated
`CaseResult` as `report` when a session was leased; when the interrupt arrived
before a session was leased, `report` is absent, so check it with `getattr`
rather than assuming `None`. Cleanup continues in the native supervisor after
the exception is raised; leaving the `with` block waits for it.

### Before: interrupt handling

```python
from gallus import BrowserViewPool

with BrowserViewPool(engine="chromium", workers=1) as pool:
    try:
        result = pool.check(scenario=scenario, contract=contract, viewport=viewport)
    except KeyboardInterrupt:
        # v0.1.0 waited for the native case to finish before raising.
        raise
```

### After: interrupt handling

```python
from gallus import BrowserViewPool, RunCancelled

with BrowserViewPool(engine="chromium", workers=1) as pool:
    try:
        result = pool.check(scenario=scenario, contract=contract, viewport=viewport)
    except RunCancelled as cancelled:
        # `report` is absent when the interrupt arrived before a lease.
        partial = getattr(cancelled, "report", None)
        if partial is not None:
            # Inspect the partial result while the pool scope waits for cleanup.
            print(partial.status, partial.evidence)
        raise
```

A signal handler that raises an exception other than `KeyboardInterrupt` keeps
its own exception type and message; the partial report is attached when one is
available.

## 2. Handle unverified cleanup on `close()`

`close()` and leaving the `with` block now wait for every outstanding native
supervisor to finish its verified cleanup before removing an owned scratch
root. When cleanup cannot be verified, they raise `RunError`, keep the scratch
root on disk, and repeat the error on later `close()` calls. React to that
failure by closing the pool explicitly; `Drop` waits for supervisors but leaves
an owned scratch root in place.

### Before: pool close

```python
from gallus import BrowserViewPool

with BrowserViewPool(engine="chromium", workers=1) as pool:
    result = pool.check(scenario=scenario, contract=contract, viewport=viewport)
# v0.1.0 removed the scratch root on exit without a cleanup verification step.
```

### After: pool close

```python
from gallus import BrowserViewPool, RunCancelled, RunError

pool = BrowserViewPool(engine="chromium", workers=1)
try:
    result = pool.check(scenario=scenario, contract=contract, viewport=viewport)
except RunCancelled as cancelled:
    partial = getattr(cancelled, "report", None)
    if partial is not None:
        # Handle the partial report, then always close to wait for cleanup.
        print(partial.status, partial.evidence)
finally:
    try:
        pool.close()
    except RunError as error:
        # The scratch root was retained because cleanup was not verified.
        retained_root = pool.scratch_root
        print(retained_root, error)
```

A closed pool rejects further `check()` calls with `RunError`.

## 3. Expect withheld admission after failed verification

A cleanup that fails verification withholds process-wide browser admission as
well as quarantining the owning adapter. Another pool in the same process
reports a busy result instead of starting a fresh case, because the old browser
tree may still be live. A clean survivor rescan after a close, removal or
termination failure does not withhold admission, although the failure is still
reported to the owning call and that adapter remains quarantined.

## What does not need to change

Contract compilation, scenario and viewport validation, result statuses and
exception hierarchy for layout failures remain unchanged. `RunCancelled` is
still a `KeyboardInterrupt` subclass, so existing `except KeyboardInterrupt`
handlers continue to catch it. A check on a closed pool still raises
`RunError`; it now also waits for verified cleanup before `close()` reports a
retained scratch root.

## Migration checklist

- [ ] Catch `RunCancelled` around `check()` and inspect an optional `report`
      with `getattr`.
- [ ] Handle `RunError` from `close()` and `__exit__` when cleanup is
      unverified, and do not delete a retained scratch root blindly.
- [ ] Handle `RunError` from `check()` on a closed pool.
- [ ] Review multi-pool callers for busy results after failed verification.

## Common errors and fixes

- **Error:** `RunCancelled: the width check was interrupted`
  - **Fix:** Catch `RunCancelled` (or `KeyboardInterrupt`) and inspect
    `getattr(cancelled, "report", None)`; cleanup completes in the supervisor
    and is awaited by `close()`.
- **Error:** `RunError: cannot remove the scratch root: browser cleanup was not
  verified`
  - **Fix:** Treat the scratch root reported by `pool.scratch_root` as retained
    for inspection. Do not assume another pool can start a case while admission
    is withheld.
- **Error:** `RunError: the pool is closed`
  - **Fix:** Create a new `BrowserViewPool` for further checks; a closed pool
    cannot be reused.
