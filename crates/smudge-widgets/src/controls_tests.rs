//! Tests of the step snapping the sliders share, against numbers that
//! fight it: steps that are no use, ends that are no numbers or reversed,
//! and counts that float error leaves a hair short of a whole step.

use proptest::prelude::*;

use super::snap;

#[test]
fn a_step_that_is_not_finite_and_positive_still_clamps() {
    let range = 0.0..=100.0;
    for step in [0.0, -5.0, f64::NAN, f64::INFINITY] {
        assert_eq!(
            snap(30.0, &range, step),
            30.0,
            "a step of {step} leaves an inside value"
        );
        assert_eq!(
            snap(150.0, &range, step),
            100.0,
            "a step of {step} still clamps a value past the end"
        );
        assert_eq!(
            snap(-150.0, &range, step),
            0.0,
            "a step of {step} still clamps a value before the start"
        );
    }
}

#[test]
fn a_nan_end_is_no_bound_and_a_reversed_end_is_the_start() {
    assert_eq!(
        snap(30.0, &(0.0..=f64::NAN), 10.0),
        30.0,
        "a NaN end is no bound"
    );
    assert_eq!(
        snap(30.0, &(f64::NAN..=100.0), 10.0),
        30.0,
        "a NaN start is no bound"
    );
    assert_eq!(
        snap(30.0, &(100.0..=0.0), 10.0),
        100.0,
        "an end below the start counts as the start"
    );
    assert_eq!(
        snap(f64::NAN, &(0.0..=100.0), 10.0),
        0.0,
        "a NaN value counts as the start"
    );
}

#[test]
fn an_end_a_hair_short_of_a_whole_step_still_counts() {
    // The division leaves the count a hair under ten, and the hair counts
    // as rounding: the end stays a step the grid reaches.
    assert_eq!(
        snap(0.3, &(0.0..=0.3), 0.03),
        0.3,
        "the grid reaches an end a hair short of a whole step"
    );
    assert_eq!(
        snap(1.015, &(0.0..=1.015), 0.035),
        1.015,
        "the same rescue holds a step further from a whole"
    );
    // A count that is genuinely short drops the boundary it cannot reach.
    assert_eq!(
        snap(0.3, &(0.0..=0.3), 0.04),
        0.28,
        "a count a whole rounding short keeps the grid off the end"
    );
}

#[test]
fn a_count_past_the_hair_of_a_whole_stays_inside_the_range() {
    // At counts this large the eight-ulp bound would swallow a real half
    // step, so the cap keeps the last step inside the end.
    let end = 1000000000000017.5;
    assert_eq!(
        snap(end, &(0.0..=end), 1.0),
        1000000000000017.0,
        "the capped hair keeps the last step inside the end"
    );
}

#[test]
fn small_steps_keep_their_decimals_and_their_bounds() {
    for count in 0..=100_u32 {
        let decimal: f64 = format!("{count}e-10").parse().expect("a number");
        assert_eq!(snap(decimal, &(0.0..=1e-8), 1e-10), decimal);
    }
    assert_eq!(snap(1e-10, &(1e-10..=1.0), 0.1), 1e-10);
    assert_eq!(snap(0.1, &(1e-10..=1.0), 0.1), 0.100_000_000_1);
}

#[test]
fn an_end_the_steps_reach_stays_exact_far_from_zero() {
    assert_eq!(snap(1000.4, &(1000.1..=1000.4), 0.1), 1000.4);
    assert_eq!(snap(0.0, &(-0.3..=0.3), 0.1).to_bits(), 0.0_f64.to_bits());
    assert_eq!(snap(1.0, &(0.0..=1.0), 1.0 / 3.0), 1.0);
}

#[test]
fn fractions_of_large_numbers_are_not_rounding_error() {
    let start = 1e15;
    assert_eq!(
        snap(start + 10.875, &(start..=start + 10.875), 1.0),
        start + 10.0
    );
    assert_eq!(
        snap(start + 2.25, &(start + 0.25..=start + 10.25), 2.0),
        start + 2.25
    );
}

proptest! {
    #[test]
    fn steps_stay_apart_inside_the_range_and_hold_still(
        start in prop_oneof![
            Just(0.0),
            -1e6..1e6_f64,
            (-100_000..100_000_i32).prop_map(|cents| f64::from(cents) / 100.0),
            -1e-6..1e-6_f64,
        ],
        digits in 1..10_000_u32,
        exponent in -14..4_i32,
        steps in 1..120_u32,
        beyond in 0.0..0.9_f64,
    ) {
        let step: f64 = format!("{digits}e{exponent}").parse().expect("a number");
        let end = start + (f64::from(steps) + beyond) * step;
        prop_assume!(step >= 8.0 * f64::EPSILON * start.abs().max(end.abs()));
        let range = start..=end;
        let mut last = f64::NEG_INFINITY;
        for count in 0..=steps {
            let value = snap(start + f64::from(count) * step, &range, step);
            prop_assert!(value > last, "{value:e} does not pass {last:e}");
            prop_assert!(range.contains(&value), "{value:e} left the range");
            prop_assert_eq!(snap(value, &range, step), value);
            last = value;
        }
        prop_assert_eq!(snap(start, &range, step), start);
    }
}
