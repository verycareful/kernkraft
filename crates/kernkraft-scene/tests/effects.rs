// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Shadows, glow, soft edges, reflections and blur.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::*;
use kernkraft_scene::*;

const RED: Rgba = Rgba::opaque(255, 0, 0);

fn affected(side: f64, effect: Effect) -> Pixels {
    painted(vec![with_effect(
        vec![square(0.0, 0.0, side, Rgba::WHITE)],
        effect,
    )])
}

#[test]
fn blur_keeps_total_alpha() {
    let out = affected(10.0, Effect::Blur { radius: 7.0 });
    let total: u64 = out.data.chunks(4).map(|p| u64::from(p[3])).sum();
    // Each pixel rounds by at most half a step.
    assert!(total.abs_diff(25500) < 300, "{total}");
    assert!(at(&out, -2, 5)[3] > 0);
}

#[test]
fn blur_of_radius_zero_is_the_input() {
    let out = affected(10.0, Effect::Blur { radius: 0.0 });
    assert_eq!(out, painted(vec![square(0.0, 0.0, 10.0, Rgba::WHITE)]));
}

#[test]
fn shadow_offset_follows_direction_and_distance() {
    let shadow = |direction| {
        affected(
            10.0,
            Effect::OuterShadow {
                blur: 0.0,
                distance: 20.0,
                direction,
                colour: RED,
                transform: Transform::default(),
            },
        )
    };
    let down = shadow(90.0);
    assert_eq!(at(&down, 5, 25), [255, 0, 0, 255]);
    assert_eq!(at(&down, 25, 5)[3], 0);
    assert_eq!(at(&down, 5, 5), [255, 255, 255, 255]);
    assert_eq!(at(&shadow(0.0), 25, 5), [255, 0, 0, 255]);
}

#[test]
fn glow_reaches_its_radius_outside_the_edge() {
    let out = affected(
        20.0,
        Effect::Glow {
            radius: 6.0,
            colour: RED,
        },
    );
    assert!(at(&out, -1, 10)[3] > 150);
    assert_eq!(at(&out, -10, 10)[3], 0);
    assert_eq!(at(&out, 10, 10), [255, 255, 255, 255]);
}

#[test]
fn a_soft_edge_fades_inwards_only() {
    let out = affected(40.0, Effect::SoftEdge { radius: 8.0 });
    assert_eq!(at(&out, 20, 20)[3], 255);
    assert!(at(&out, 0, 20)[3] < 40);
    assert_eq!(at(&out, -1, 20)[3], 0);
}

#[test]
fn an_inner_shadow_stays_inside_the_edge_it_is_cast_from() {
    let out = affected(
        40.0,
        Effect::InnerShadow {
            blur: 0.0,
            distance: 5.0,
            direction: 0.0,
            colour: Rgba::BLACK,
        },
    );
    assert_eq!(at(&out, 2, 20), [0, 0, 0, 255]);
    assert_eq!(at(&out, 38, 20), [255, 255, 255, 255]);
    assert_eq!(at(&out, -1, 20)[3], 0);
}

#[test]
fn reflection_fades_between_its_stops() {
    // Mirrored in the square's lower edge.
    let mirror = Transform {
        yy: -1.0,
        y0: 20.0,
        ..Transform::default()
    };
    let out = affected(
        10.0,
        Effect::Reflection {
            blur: 0.0,
            distance: 0.0,
            direction: 0.0,
            transform: mirror,
            fade: Fade {
                from: (0.0, 10.0),
                to: (0.0, 20.0),
                start_alpha: 0.8,
                start: 0.0,
                end_alpha: 0.2,
                end: 1.0,
            },
        },
    );
    near(at(&out, 5, 10)[3], 196, 2);
    near(at(&out, 5, 19)[3], 59, 2);
    assert_eq!(at(&out, 5, 20)[3], 0);
}

#[test]
fn a_shadow_takes_the_alpha_of_its_colour() {
    let out = affected(
        10.0,
        Effect::OuterShadow {
            blur: 0.0,
            distance: 20.0,
            direction: 0.0,
            colour: Rgba { a: 102, ..RED },
            transform: Transform::default(),
        },
    );
    // Premultiplied: the colour at the share the shadow has.
    assert_eq!(at(&out, 25, 5), [102, 0, 0, 102]);
}

#[test]
fn a_skewed_shadow_is_cast() {
    // x' = x + y: the square's shadow leans to the right.
    let out = affected(
        10.0,
        Effect::OuterShadow {
            blur: 0.0,
            distance: 20.0,
            direction: 90.0,
            colour: RED,
            transform: Transform {
                xy: 1.0,
                ..Transform::default()
            },
        },
    );
    assert_eq!(at(&out, 15, 28), [255, 0, 0, 255]);
    assert_eq!(at(&out, 2, 28)[3], 0);
}

#[test]
fn a_group_with_effects_fades_as_a_whole() {
    let shadow = Effect::OuterShadow {
        blur: 0.0,
        distance: 5.0,
        direction: 0.0,
        colour: Rgba::BLACK,
        transform: Transform::default(),
    };
    let out = painted(vec![grouped(
        vec![square(0.0, 0.0, 10.0, Rgba::WHITE)],
        0.5,
        BlendMode::Normal,
        None,
        vec![shadow],
    )]);
    // Where the square is over its own shadow, the shadow does not show.
    let [r, g, b, a] = at(&out, 7, 5);
    for value in [r, g, b, a] {
        near(value, 128, 1);
    }
    near(at(&out, 12, 5)[3], 128, 1);
}

#[test]
fn a_soft_edge_keeps_a_see_through_shapes_alpha_inside() {
    let out = painted(vec![with_effect(
        vec![square(0.0, 0.0, 40.0, Rgba { a: 102, ..RED })],
        Effect::SoftEdge { radius: 8.0 },
    )]);
    near(at(&out, 20, 20)[3], 102, 1);
    // Half a pixel inside the edge the blur covers 0.57, so 0.15 is kept.
    near(at(&out, 0, 20)[3], 15, 2);
}
