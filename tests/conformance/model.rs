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

#[cfg(test)]
mod tests {
    //! Witness and availability tests for the reference evaluator.

    use proptest::prelude::*;
    use rstest::rstest;

    use super::{Inclusivity, ModelError, evaluate};
    use crate::{
        domain::{Area, FailureReason, Observation, ValidationAnswer},
        structure::{Axis, Bound, NormalizedStructure, RangeForm, RangeStructure, Unit},
        test_support::required,
    };

    fn between(lower: i64, upper: i64) -> NormalizedStructure {
        NormalizedStructure::Width(RangeStructure {
            form: RangeForm::Between,
            unit: Unit::CssPx,
            lower: Some(Bound::new(lower.to_string(), 0, true)),
            upper: Some(Bound::new(upper.to_string(), 0, true)),
        })
    }

    fn at_width(width: i64) -> Observation {
        Observation::displayed(Area {
            left: 0,
            top: 0,
            width,
            height: 100,
        })
    }

    fn is_pass(answer: &ValidationAnswer) -> bool { matches!(answer, ValidationAnswer::Passed) }

    fn passes(
        structure: &NormalizedStructure,
        width: i64,
        inclusivity: Inclusivity,
    ) -> Result<bool, ModelError> {
        evaluate(structure, &at_width(width), inclusivity).map(|answer| is_pass(&answer))
    }

    fn check_pair(lower: i64, upper: i64) {
        let structure = between(lower, upper);
        let observed = [
            required(passes(&structure, lower - 1, Inclusivity::AsWritten)),
            required(passes(&structure, lower, Inclusivity::AsWritten)),
            required(passes(&structure, upper, Inclusivity::AsWritten)),
            required(passes(&structure, upper + 1, Inclusivity::AsWritten)),
        ];
        assert_eq!(
            observed,
            [false, true, true, false],
            "lower={lower}, upper={upper}: expected fail, pass, pass, fail"
        );
        assert_exclusive_upper_footprint(&structure, lower, upper);
        assert_exclusive_lower_footprint(&structure, lower, upper);
        if lower == upper {
            assert_mutants_coincide(&structure, lower);
        }
    }

    #[test]
    fn enumeration_matches_the_witness_lemma() {
        for lower in -3_i64..=12 {
            for upper in lower..=12 {
                check_pair(lower, upper);
            }
        }
    }

    fn assert_exclusive_upper_footprint(structure: &NormalizedStructure, lower: i64, upper: i64) {
        for witness in [lower - 1, lower, upper, upper + 1] {
            let reference = required(passes(structure, witness, Inclusivity::AsWritten));
            let mutant = required(passes(structure, witness, Inclusivity::ExclusiveUpper));
            let expected_difference = witness == upper;
            assert_eq!(
                reference != mutant,
                expected_difference,
                "exclusive-upper mutant at width {witness}: lower={lower}, upper={upper}"
            );
        }
    }

    fn assert_exclusive_lower_footprint(structure: &NormalizedStructure, lower: i64, upper: i64) {
        for witness in [lower - 1, lower, upper, upper + 1] {
            let reference = required(passes(structure, witness, Inclusivity::AsWritten));
            let mutant = required(passes(structure, witness, Inclusivity::ExclusiveLower));
            assert_eq!(
                reference != mutant,
                witness == lower,
                "exclusive-lower mutant at width {witness}: lower={lower}, upper={upper}"
            );
        }
    }

    fn assert_mutants_coincide(structure: &NormalizedStructure, point: i64) {
        for witness in [point - 1, point, point + 1] {
            let upper = required(evaluate(
                structure,
                &at_width(witness),
                Inclusivity::ExclusiveUpper,
            ));
            let lower = required(evaluate(
                structure,
                &at_width(witness),
                Inclusivity::ExclusiveLower,
            ));
            assert_eq!(
                upper, lower,
                "mutants should coincide when lower equals upper at width {witness}"
            );
        }
    }

