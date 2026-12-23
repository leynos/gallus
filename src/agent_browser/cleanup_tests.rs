//! Tests for verified survivor-scan deadline scheduling and close requests.

use std::time::{Duration, Instant};

use proptest::prelude::*;

use super::{super::cleanup_deadline::VerificationAllowance, CANCELLED_CLOSE_GRACE, close_request};
use crate::case::CancellationToken;

/// Returns the deadline selected for a fresh allowance schedule.
fn selected_deadline(
    now: Instant,
    deadline: Option<Instant>,
    allowance: Duration,
) -> Option<Instant> {
    VerificationAllowance::new(deadline, allowance).deadline_at(now)
}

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
        let selected = selected_deadline(now, deadline, allowance);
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

    /// Once a fresh allowance has started it is reused for the rescan exactly,
    /// even when the rescan occurs after that allowance has expired.
    #[test]
    fn a_started_fresh_allowance_is_reused_exactly(
        elapsed_ms in 0u64..86_400_000,
        allowance_ms in 0u64..86_400_000,
        delay_ms in 0u64..86_400_000,
    ) {
        let base = Instant::now();
        let now = base.checked_add(Duration::from_millis(elapsed_ms))
            .expect("a bounded elapsed duration is representable");
        let allowance = Duration::from_millis(allowance_ms);
        let mut schedule =
            VerificationAllowance::new(Some(now), allowance);
        let fresh = schedule.deadline_at(now);
        let later = now.checked_add(Duration::from_millis(delay_ms))
            .expect("a bounded delay is representable");
        let rescan = schedule.deadline_at(later);
        prop_assert_eq!(
            fresh,
            now.checked_add(allowance),
            "the first overdue scan must start the fresh allowance"
        );
        prop_assert_eq!(
            rescan,
            fresh,
            "the post-termination rescan must reuse the started allowance"
        );
    }
}

/// Deadline selection witnesses: no deadline stays unbounded, a future
/// deadline is reused unchanged, and a passed deadline starts one allowance.
#[test]
fn deadline_selection_witnesses_cover_each_case() {
    let base = Instant::now();
    let allowance = Duration::from_secs(5);
    assert_eq!(
        selected_deadline(base, None, allowance),
        None,
        "no deadline must leave the scan unbounded"
    );
    let future = base.checked_add(Duration::from_secs(10));
    assert_eq!(
        selected_deadline(base, future, allowance),
        future,
        "a future deadline must be reused unchanged"
    );
    let past = base.checked_sub(Duration::from_secs(10));
    assert_eq!(
        selected_deadline(base, past, allowance),
        base.checked_add(allowance),
        "a passed deadline must receive a fresh bounded allowance"
    );
}

/// A termination crossing the original case deadline starts one fresh
/// allowance for the rescan, and later scans never renew it.
#[test]
fn rescan_after_a_crossed_deadline_uses_one_fresh_allowance() {
    let base = Instant::now();
    let allowance = Duration::from_secs(5);
    let original = base.checked_add(Duration::from_secs(1));
    let after_termination = base.checked_add(Duration::from_secs(2));
    let much_later = base.checked_add(Duration::from_secs(30));
    let mut schedule = VerificationAllowance::new(original, allowance);
    assert_eq!(
        schedule.deadline_at(base),
        original,
        "a live original deadline must bound the initial scan"
    );
    let fresh = after_termination.and_then(|now| now.checked_add(allowance));
    assert_eq!(
        schedule.deadline_at(after_termination.expect("the crossed time must be representable")),
        fresh,
        "termination crossing the original deadline must start a fresh allowance"
    );
    assert_eq!(
        schedule.deadline_at(much_later.expect("the later time must be representable")),
        fresh,
        "an allowance that has already started must not be renewed"
    );
}

/// An already-expired original deadline starts the fresh allowance at the
/// initial scan, and the post-termination rescan reuses that exact deadline.
#[test]
fn an_expired_initial_deadline_starts_the_allowance_for_the_rescan() {
    let base = Instant::now();
    let allowance = Duration::from_secs(5);
    let original = base.checked_sub(Duration::from_secs(1));
    let after_termination = base.checked_add(Duration::from_secs(2));
    let mut schedule = VerificationAllowance::new(original, allowance);
    let fresh = base.checked_add(allowance);
    assert_eq!(
        schedule.deadline_at(base),
        fresh,
        "an expired initial deadline must start the allowance before the scan"
    );
    assert_eq!(
        schedule.deadline_at(after_termination.expect("the later time must be representable")),
        fresh,
        "the rescan must reuse the allowance started by the initial scan"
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
