//! Witness partition tests over the committed corpus.
//!
//! The reference evaluator's predictions must cover every boundary class the
//! central range distinguishes, and each case must really be the witness it is
//! labelled with.

use std::collections::{BTreeMap, BTreeSet};

use crate::{
    acceptance::{load, measured, predicted_range},
    corpus::{Case, Corpus},
    domain::{Observation, Prediction, Query, WitnessClass},
    structure::{Bound, NormalizedStructure, RangeStructure},
    test_support::required,
};

fn validate_witnesses(corpus: &Corpus) -> Result<(), String> {
    let by_spec = collect_witnesses(corpus)?;
    validate_boundary_witnesses(corpus, &by_spec)?;
    validate_central_witnesses(&by_spec)
}

fn collect_witnesses(corpus: &Corpus) -> Result<BTreeMap<String, BTreeSet<WitnessClass>>, String> {
    let mut by_spec: BTreeMap<String, BTreeSet<WitnessClass>> = BTreeMap::new();
    for case in &corpus.cases {
        let Some((spec, witness, structure)) = witness_case(case)? else {
            continue;
        };
        by_spec.entry(spec.to_owned()).or_default().insert(witness);
        check_witness(case, witness, structure)?;
    }
    Ok(by_spec)
}

fn witness_case(case: &Case) -> Result<Option<(&str, WitnessClass, &NormalizedStructure)>, String> {
    if case.is_excluded() {
        return Ok(None);
    }
    let Query::Validation(query) = &case.query else {
        return Ok(None);
    };
    let Some(prediction) = &case.prediction else {
        return Ok(None);
    };
    match prediction {
        Prediction::Validation { witness, structure } => {
            Ok(Some((&query.spec, *witness, structure)))
        }
        Prediction::SyntaxAccepted { .. } | Prediction::SyntaxRejected { .. } => Err(format!(
            "validation case {} has a syntax prediction",
            case.id
        )),
    }
}

fn validate_boundary_witnesses(
    corpus: &Corpus,
    by_spec: &BTreeMap<String, BTreeSet<WitnessClass>>,
) -> Result<(), String> {
    for (spec, witnesses) in by_spec {
        let Some(range) = first_range(corpus, spec) else {
            continue;
        };
        check_inclusive_bound(
            witnesses,
            range.lower.as_ref(),
            BoundWitnesses {
                outside: WitnessClass::BelowLower,
                at_bound: WitnessClass::AtLower,
            },
            spec,
        )?;
        check_inclusive_bound(
            witnesses,
            range.upper.as_ref(),
            BoundWitnesses {
                outside: WitnessClass::AtUpper,
                at_bound: WitnessClass::AboveUpper,
            },
            spec,
        )?;
    }
    Ok(())
}

fn first_range<'a>(corpus: &'a Corpus, spec: &str) -> Option<&'a RangeStructure> {
    corpus
        .cases
        .iter()
        .filter(|case| !case.is_excluded())
        .find(|case| match &case.query {
            Query::Validation(query) => query.spec == spec,
            Query::Syntax(_) => false,
        })
        .and_then(predicted_range)
}

/// The witnesses expected around one inclusive bound.
#[derive(Debug, Clone, Copy)]
struct BoundWitnesses {
    outside: WitnessClass,
    at_bound: WitnessClass,
}

fn check_inclusive_bound(
    witnesses: &BTreeSet<WitnessClass>,
    bound: Option<&Bound>,
    classes: BoundWitnesses,
    spec: &str,
) -> Result<(), String> {
    if bound.is_some_and(|edge| edge.inclusive) {
        require(witnesses, classes.outside, spec)?;
        require(witnesses, classes.at_bound, spec)?;
    }
    Ok(())
}

fn validate_central_witnesses(
    by_spec: &BTreeMap<String, BTreeSet<WitnessClass>>,
) -> Result<(), String> {
    let central = by_spec
        .get("width 240 to 720 px")
        .ok_or_else(|| "the central width range has no witnesses".to_owned())?;
    for witness in [
        WitnessClass::BelowLower,
        WitnessClass::AtLower,
        WitnessClass::Inside,
        WitnessClass::AtUpper,
        WitnessClass::AboveUpper,
        WitnessClass::Absent,
        WitnessClass::NotDisplayed,
    ] {
        require(central, witness, "width 240 to 720 px")?;
    }
    Ok(())
}

