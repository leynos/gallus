//! The test-only reference evaluator and its deliberately wrong mutants.
//!
//! The reference model evaluates an author's predicted structure against an
//! observation. It is scaffolding: roadmap task 1.1.2 replaces it with the
//! production evaluator. It exists here so the corpus can be checked without
//! Java, and so the exclusive-bound mutants have a precise, independently
//! stated footprint. Only integer bounds are modelled; a decimal-bound case is
//! recorded for 1.1.2 and reported as `unmodelled`.

use crate::{
    domain::{FailureReason, Observation, ValidationAnswer},
    structure::{Bound, NormalizedStructure, RangeStructure},
};

/// How inclusive bounds are treated by an evaluator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Inclusivity {
    /// Follow the recorded flags.
    AsWritten,
    /// Treat an inclusive upper bound as exclusive.
    ExclusiveUpper,
    /// Treat an inclusive lower bound as exclusive.
    ExclusiveLower,
    /// Apply both mutations.
    ExclusiveBoth,
}

/// Why the reference model cannot evaluate a structure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ModelError {
    /// The structure has a decimal bound, a page shape, or another form the
    /// integer model does not cover.
    Unmodelled,
}

/// Evaluates a predicted structure against an observation.
pub(crate) fn evaluate(
    structure: &NormalizedStructure,
    observation: &Observation,
    inclusivity: Inclusivity,
) -> Result<ValidationAnswer, ModelError> {
    if !observation.present {
        return Ok(failed(FailureReason::Absent));
    }
    if !observation.displayed {
        return Ok(failed(FailureReason::NotVisible));
    }
    match structure {
        NormalizedStructure::Visible => Ok(ValidationAnswer::Passed),
        NormalizedStructure::Width(range) | NormalizedStructure::Height(range) => {
            let area = observation.area.ok_or(ModelError::Unmodelled)?;
            let measured = match structure {
                NormalizedStructure::Width(_) => area.width,
                _ => area.height,
            };
            evaluate_range(range, measured, inclusivity)
        }
        NormalizedStructure::Page(_) => Err(ModelError::Unmodelled),
    }
}

fn failed(reason: FailureReason) -> ValidationAnswer {
    ValidationAnswer::Failed {
        reason,
        messages: Vec::new(),
    }
}

fn evaluate_range(
    range: &RangeStructure,
    measured: i64,
    inclusivity: Inclusivity,
) -> Result<ValidationAnswer, ModelError> {
    let lower_holds = match range.lower.as_ref() {
        Some(bound) => satisfies(bound, measured, is_lower_mutated(inclusivity), false)?,
        None => true,
    };
    let upper_holds = match range.upper.as_ref() {
        Some(bound) => satisfies(bound, measured, is_upper_mutated(inclusivity), true)?,
        None => true,
    };
    if lower_holds && upper_holds {
        Ok(ValidationAnswer::Passed)
    } else {
        Ok(failed(FailureReason::OutOfRange))
    }
}

const fn is_lower_mutated(inclusivity: Inclusivity) -> bool {
    matches!(
        inclusivity,
        Inclusivity::ExclusiveLower | Inclusivity::ExclusiveBoth
    )
}

const fn is_upper_mutated(inclusivity: Inclusivity) -> bool {
    matches!(
        inclusivity,
        Inclusivity::ExclusiveUpper | Inclusivity::ExclusiveBoth
    )
}

/// Tests one bound, applying a mutation only to an inclusive bound.
fn satisfies(
    bound: &Bound,
    measured: i64,
    is_mutated: bool,
    is_upper: bool,
) -> Result<bool, ModelError> {
    let value = bound.integer_value().ok_or(ModelError::Unmodelled)?;
    let inclusive = bound.inclusive && !is_mutated;
    let holds = match (is_upper, inclusive) {
        (true, true) => measured <= value,
        (true, false) => measured < value,
        (false, true) => measured >= value,
        (false, false) => measured > value,
    };
    Ok(holds)
}

/// Returns a copy of a structure with every inclusive bound of the requested
/// side made exclusive.
#[must_use]
pub(crate) fn with_exclusive_bound(
    structure: &NormalizedStructure,
    inclusivity: Inclusivity,
) -> NormalizedStructure {
    let mut copy = structure.clone();
    mutate_bounds(&mut copy, inclusivity);
    copy
}

fn mutate_bounds(structure: &mut NormalizedStructure, inclusivity: Inclusivity) {
    match structure {
        NormalizedStructure::Width(range) | NormalizedStructure::Height(range) => {
            mutate_range(range, inclusivity);
        }
        NormalizedStructure::Visible | NormalizedStructure::Page(_) => {}
    }
}

fn mutate_range(range: &mut RangeStructure, inclusivity: Inclusivity) {
    if is_lower_mutated(inclusivity)
        && let Some(bound) = range.lower.as_mut()
    {
        bound.inclusive = false;
    }
    if is_upper_mutated(inclusivity)
        && let Some(bound) = range.upper.as_mut()
    {
        bound.inclusive = false;
    }
}
