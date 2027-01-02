//! Event-field expectations for telemetry assertions in the adapter tests.
//!
//! The helpers locate a bounded tracing event by message and verify only the
//! stable structured fields the adapter promises: identity, category, phase
//! and counts.
//! Scope is local to the width-driver tests and is not a production abstraction.

use super::event_fields::field_matches;

/// A bounded event identity carried by adapter and generation fields.
#[derive(Clone, Copy)]
pub(super) struct EventIdentity {
    adapter_id: u64,
    generation: u64,
}

impl EventIdentity {
    pub(super) const fn new(adapter_id: u64, generation: u64) -> Self {
        Self {
            adapter_id,
            generation,
        }
    }

    /// Verifies the identity fields are present in a trace line.
    fn matches(&self, line: &str) -> bool {
        field_matches(line, &format!("adapter_id={}", self.adapter_id))
            && field_matches(line, &format!("generation={}", self.generation))
    }
}

/// A telemetry event expectation: message, optional category, phase and
/// identity.
pub(super) struct EventExpectation<'a> {
    message: &'a str,
    category: Option<&'a str>,
    phase: Option<&'a str>,
    identity: Option<EventIdentity>,
    survivors: Option<u32>,
}

impl<'a> EventExpectation<'a> {
    pub(super) fn new(message: &'a str) -> Self {
        Self {
            message,
            category: None,
            phase: None,
            identity: None,
            survivors: None,
        }
    }

    pub(super) const fn with_category(mut self, category: &'a str) -> Self {
        self.category = Some(category);
        self
    }

    pub(super) const fn with_phase(mut self, phase: &'a str) -> Self {
        self.phase = Some(phase);
        self
    }

    pub(super) const fn with_identity(mut self, identity: EventIdentity) -> Self {
        self.identity = Some(identity);
        self
    }

    pub(super) const fn with_survivors(mut self, survivors: u32) -> Self {
        self.survivors = Some(survivors);
        self
    }

    /// Verifies a line contains every requested field.
    fn matches_line(&self, line: &str) -> Result<(), String> {
        if let Some(category) = self.category {
            require_field(line, &format!("category=\"{category}\""))?;
        }
        if let Some(phase) = self.phase {
            require_field(line, &format!("phase=\"{phase}\""))?;
        }
        if let Some(identity) = self.identity
            && !identity.matches(line)
        {
            return Err(format!(
                "event record is missing adapter_id={} or generation={}: {line}",
                identity.adapter_id, identity.generation
            ));
        }
        if let Some(survivors) = self.survivors {
            require_field(line, &format!("survivors={survivors}"))?;
        }
        Ok(())
    }

    /// Finds the expected message line and verifies its fields.
    pub(super) fn validate(&self, lines: &[&str]) -> Result<(), String> {
        let line = find_event(lines, self.message)?;
        self.matches_line(line)
    }
}

/// Locates the trace line with the expected message.
pub(super) fn find_event<'a>(lines: &'a [&'a str], message: &str) -> Result<&'a str, String> {
    lines
        .iter()
        .copied()
        .find(|line| line.contains(message))
        .ok_or_else(|| format!("an event containing {message:?} must be emitted"))
}

/// Fails when the line lacks the required field.
fn require_field(line: &str, field: &str) -> Result<(), String> {
    if field_matches(line, field) {
        Ok(())
    } else {
        Err(format!("event record is missing {field}: {line}"))
    }
}

/// Verifies the pending-expiry event carries its elapsed interval and identity.
pub(super) fn validate_pending_event(
    lines: &[&str],
    adapter_id: u64,
    generation: u64,
    expected_elapsed_ms: u64,
) -> Result<(), String> {
    let line = find_event(
        lines,
        "browser case wait expired while cleanup remained pending",
    )?;
    require_field(line, "category=\"cleanup_pending\"")?;
    require_field(line, &format!("elapsed_ms={expected_elapsed_ms}"))?;
    let identity = EventIdentity::new(adapter_id, generation);
    if identity.matches(line) {
        Ok(())
    } else {
        Err(format!(
            "pending expiry event is missing its identity: {line}"
        ))
    }
}

/// Verifies both cancellation events carry the stage context and identity.
pub(super) fn validate_stage_cancellation_events(
    lines: &[&str],
    adapter_id: u64,
    generation: u64,
) -> Result<(), String> {
    let identity = EventIdentity::new(adapter_id, generation);
    EventExpectation::new("browser case cancellation requested")
        .with_category("cancelled")
        .with_identity(identity)
        .validate(lines)?;
    EventExpectation::new("browser batch observed cancellation before start")
        .with_category("cancelled")
        .with_phase("probe")
        .with_identity(identity)
        .validate(lines)
}

/// Verifies the bounded spawn-failure error carries its category and identity.
pub(super) fn validate_spawn_failure_event(lines: &[&str]) -> Result<(), String> {
    EventExpectation::new("cannot start the case supervisor")
        .with_category("spawn")
        .with_identity(EventIdentity::new(7, 0))
        .validate(lines)
}

#[cfg(test)]
mod tests {
    //! Negative checks that stage-cancellation expectations reject a missing or
    //! incorrect phase while accepting the bounded probe phase.

    use super::{EventExpectation, EventIdentity, validate_stage_cancellation_events};

    /// Builds the two trace lines expected for one cancelled probe stage.
    fn stage_lines(second_phase: Option<&str>) -> Vec<String> {
        let requested = String::from(
            "adapter_id=7 generation=3 category=\"cancelled\" browser case cancellation requested",
        );
        let observed = second_phase.map_or_else(
            || {
                String::from(
                    "adapter_id=7 generation=3 category=\"cancelled\" browser batch observed \
                     cancellation before start",
                )
            },
            |phase| {
                format!(
                    "adapter_id=7 generation=3 phase=\"{phase}\" category=\"cancelled\" browser \
                     batch observed cancellation before start"
                )
            },
        );
        vec![requested, observed]
    }

    /// Validates the formatted lines for the given observed phase.
    fn validate_phase(second_phase: Option<&str>) -> Result<(), String> {
        let lines = stage_lines(second_phase);
        let borrowed: Vec<&str> = lines.iter().map(String::as_str).collect();
        validate_stage_cancellation_events(&borrowed, 7, 3)
    }

    #[test]
    fn a_probe_stage_cancellation_requires_its_phase() {
        assert!(
            validate_phase(Some("probe")).is_ok(),
            "the expected probe cancellation must validate"
        );
        assert!(
            validate_phase(None).is_err(),
            "a missing phase must be rejected"
        );
        assert!(
            validate_phase(Some("setup")).is_err(),
            "a different phase must be rejected"
        );
        let identity = EventIdentity::new(7, 3);
        let line = stage_lines(Some("probe")).remove(1);
        assert!(
            EventExpectation::new("browser batch observed cancellation before start")
                .with_phase("probe")
                .with_identity(identity)
                .validate(&[line.as_str()])
                .is_ok(),
            "the probe phase must match the complete field value"
        );
    }
}
