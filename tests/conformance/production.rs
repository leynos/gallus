//! The production candidate and the profile's page-case dispositions.
//!
//! The production candidate reads only the query: it never consults the
//! corpus predictions or the recorded answers. The disposition table is the
//! profile manifest for page cases: every page case must be listed as eligible
//! or excluded with a reason, so a new case cannot silently enter or leave the
//! compatibility claim.

use gallus::{
    contract::{Contract, WidthForm, compile_width_predicate},
    width::{CssPixels, WidthVerdict},
};

use crate::{
    candidate::Candidate,
    domain::{
        Diagnostic,
        FailureReason,
        Observation,
        SyntaxAnswer,
        SyntaxMode,
        SyntaxQuery,
        ValidationAnswer,
        ValidationQuery,
    },
    structure::{
        Bound,
        NormalizedStructure,
        ObjectLocator,
        ObjectStructure,
        PageStructure,
        RangeForm,
        RangeStructure,
        SectionStructure,
        Unit,
    },
};

/// The candidate backed by the production compiler.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct ProductionCandidate;

impl Candidate for ProductionCandidate {
    fn recognize(&self, query: &SyntaxQuery) -> SyntaxAnswer {
        match query.mode {
            SyntaxMode::Page => recognize_page(&query.source),
            SyntaxMode::Line => SyntaxAnswer::Rejected {
                diagnostic: Diagnostic::new(
                    None,
                    "the production candidate admits page sources only",
                ),
            },
        }
    }

    fn evaluate(&self, query: &ValidationQuery) -> ValidationAnswer {
        evaluate_observation(&query.spec, &query.observation)
    }
}

/// Evaluates one admitted predicate against one canonical observation.
///
/// Presence and displayed state are checked first, matching Galen's own
/// ordering. A measurement outside the admitted 32-bit domain is invalid
/// evidence and cannot witness either success or a range violation.
pub(crate) fn evaluate_observation(spec: &str, observation: &Observation) -> ValidationAnswer {
    if !observation.present {
        return failed(FailureReason::Absent);
    }
    if !observation.displayed {
        return failed(FailureReason::NotVisible);
    }
    let range = match compile_width_predicate(spec) {
        Ok(range) => range,
        Err(error) => return rejected(&error.to_string()),
    };
    let Some(area) = observation.area else {
        return rejected("a displayed observation has no rectangle");
    };
    let Ok(value) = u32::try_from(area.width) else {
        return rejected("the measured width is negative and outside the admitted domain");
    };
    let Some(measured) = CssPixels::new(value) else {
        return rejected("the measured width exceeds the admitted 32-bit domain");
    };
    match range.classify(measured) {
        WidthVerdict::Inside => ValidationAnswer::Passed,
        WidthVerdict::BelowLower { .. } | WidthVerdict::AboveUpper { .. } => {
            failed(FailureReason::OutOfRange)
        }
    }
}

fn failed(reason: FailureReason) -> ValidationAnswer {
    ValidationAnswer::Failed {
        reason,
        messages: Vec::new(),
    }
}

fn rejected(message: &str) -> ValidationAnswer {
    ValidationAnswer::Rejected {
        diagnostic: Diagnostic::new(None, message),
    }
}

fn recognize_page(source: &str) -> SyntaxAnswer {
    match Contract::from_galen(source, "galen-core-v1") {
        Ok(contract) => SyntaxAnswer::Accepted {
            structure: NormalizedStructure::Page(project(&contract)),
        },
        Err(error) => SyntaxAnswer::Rejected {
            diagnostic: Diagnostic::new(error.line(), error.to_string()),
        },
    }
}

fn project(contract: &Contract) -> PageStructure {
    let width = contract.width();
    let form = match contract.form() {
        WidthForm::Exact => RangeForm::Exact,
        WidthForm::Between => RangeForm::Between,
    };
    let range = RangeStructure {
        form,
        unit: Unit::CssPx,
        lower: Some(Bound::new(
            width.lower().get().to_string(),
            contract.precision(),
            contract.is_lower_inclusive(),
        )),
        upper: Some(Bound::new(
            width.upper().get().to_string(),
            contract.precision(),
            contract.is_upper_inclusive(),
        )),
    };
    PageStructure {
        objects: vec![ObjectLocator {
            name: contract.object().as_str().to_owned(),
            locator_type: "css".to_owned(),
            locator_value: contract.selector().as_str().to_owned(),
        }],
        sections: vec![SectionStructure {
            name: contract.section().as_str().to_owned(),
            objects: vec![ObjectStructure {
                name: contract.object().as_str().to_owned(),
                specs: vec![NormalizedStructure::Width(range)],
            }],
            sections: Vec::new(),
        }],
    }
}

/// A page case's place in the compatibility claim.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PageDisposition {
    /// The production compiler must agree with the recorded answer.
    Eligible(&'static str),
    /// The case is recorded but outside the 1.1.2 admission.
    Excluded(&'static str),
}

const PAGE_DISPOSITIONS: &[(&str, PageDisposition)] = &[
    (
        "page-width-only",
        PageDisposition::Eligible("admitted width-only page"),
    ),
    (
        "page-broken-indentation",
        PageDisposition::Eligible("page rejection: malformed indentation"),
    ),
    (
        "page-trailing-garbage",
        PageDisposition::Eligible("page rejection: trailing top-level text"),
    ),
    (
        "page-unknown-predicate",
        PageDisposition::Eligible("page rejection: unknown predicate"),
    ),
    (
        "page-minimal",
        PageDisposition::Excluded("contains visible, outside the 1.1.2 admission"),
    ),
    (
        "page-upstream-syntax-error",
        PageDisposition::Excluded(
            "omits the locator type; this profile rejects the declaration before Galen's line",
        ),
    ),
    (
        "page-duplicate-object",
        PageDisposition::Excluded(
            "Galen accepts duplicate declarations; this profile rejects them",
        ),
    ),
    (
        "page-empty",
        PageDisposition::Excluded(
            "no assertions is a runtime inconclusive, not a compile rejection",
        ),
    ),
    (
        "page-nested-section",
        PageDisposition::Excluded("nested sections are outside the one-section admission"),
    ),
];

/// Returns the recorded disposition of a page case.
///
/// An unlisted case is a profile error, not an implicit exclusion.
pub(crate) fn page_disposition(id: &str) -> Result<PageDisposition, String> {
    PAGE_DISPOSITIONS
        .iter()
        .find(|(candidate, _)| *candidate == id)
        .map(|(_, disposition)| *disposition)
        .ok_or_else(|| format!("page case {id} has no disposition; add it to the profile manifest"))
}