    proptest! {
        #[test]
        fn generated_ranges_obey_the_witness_lemma(lower in any::<i32>(), span in 0_i32..=i32::MAX) {
            let lower_i64 = i64::from(lower);
            let upper = lower_i64 + i64::from(span);
            let structure = between(lower_i64, upper);
            let pattern: Vec<bool> = [lower_i64 - 1, lower_i64, upper, upper + 1]
                .iter()
                .map(|width| passes(&structure, *width, Inclusivity::AsWritten).unwrap_or(false))
                .collect();
            prop_assert_eq!(pattern, vec![false, true, true, false], "the witness pattern should be fail, pass, pass, fail");
            for witness in [lower_i64 - 1, lower_i64, upper, upper + 1] {
                let reference = passes(&structure, witness, Inclusivity::AsWritten).unwrap_or(false);
                let mutant = passes(&structure, witness, Inclusivity::ExclusiveUpper).unwrap_or(true);
                prop_assert_eq!(reference != mutant, witness == upper, "the exclusive-upper footprint should be exact");
            }
        }
    }

    #[rstest]
    #[case::absent(Observation::absent(), FailureReason::Absent)]
    #[case::hidden(
        Observation::hidden(Area { left: 0, top: 0, width: 300, height: 100 }),
        FailureReason::NotVisible
    )]
    fn availability_precedes_measurement(
        #[case] observation: Observation,
        #[case] reason: FailureReason,
    ) {
        let answer = required(evaluate(
            &between(240, 720),
            &observation,
            Inclusivity::AsWritten,
        ));
        assert_eq!(
            answer,
            ValidationAnswer::Failed {
                reason,
                messages: Vec::new()
            },
            "availability must fail before any range comparison"
        );
    }

    #[test]
    fn visible_passes_for_a_displayed_object() {
        let answer = required(evaluate(
            &NormalizedStructure::Visible,
            &at_width(1),
            Inclusivity::AsWritten,
        ));
        assert_eq!(answer, ValidationAnswer::Passed, "visible should pass");
    }

    #[test]
    fn exclusive_both_applies_both_mutations() {
        let structure = between(240, 720);
        assert!(
            !required(passes(&structure, 240, Inclusivity::ExclusiveBoth)),
            "the lower bound should be exclusive in the both-mutant"
        );
        assert!(
            !required(passes(&structure, 720, Inclusivity::ExclusiveBoth)),
            "the upper bound should be exclusive in the both-mutant"
        );
        assert!(
            required(passes(&structure, 300, Inclusivity::ExclusiveBoth)),
            "an interior value should still pass"
        );
    }

    #[test]
    fn decimal_bounds_are_unmodelled() {
        let structure = NormalizedStructure::Height(RangeStructure {
            form: RangeForm::Between,
            unit: Unit::CssPx,
            lower: Some(Bound::new("4.5".to_owned(), 1, true)),
            upper: Some(Bound::new("5.5".to_owned(), 1, true)),
        });
        assert_eq!(
            evaluate(&structure, &at_width(5), Inclusivity::AsWritten),
            Err(ModelError::Unmodelled),
            "a decimal bound must be excluded from model comparison"
        );
    }

    #[test]
    fn axis_selects_the_measured_dimension() {
        let structure = NormalizedStructure::Height(RangeStructure {
            form: RangeForm::Exact,
            unit: Unit::CssPx,
            lower: Some(Bound::new("100".to_owned(), 0, true)),
            upper: Some(Bound::new("100".to_owned(), 0, true)),
        });
        let observation = Observation::displayed(Area {
            left: 0,
            top: 0,
            width: 100,
            height: 101,
        });
        assert_eq!(
            evaluate(&structure, &observation, Inclusivity::AsWritten),
            Ok(ValidationAnswer::Failed {
                reason: FailureReason::OutOfRange,
                messages: Vec::new()
            }),
            "height must be measured from the height field"
        );
        assert_eq!(
            structure.axis(),
            Some(Axis::Height),
            "axis should be height"
        );
    }
}
