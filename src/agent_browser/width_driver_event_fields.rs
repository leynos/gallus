//! Complete-value matching for bounded tracing event fields.
//!
//! These helpers keep telemetry tests from accepting a numeric prefix such as
//! `adapter_id=7` when the event actually recorded `adapter_id=70`.

/// Matches a field with its complete value, allowing bounded separators around
/// it. Fields ending in `=` require a complete non-empty numeric value.
pub(super) fn field_matches(line: &str, field: &str) -> bool {
    if !field.ends_with('=') {
        return contains_bounded(line, field);
    }
    line.match_indices(field).any(|(index, _)| {
        let before_ok = boundary_before(line, index);
        let after_prefix = line.get(index + field.len()..).unwrap_or("");
        let without_digits =
            after_prefix.trim_start_matches(|character: char| character.is_ascii_digit());
        let has_digits = without_digits.len() < after_prefix.len();
        let after_ok = without_digits.chars().next().is_none_or(is_field_boundary);
        before_ok && has_digits && after_ok
    })
}

fn contains_bounded(line: &str, field: &str) -> bool {
    line.match_indices(field).any(|(index, _)| {
        let before_ok = boundary_before(line, index);
        let after_ok = line
            .get(index + field.len()..)
            .and_then(|rest| rest.chars().next())
            .is_none_or(is_field_boundary);
        before_ok && after_ok
    })
}

fn boundary_before(line: &str, index: usize) -> bool {
    line.get(..index)
        .and_then(|prefix| prefix.chars().next_back())
        .is_none_or(is_field_boundary)
}

fn is_field_boundary(character: char) -> bool {
    character.is_whitespace() || matches!(character, '{' | '}' | ':' | ',')
}

#[cfg(test)]
mod field_tests {
    //! Boundary tests for complete event-field value matching.

    use super::field_matches;

    #[test]
    fn numeric_fields_require_the_complete_value() {
        assert!(
            field_matches("adapter_id=7 generation=1", "adapter_id=7"),
            "an exact adapter field must match"
        );
        assert!(
            field_matches("adapter_id=7 generation=1", "generation=1"),
            "an exact generation field must match"
        );
        assert!(
            !field_matches("adapter_id=70 generation=1", "adapter_id=7"),
            "a longer adapter identifier must not match its numeric prefix"
        );
        assert!(
            !field_matches("adapter_id=7 generation=10", "generation=1"),
            "a longer generation must not match its numeric prefix"
        );
    }

    #[test]
    fn prefixed_elapsed_fields_require_digits_and_boundaries() {
        assert!(
            field_matches("elapsed_ms=12 category=\"cleanup_pending\"", "elapsed_ms="),
            "a numeric elapsed field must match"
        );
        assert!(
            !field_matches("elapsed_ms= category=\"cleanup_pending\"", "elapsed_ms="),
            "an empty elapsed field must not match"
        );
        assert!(
            !field_matches("other_elapsed_ms=12", "elapsed_ms="),
            "a longer field name must not match its elapsed prefix"
        );
        assert!(
            !field_matches("elapsed_ms=12ms", "elapsed_ms="),
            "a non-numeric suffix must not count as a complete numeric value"
        );
    }
}
