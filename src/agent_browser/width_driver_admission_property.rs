//! Property tests for supervisor admission and slot ownership transitions.
//!
//! Arbitrary event sequences drive real supervised cases through a scripted
//! runner and process table, checking that admission is withheld only for
//! unverified cleanup, failed verification always quarantines the owning slot,
//! other adapters see `Busy` while admission is withheld, and a quarantined
//! slot never reports as available.

use std::{
    sync::{Arc, mpsc},
    time::Duration,
};

use proptest::{prelude::*, test_runner::TestCaseError};
use tempfile::TempDir;

use super::{
    cancel_support::{gated_adapter, measure_on, owned_request, short_config},
    fake::{FakeRunner, Mode},
    support::{CloseGate, GateRelease, ScriptedRunner, ScriptedTable, TableScript},
};
use crate::{
    agent_browser::{
        AgentBrowserAdapter,
        CaseRun,
        DrainGuard,
        Support,
        admission::{Admission, SharedAdmission},
        fs::SystemDirectoryOps,
        ownership::{OwnershipScan, ProcessTable},
        process::ProcessRunner,
        render_case_result,
        trace::SystemClock,
    },
    case::{CancellationToken, CaseResult, CaseStatus},
};

/// The adapter pair and scripted seams shared by one property sequence.
struct Harness {
    _drain: DrainGuard,
    _root: TempDir,
    admission: Arc<SharedAdmission>,
    runner: Arc<ScriptedRunner>,
    table: Arc<ScriptedTable>,
    adapter: AgentBrowserAdapter,
    contender: AgentBrowserAdapter,
}

impl Harness {
    fn new() -> Self {
        let root = TempDir::new().expect("the scratch root should exist");
        let runner = ScriptedRunner::new();
        let table = ScriptedTable::new();
        let admission = Arc::new(SharedAdmission::default());
        let adapter = AgentBrowserAdapter::with_support(
            short_config(&root),
            Support {
                runner: Arc::clone(&runner) as Arc<dyn ProcessRunner>,
                processes: Arc::clone(&table) as Arc<dyn ProcessTable>,
                directories: Arc::new(SystemDirectoryOps),
                clock: Arc::new(SystemClock),
                admission: Arc::clone(&admission) as Arc<dyn Admission>,
            },
        );
        let contender_runner = FakeRunner::new(Mode::WellFormed(super::well_formed()));
        let contender = gated_adapter(
            contender_runner as Arc<dyn ProcessRunner>,
            Arc::clone(&admission) as Arc<dyn Admission>,
            short_config(&root),
        );
        let drain = adapter.drain_guard();
        Self {
            _drain: drain,
            _root: root,
            admission,
            runner,
            table,
            adapter,
            contender,
        }
    }

    fn install_normal(&self, script: TableScript) {
        self.runner.install_close_gate(None);
        self.table.install(script);
    }
}

/// The ownership state expected after the events applied so far.
#[derive(Debug, Clone, Copy, Default)]
struct Model {
    quarantined: bool,
    withheld: bool,
}

#[derive(Clone, Copy, Debug)]
enum Event {
    CancelBeforeLease,
    DeadlineExpiry,
    CleanupVerified,
    CleanupFailed,
    TerminationErrorCleanRescan,
    Drain,
}

fn event_strategy() -> impl Strategy<Value = Event> {
    prop_oneof![
        Just(Event::CancelBeforeLease),
        Just(Event::DeadlineExpiry),
        Just(Event::CleanupVerified),
        Just(Event::CleanupFailed),
        Just(Event::TerminationErrorCleanRescan),
        Just(Event::Drain),
    ]
}

fn owned_scan() -> OwnershipScan {
    OwnershipScan {
        owned: vec![42],
        unverified: Vec::new(),
    }
}

fn assert_cleanup_failure(result: &CaseResult, detail: &str) -> Result<(), TestCaseError> {
    prop_assert_eq!(
        result.reason().name(),
        "cleanup",
        "the case must report a cleanup failure: {:?}",
        result
    );
    prop_assert!(
        result
            .reason()
            .detail()
            .is_some_and(|text| text.contains(detail)),
        "the cleanup failure must contain {}: {:?}",
        detail,
        result
    );
    Ok(())
}

