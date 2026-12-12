//! The width-predicate kernel.
//!
//! A width predicate admits one closed interval of non-negative, whole CSS
//! pixels. The largest admitted value is 2,147,483,647, the largest value a
//! Java `int` can hold; Galen rejects anything larger while parsing, and the
//! browser adapters pass measurements as signed 32-bit integers. This module
//! owns the checked constructors and the total classifier. It performs no I/O,
//! no formatting, and no parsing.

/// The largest admitted CSS pixel measurement.
pub const MAX_CSS_PIXELS: u32 = 2_147_483_647;

/// A whole CSS pixel measurement admitted by the compatibility profile.
///
/// The inner value is private so no unchecked construction can enter the
/// classifier. Use [`CssPixels::new`] at every boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CssPixels(u32);

impl CssPixels {
    /// Admits a value in `0..=MAX_CSS_PIXELS`.
    ///
    /// # Parameters
    ///
    /// - `value`: the candidate pixel count.
    ///
    /// # Returns
    ///
    /// The checked value, or `None` when it exceeds [`MAX_CSS_PIXELS`].
    #[must_use]
    pub const fn new(value: u32) -> Option<Self> {
        if value <= MAX_CSS_PIXELS {
            Some(Self(value))
        } else {
            None
        }
    }

    /// Returns the admitted value.
    ///
    /// # Returns
    ///
    /// The pixel count inside the domain.
    #[must_use]
    pub const fn get(self) -> u32 { self.0 }
}

/// A closed, ordered width interval.
///
/// Construction rejects a reversed interval. The parser records Galen's
/// acceptance of reversed bounds separately; Gallus never evaluates one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WidthRange {
    lower: CssPixels,
    upper: CssPixels,
}

impl WidthRange {
    /// Builds an interval when `lower <= upper`.
    ///
    /// # Parameters
    ///
    /// - `lower`: the inclusive lower bound.
    /// - `upper`: the inclusive upper bound.
    ///
    /// # Returns
    ///
    /// The ordered interval, or `None` when the bounds are reversed.
    #[must_use]
    pub const fn new(lower: CssPixels, upper: CssPixels) -> Option<Self> {
        if lower.get() <= upper.get() {
            Some(Self { lower, upper })
        } else {
            None
        }
    }

    /// Returns the inclusive lower bound.
    ///
    /// # Returns
    ///
    /// The lower bound.
    #[must_use]
    pub const fn lower(self) -> CssPixels { self.lower }

    /// Returns the inclusive upper bound.
    ///
    /// # Returns
    ///
    /// The upper bound.
    #[must_use]
    pub const fn upper(self) -> CssPixels { self.upper }

    /// Classifies a measurement against the interval.
    ///
    /// The distance is always positive in the violating variant, so a caller
    /// never has to reinterpret a zero as a violation.
    ///
    /// # Parameters
    ///
    /// - `measured`: the whole-pixel measurement to classify.
    ///
    /// # Returns
    ///
    /// The inclusive placement and, outside the interval, the positive
    /// distance to the nearest bound.
    #[must_use]
    pub const fn classify(self, measured: CssPixels) -> WidthVerdict {
        let value = measured.get();
        let lower = self.lower.get();
        let upper = self.upper.get();
        if value < lower {
            WidthVerdict::BelowLower {
                deficit: lower - value,
            }
        } else if value > upper {
            WidthVerdict::AboveUpper {
                excess: value - upper,
            }
        } else {
            WidthVerdict::Inside
        }
    }
}

/// Where a measurement sits relative to a width interval.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WidthVerdict {
    /// The measurement is below the lower bound by `deficit` pixels.
    BelowLower {
        /// The positive distance to the lower bound.
        deficit: u32,
    },
    /// The measurement is within the closed interval.
    Inside,
    /// The measurement is above the upper bound by `excess` pixels.
    AboveUpper {
        /// The positive distance to the upper bound.
        excess: u32,
    },
}

impl WidthVerdict {
    /// Reports whether the measurement satisfies the interval.
    ///
    /// # Returns
    ///
    /// `true` for [`WidthVerdict::Inside`] only.
    #[must_use]
    pub const fn is_inside(self) -> bool { matches!(self, Self::Inside) }
}

#[cfg(test)]
mod width_eval {
    //! Boundary, partition and distance tests for the width kernel.

    use proptest::prelude::*;
    use rstest::rstest;

    use super::{CssPixels, MAX_CSS_PIXELS, WidthRange, WidthVerdict};

    fn pixels(value: u32) -> CssPixels {
        CssPixels::new(value).expect("the test value should be an admitted pixel count")
    }

    fn range(lower: CssPixels, upper: CssPixels) -> WidthRange {
        WidthRange::new(lower, upper).expect("the test range should be ordered")
    }

    #[rstest]
    #[case(0, true)]
    #[case(720, true)]
    #[case(MAX_CSS_PIXELS, true)]
    #[case(MAX_CSS_PIXELS + 1, false)]
    #[case(u32::MAX, false)]
    fn the_pixel_constructor_enforces_its_domain(#[case] value: u32, #[case] admitted: bool) {
        assert_eq!(
            CssPixels::new(value).is_some(),
            admitted,
            "CssPixels::new({value}) should admit={admitted}"
        );
    }

