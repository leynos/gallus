//! Tests for verified survivor-scan deadline selection and close requests.

use std::time::{Duration, Instant};

use proptest::prelude::*;

use super::{CANCELLED_CLOSE_GRACE, close_request, select_verification_deadline};
use crate::case::CancellationToken;

proptest! {
    /// Verified survivor inspection always receives a bounded deadline when
    /// the case has a deadline: it uses that deadline while it is in the
    /// future, and a fresh bounded allowance once the deadline has passed.
    #[test]
    fn verified_inspection_uses_the_case_deadline_until_it_passes(
        elapsed_ms in 0u64..86_400_000,
        budget_ms in 0u64..86_400_000,
        allowance_ms in 0u64..86_400_000,
    ) {
        let base = Instant::now();
        let now = base.checked_add(Duration::from_millis(elapsed_ms))
            .expect("a bounded elapsed duration is representable");
        let deadline = base.checked_add(Duration::from_millis(budget_ms));
        let allowance = Duration::from_millis(allowance_ms);
        let selected = select_verification_deadline(now, deadline, allowance);
        match deadline {
            None => prop_assert!(
                selected.is_none(),
                "without a case deadline the scan stays unbounded, got {selected:?}"
            ),
            Some(limit) if now < limit => prop_assert_eq!(
                selected,
                Some(limit),
                "a future case deadline bounds the scan exactly"
            ),
            Some(_) => {
                let fresh = now.checked_add(allowance);
                prop_assert_eq!(
                    selected,
                    fresh,
                    "a passed case deadline gives the scan one fresh bounded allowance"
                );
                prop_assert!(
                    selected.is_some(),
                    "the fresh allowance must still bound the scan"
                );
            }
        }
    }
}

/// The fresh allowance is finite and does not extend a future deadline:
/// witnesses for the three selection cases.
#[test]
fn deadline_selection_witnesses_cover_each_case() {
    let base = Instant::now();
    let allowance = Duration::from_secs(5);
    assert_eq!(
        select_verification_deadline(base, None, allowance),
        None,
        "no deadline must leave the scan unbounded"
    );
    let future = base.checked_add(Duration::from_secs(10));
    assert_eq!(
        select_verification_deadline(base, future, allowance),
        future,
        "a future deadline must be reused unchanged"
    );
    let past = base.checked_sub(Duration::from_secs(10));
    assert_eq!(
        select_verification_deadline(base, past, allowance),
        base.checked_add(allowance),
        "a passed deadline must receive a fresh bounded allowance"
    );
}

/// The close request observes cancellation once: an active token keeps the
/// remaining budget and is forwarded, while an already-cancelled token caps
/// the close and receives no token.
#[test]
fn close_request_uses_one_cancellation_observation_for_budget_and_token() {
    let remaining = Duration::from_secs(30);
    let active = CancellationToken::new();
    let active_request = close_request(remaining, Some(&active));
    assert_eq!(
        active_request.budget, remaining,
        "an active cancellation must keep the remaining close budget"
    );
    assert!(
        active_request.cancellation.is_some(),
        "an active cancellation token must still stop a later close promptly"
    );
    assert!(
        !active_request.is_cancellation_capped,
        "a close with an active token must not be treated as cancellation-capped"
    );
    active.cancel();
    let cancelled_request = close_request(remaining, Some(&active));
    assert_eq!(
        cancelled_request.budget,
        remaining.min(CANCELLED_CLOSE_GRACE),
        "an already-cancelled cleanup must cap the close grace"
    );
    assert!(
        cancelled_request.cancellation.is_none(),
        "an already-cancelled cleanup must not forward that token to close"
    );
    assert!(
        cancelled_request.is_cancellation_capped,
        "an already-cancelled close must record that its deadline is capped"
    );
}