fn apply_deadline_expiry(harness: &Harness) -> Result<(), TestCaseError> {
    let (reached_tx, reached_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    harness.runner.install_close_gate(Some(CloseGate {
        reached: reached_tx,
        release: release_rx,
    }));
    harness.table.install(TableScript::default());
    let run = CaseRun::start(
        harness.adapter.clone(),
        owned_request(),
        CancellationToken::new(),
    );
    reached_rx
        .recv_timeout(Duration::from_secs(5))
        .map_err(|error| TestCaseError::fail(format!("the close gate must be reached: {error}")))?;
    let mut release = GateRelease::new(release_tx);
    let waited = run.wait_until(Duration::ZERO);
    prop_assert!(
        waited.expired_after().is_some(),
        "a zero caller budget must expire while cleanup is gated"
    );
    prop_assert!(
        harness.admission.try_acquire().is_none(),
        "pending cleanup must retain process-wide admission"
    );
    let contender = measure_on(&harness.contender);
    prop_assert_eq!(
        contender.reason().name(),
        "busy",
        "another adapter must be busy while the gated case holds admission"
    );
    release.send();
    let finished = render_case_result(&run, &run.wait_completed());
    prop_assert_eq!(
        finished.status(),
        CaseStatus::Passed,
        "verified cleanup after the gated close must pass: {:?}",
        finished
    );
    Ok(())
}

fn apply_event(harness: &Harness, model: &mut Model, event: Event) -> Result<(), TestCaseError> {
    match event {
        Event::CancelBeforeLease => {
            let token = CancellationToken::new();
            token.cancel();
            let run = CaseRun::start(harness.adapter.clone(), owned_request(), token);
            let result = render_case_result(&run, &run.wait_completed());
            prop_assert_eq!(
                result.reason().name(),
                "cancelled",
                "pre-lease cancellation must not invent a session: {:?}",
                result
            );
            Ok(())
        }
        Event::Drain => {
            harness.adapter.drain();
            Ok(())
        }
        _ if model.quarantined || model.withheld => {
            let result = measure_on(&harness.adapter);
            let expected = if model.quarantined {
                "quarantined"
            } else {
                "busy"
            };
            prop_assert_eq!(
                result.reason().name(),
                expected,
                "a blocked event must keep ownership unavailable: {:?}",
                result
            );
            Ok(())
        }
        Event::DeadlineExpiry => apply_deadline_expiry(harness),
        Event::CleanupVerified => {
            harness.install_normal(TableScript::default());
            let result = measure_on(&harness.adapter);
            prop_assert_eq!(
                result.status(),
                CaseStatus::Passed,
                "a clean case must pass: {:?}",
                result
            );
            Ok(())
        }
        Event::CleanupFailed => {
            let script = TableScript::new(vec![Ok(owned_scan()), Ok(owned_scan())], false);
            harness.install_normal(script);
            let result = measure_on(&harness.adapter);
            assert_cleanup_failure(&result, "survived close")?;
            model.quarantined = true;
            model.withheld = true;
            Ok(())
        }
        Event::TerminationErrorCleanRescan => {
            let script =
                TableScript::new(vec![Ok(owned_scan()), Ok(OwnershipScan::default())], true);
            harness.install_normal(script);
            let result = measure_on(&harness.adapter);
            assert_cleanup_failure(&result, "cannot terminate owned processes")?;
            model.quarantined = true;
            Ok(())
        }
    }
}

fn assert_invariants(harness: &Harness, model: Model) -> Result<(), TestCaseError> {
    if model.withheld {
        prop_assert!(
            harness.admission.try_acquire().is_none(),
            "admission must remain withheld after unverified cleanup"
        );
        let contender = measure_on(&harness.contender);
        prop_assert_eq!(
            contender.reason().name(),
            "busy",
            "another adapter must report busy while admission is withheld: {:?}",
            contender
        );
    } else {
        let guard = harness.admission.try_acquire();
        prop_assert!(
            guard.is_some(),
            "admission must be released when cleanup is verified"
        );
    }
    if model.quarantined {
        let owning = measure_on(&harness.adapter);
        prop_assert_eq!(
            owning.reason().name(),
            "quarantined",
            "a quarantined slot must never report as available: {:?}",
            owning
        );
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    /// Across arbitrary event orderings the supervisor admission and slot
    /// invariants continue to hold after every event.
    #[test]
    fn supervisor_admission_and_slot_invariants_hold_across_event_sequences(
        events in prop::collection::vec(event_strategy(), 0..10),
    ) {
        let harness = Harness::new();
        let mut model = Model::default();
        assert_invariants(&harness, model)?;
        for event in events {
            apply_event(&harness, &mut model, event)?;
            assert_invariants(&harness, model)?;
        }
    }
}