    #[rstest]
    #[case(CssPixels(0), CssPixels(0), true)]
    #[case(CssPixels(240), CssPixels(720), true)]
    #[case(CssPixels(MAX_CSS_PIXELS), CssPixels(MAX_CSS_PIXELS), true)]
    #[case(CssPixels(720), CssPixels(240), false)]
    fn the_range_constructor_requires_an_ordered_interval(
        #[case] lower: CssPixels,
        #[case] upper: CssPixels,
        #[case] admitted: bool,
    ) {
        assert_eq!(
            WidthRange::new(lower, upper).is_some(),
            admitted,
            "a range {}..={} should admit={admitted}",
            lower.get(),
            upper.get()
        );
    }

    #[rstest]
    #[case(CssPixels(240), CssPixels(720), CssPixels(239), WidthVerdict::BelowLower { deficit: 1 })]
    #[case(CssPixels(240), CssPixels(720), CssPixels(240), WidthVerdict::Inside)]
    #[case(CssPixels(240), CssPixels(720), CssPixels(720), WidthVerdict::Inside)]
    #[case(CssPixels(240), CssPixels(720), CssPixels(721), WidthVerdict::AboveUpper { excess: 1 })]
    #[case(CssPixels(0), CssPixels(0), CssPixels(0), WidthVerdict::Inside)]
    #[case(CssPixels(0), CssPixels(0), CssPixels(1), WidthVerdict::AboveUpper { excess: 1 })]
    fn the_checked_ranges_classify_their_witnesses(
        #[case] lower: CssPixels,
        #[case] upper: CssPixels,
        #[case] measured: CssPixels,
        #[case] expected: WidthVerdict,
    ) {
        assert_eq!(
            range(lower, upper).classify(measured),
            expected,
            "a {} pixel measurement against {}..={} should classify as {expected:?}",
            measured.get(),
            lower.get(),
            upper.get()
        );
    }

    #[test]
    fn the_maximum_bound_is_inclusive() {
        assert_eq!(
            range(CssPixels(MAX_CSS_PIXELS), CssPixels(MAX_CSS_PIXELS))
                .classify(CssPixels(MAX_CSS_PIXELS)),
            WidthVerdict::Inside,
            "the maximum admitted width must satisfy its own singleton interval"
        );
    }

    /// A wider-integer reference for the same closed-interval question.
    fn reference_verdict(lower: CssPixels, upper: CssPixels, measured: CssPixels) -> WidthVerdict {
        let lower_wide = i64::from(lower.get());
        let upper_wide = i64::from(upper.get());
        let measured_wide = i64::from(measured.get());
        if measured_wide < lower_wide {
            WidthVerdict::BelowLower {
                deficit: u32::try_from(lower_wide - measured_wide)
                    .expect("the deficit fits the 32-bit domain"),
            }
        } else if measured_wide > upper_wide {
            WidthVerdict::AboveUpper {
                excess: u32::try_from(measured_wide - upper_wide)
                    .expect("the excess fits the 32-bit domain"),
            }
        } else {
            WidthVerdict::Inside
        }
    }

    proptest! {
        #[test]
        fn every_measurement_partitions_around_an_ordered_range(lower in 0..=MAX_CSS_PIXELS, span in 0..=MAX_CSS_PIXELS, measured in 0..=MAX_CSS_PIXELS) {
            let upper = lower.saturating_add(span).min(MAX_CSS_PIXELS);
            let interval = range(pixels(lower), pixels(upper));
            let verdict = interval.classify(pixels(measured));
            prop_assert_eq!(
                verdict,
                reference_verdict(pixels(lower), pixels(upper), pixels(measured))
            );
            match verdict {
                WidthVerdict::BelowLower { deficit } => {
                    prop_assert!(measured < lower);
                    prop_assert_eq!(deficit, lower - measured);
                }
                WidthVerdict::Inside => {
                    prop_assert!(lower <= measured && measured <= upper);
                }
                WidthVerdict::AboveUpper { excess } => {
                    prop_assert!(measured > upper);
                    prop_assert_eq!(excess, measured - upper);
                }
            }
        }
    }

    /// An evaluator that treats the inclusive upper bound as exclusive.
    fn exclusive_upper(range: WidthRange, measured: CssPixels) -> WidthVerdict {
        if measured.get() == range.upper().get() {
            return WidthVerdict::AboveUpper { excess: 1 };
        }
        range.classify(measured)
    }

    proptest! {
        #[test]
        fn the_exclusive_upper_mutant_differs_exactly_at_the_upper_bound(lower in 0..=MAX_CSS_PIXELS, span in 0..=MAX_CSS_PIXELS, measured in 0..=MAX_CSS_PIXELS) {
            let upper = lower.saturating_add(span).min(MAX_CSS_PIXELS);
            let interval = range(pixels(lower), pixels(upper));
            let actual = interval.classify(pixels(measured));
            let mutant = exclusive_upper(interval, pixels(measured));
            prop_assert_eq!(actual != mutant, measured == upper);
        }
    }
}
