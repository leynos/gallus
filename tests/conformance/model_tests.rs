//! Witness and availability tests for the reference evaluator.

//! Witness and availability tests for the reference evaluator.

use proptest::prelude::*;
use rstest::rstest;

use crate::{
    domain::{Area, FailureReason, Observation, ValidationAnswer},
    model::{Inclusivity, ModelError, evaluate},
    structure::{Axis, Bound, NormalizedStructure, RangeForm, RangeStructure, Unit},
    test_support::required,
};

#[derive(Debug, Clone, Copy)]
struct Bounds {
    lower: i64,
    upper: i64,
}

impl Bounds {
    const fn new(lower: i64, upper: i64) -> Self { Self { lower, upper } }
    const fn witnesses(self) -> [i64; 4] {
        [self.lower - 1, self.lower, self.upper, self.upper + 1]
    }
}

#[derive(Debug, Clone, Copy)]
enum MutatedBound {
    Lower,
    Upper,
}

fn between(bounds: Bounds) -> NormalizedStructure {
    NormalizedStructure::Width(RangeStructure {
        form: RangeForm::Between,
        unit: Unit::CssPx,
        lower: Some(Bound::new(bounds.lower.to_string(), 0, true)),
        upper: Some(Bound::new(bounds.upper.to_string(), 0, true)),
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

fn check_pair(bounds: Bounds) {
    let structure = between(bounds);
    let [below, low, high, above] = bounds.witnesses();
    let observed = [
        required(passes(&structure, below, Inclusivity::AsWritten)),
        required(passes(&structure, low, Inclusivity::AsWritten)),
        required(passes(&structure, high, Inclusivity::AsWritten)),
        required(passes(&structure, above, Inclusivity::AsWritten)),
    ];
    assert_eq!(
        observed,
        [false, true, true, false],
        "{bounds:?}: expected fail, pass, pass, fail"
    );
    assert_exclusive_footprint(
        &structure,
        bounds,
        Inclusivity::ExclusiveUpper,
        MutatedBound::Upper,
    );
    assert_exclusive_footprint(
        &structure,
        bounds,
        Inclusivity::ExclusiveLower,
        MutatedBound::Lower,
    );
    if bounds.lower == bounds.upper {
        assert_mutants_coincide(&structure, bounds.lower);
    }
}

#[test]
fn enumeration_matches_the_witness_lemma() {
    for lower in -3_i64..=12 {
        for upper in lower..=12 {
            check_pair(Bounds::new(lower, upper));
        }
    }
}

fn assert_exclusive_footprint(
    structure: &NormalizedStructure,
    bounds: Bounds,
    mutant: Inclusivity,
    differs_at: MutatedBound,
) {
    for witness in bounds.witnesses() {
        let reference = required(passes(structure, witness, Inclusivity::AsWritten));
        let mutated = required(passes(structure, witness, mutant));
        let expected_difference = match differs_at {
            MutatedBound::Lower => witness == bounds.lower,
            MutatedBound::Upper => witness == bounds.upper,
        };
        let label = match differs_at {
            MutatedBound::Lower => "lower",
            MutatedBound::Upper => "upper",
        };
        assert_eq!(
            reference != mutated,
            expected_difference,
            "exclusive-{label} mutant at width {witness}: {bounds:?}"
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

fn ordered_bounds() -> impl Strategy<Value = (i32, i32)> {
    (any::<i32>(), any::<i32>()).prop_map(|(left, right)| {
        if left <= right {
            (left, right)
        } else {
            (right, left)
        }
    })
}

proptest! {
    #[test]
    fn generated_ranges_obey_the_witness_lemma((lower_i32, upper_i32) in ordered_bounds()) {
        let lower = i64::from(lower_i32);
        let upper = i64::from(upper_i32);
        let structure = between(Bounds::new(lower, upper));
        let pattern: Vec<bool> = [lower - 1, lower, upper, upper + 1]
            .iter()
            .map(|width| passes(&structure, *width, Inclusivity::AsWritten).unwrap_or(false))
            .collect();
        prop_assert_eq!(pattern, vec![false, true, true, false], "the witness pattern should be fail, pass, pass, fail");
        for witness in [lower - 1, lower, upper, upper + 1] {
            let reference = passes(&structure, witness, Inclusivity::AsWritten).unwrap_or(false);
            let upper_mutant = passes(&structure, witness, Inclusivity::ExclusiveUpper).unwrap_or(true);
            let lower_mutant = passes(&structure, witness, Inclusivity::ExclusiveLower).unwrap_or(true);
            prop_assert_eq!(reference != upper_mutant, witness == upper, "the exclusive-upper footprint should be exact");
            prop_assert_eq!(reference != lower_mutant, witness == lower, "the exclusive-lower footprint should be exact");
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
        &between(Bounds::new(240, 720)),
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
    let structure = between(Bounds::new(240, 720));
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
