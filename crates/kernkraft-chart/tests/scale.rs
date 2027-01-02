// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Axis scales, with the limits and units on the axes of charts PowerPoint
//! exported to PDF.

use kernkraft_chart::scale::{Asked, Scale};

#[test]
fn axis_steps_for_ranges_powerpoint_drew() {
    // Smallest and largest value, whether the chart leaves headroom, and the
    // axis PowerPoint drew: its end and its unit, from zero.
    let table = [
        (1.8_f64, 5.28_f64, true, 6.0_f64, 1.0_f64),
        (1.8, 5.0, false, 5.0, 0.5),
        (1.8, 5.0, true, 6.0, 1.0),
        (8.7, 12.3, true, 14.0, 2.0),
        (0.8, 3.2, true, 3.5, 0.5),
        (33.0, 44.0, false, 45.0, 5.0),
        (12.0, 32.0, false, 35.0, 5.0),
        (12.0, 32.0, true, 35.0, 5.0),
        (11.0, 58.0, true, 70.0, 10.0),
        (70.0, 150.0, true, 160.0, 20.0),
        (4.5, 7.3, true, 8.0, 1.0),
        (0.0, 1.0, false, 1.0, 0.1),
    ];
    for (low, high, headroom, max, major) in table {
        let asked = Asked {
            headroom,
            ..Asked::default()
        };
        // Line and clustered charts whose smallest value is near the largest
        // do not occur in the table: each starts at zero.
        let scale = Scale::of(low.min(high / 2.0), high, &asked);
        assert_eq!(scale.min, 0.0, "{low} to {high}");
        assert!(
            (scale.max - max).abs() < 1e-9 && (scale.major - major).abs() < 1e-9,
            "{low} to {high}: 0 to {} by {}, not 0 to {max} by {major}",
            scale.max,
            scale.major
        );
    }
}

#[test]
fn a_narrow_range_far_from_zero_does_not_start_at_zero() {
    let scale = Scale::of(100.0, 110.0, &Asked::default());
    assert!(scale.min > 0.0 && scale.min <= 100.0 && scale.max >= 110.0);
}

#[test]
fn negative_and_mixed_data() {
    let below = Scale::of(-5.28, -1.8, &Asked::default());
    assert_eq!((below.min, below.max, below.major), (-6.0, 0.0, 1.0));
    let mixed = Scale::of(-4.0, 8.0, &Asked::default());
    assert_eq!((mixed.min, mixed.max, mixed.major), (-6.0, 10.0, 2.0));
}

#[test]
fn a_logarithmic_axis_runs_between_powers() {
    let asked = Asked {
        log_base: Some(10.0),
        ..Asked::default()
    };
    let scale = Scale::of(3.0, 4200.0, &asked);
    assert_eq!((scale.min, scale.max), (1.0, 10_000.0));
    assert_eq!(scale.majors(), [1.0, 10.0, 100.0, 1000.0, 10_000.0]);
}