fn require(
    witnesses: &BTreeSet<WitnessClass>,
    witness: WitnessClass,
    spec: &str,
) -> Result<(), String> {
    if witnesses.contains(&witness) {
        Ok(())
    } else {
        Err(format!("{spec} lacks the {witness:?} witness"))
    }
}

fn check_witness(
    case: &Case,
    witness: WitnessClass,
    structure: &NormalizedStructure,
) -> Result<(), String> {
    let observation = match &case.query {
        Query::Validation(query) => query.observation,
        Query::Syntax(_) => return Ok(()),
    };
    match witness {
        WitnessClass::Absent => return check_absent(case, &observation),
        WitnessClass::NotDisplayed => return check_not_displayed(case, &observation),
        _ => {}
    }
    check_boundary(case, witness, structure)
}

fn check_absent(case: &Case, observation: &Observation) -> Result<(), String> {
    if observation.present {
        Err(format!("case {} claims absent but is present", case.id))
    } else {
        Ok(())
    }
}

fn check_not_displayed(case: &Case, observation: &Observation) -> Result<(), String> {
    if observation.present && !observation.displayed {
        Ok(())
    } else {
        Err(format!("case {} is not a hidden witness", case.id))
    }
}

fn check_boundary(
    case: &Case,
    witness: WitnessClass,
    structure: &NormalizedStructure,
) -> Result<(), String> {
    let Some(axis) = structure.axis() else {
        return Ok(());
    };
    let value = measured(case, axis)
        .ok_or_else(|| format!("case {} has a witness but no measurement", case.id))?;
    let range = structure
        .range()
        .ok_or_else(|| format!("case {} has a witness but no range", case.id))?;
    let lower = range.lower.as_ref().and_then(Bound::integer_value);
    let upper = range.upper.as_ref().and_then(Bound::integer_value);
    let holds = match witness {
        WitnessClass::BelowLower => lower.is_some_and(|bound| value == bound - 1),
        WitnessClass::AtLower => lower == Some(value),
        WitnessClass::AboveUpper => upper.is_some_and(|bound| value == bound + 1),
        WitnessClass::AtUpper => upper == Some(value),
        WitnessClass::Inside => match (lower, upper) {
            (Some(low), Some(high)) => low < value && value < high,
            (Some(low), None) => low < value,
            (None, Some(high)) => value < high,
            (None, None) => false,
        },
        WitnessClass::Absent | WitnessClass::NotDisplayed => false,
    };
    if holds {
        Ok(())
    } else {
        Err(format!(
            "case {} is labelled {witness:?} but measures {value} against {lower:?}..{upper:?}",
            case.id
        ))
    }
}

#[test]
fn the_witness_partition_is_complete() {
    let corpus = required(load());
    required(validate_witnesses(&corpus));
}

#[test]
fn removing_the_at_upper_witness_fails_the_partition_check() {
    let mut corpus = required(load());
    corpus
        .cases
        .retain(|case| case.id.as_str() != "dim-width-range-720");
    assert!(
        validate_witnesses(&corpus).is_err(),
        "the witness check must fail when the at-upper witness is removed"
    );
}

#[test]
fn a_quirk_before_core_cases_does_not_skip_the_range_check() {
    let mut corpus = required(load());
    corpus
        .cases
        .retain(|case| case.id.as_str() != "dim-height-range-80");
    let Some(template) = corpus.cases.iter().find(|case| {
        matches!(&case.query, Query::Validation(query) if query.spec == "height 40 to 80 px")
    }) else {
        panic!("the corpus should retain a height validation case");
    };
    let mut quirk = template.clone();
    quirk.id = crate::domain::CaseId::new("quirk-before-height-range");
    quirk.disposition = crate::domain::Disposition::Quirk;
    quirk.prediction = None;
    corpus.cases.insert(0, quirk);
    assert!(
        validate_witnesses(&corpus).is_err(),
        "a leading quirk must not hide a missing height at-upper witness"
    );
}
