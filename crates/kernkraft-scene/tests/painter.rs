// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Coverage, paints, groups, pictures, glyphs, bounds and cancelling.
//! Expected values are worked out by hand from the geometry.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use common::*;
use kernkraft_fs::Progress;
use kernkraft_scene::*;
use kernkraft_typeset::fonts::{FontRequest, FontSet};

const RED: Rgba = Rgba::opaque(255, 0, 0);
const BLUE: Rgba = Rgba::opaque(0, 0, 255);

fn ramp(space: Space) -> Paint {
    Paint::Linear {
        from: (0.0, 0.0),
        to: (101.0, 0.0),
        stops: black_to_white(space),
    }
}

fn black_to_white(space: Space) -> Stops {
    Stops {
        list: vec![(0.0, Rgba::BLACK), (1.0, Rgba::WHITE)],
        space,
    }
}

#[test]
fn a_half_covered_pixel_is_half_opaque() {
    let out = painted(vec![fill(
        Path::rect(rect(0.0, 0.0, 2.5, 1.0)),
        Paint::Solid(Rgba::BLACK),
    )]);
    assert_eq!(at(&out, 1, 0), [0, 0, 0, 255]);
    near(at(&out, 2, 0)[3], 128, 1);
}

#[test]
fn a_scale_multiplies_every_length() {
    let out = painted_at(vec![square(1.0, 1.0, 2.0, Rgba::BLACK)], 3.0);
    assert_eq!((out.left, out.top, out.width, out.height), (3, 3, 6, 6));
    assert_eq!(at(&out, 8, 8)[3], 255);
}

#[test]
fn gradient_stops_interpolate_in_the_specified_space() {
    let band = |space| fill(Path::rect(rect(0.0, 0.0, 101.0, 1.0)), ramp(space));
    near(at(&painted(vec![band(Space::Srgb)]), 50, 0)[0], 128, 1);
    // Half the linear light is 0.7354 once encoded (IEC 61966-2-1).
    near(at(&painted(vec![band(Space::Linear)]), 50, 0)[0], 188, 1);
}

#[test]
fn shaped_gradients_follow_their_shape() {
    let whole = rect(0.0, 0.0, 101.0, 101.0);
    let point = rect(50.5, 50.5, 0.0, 0.0);
    let stops = black_to_white(Space::Srgb);
    let filled = |paint| painted(vec![fill(Path::rect(whole), paint)]);
    let rings = filled(Paint::Radial {
        inner: point,
        outer: whole,
        stops: stops.clone(),
    });
    let frames = filled(Paint::Rect {
        inner: point,
        outer: whole,
        stops: stops.clone(),
    });
    let diamond = Path::polygon(&[(50.5, 0.0), (101.0, 50.5), (50.5, 101.0), (0.0, 50.5)]);
    let shaped = filled(Paint::PathGradient {
        outline: diamond,
        centre: (50.5, 50.5),
        stops,
    });
    // Pixel (75, 75) is (25, 25) from the centre: 35.36 of radius 50.5, half
    // way to a side of the frame, and almost on the diamond's edge.
    near(at(&rings, 75, 75)[0], 179, 2);
    near(at(&frames, 75, 75)[0], 126, 2);
    near(at(&shaped, 75, 75)[0], 252, 2);
    for out in [rings, frames, shaped] {
        near(at(&out, 50, 50)[0], 0, 1);
    }
}

#[test]
fn a_pattern_and_a_tile_repeat() {
    let area = Path::rect(rect(0.0, 0.0, 20.0, 2.0));
    let out = painted(vec![fill(
        area.clone(),
        Paint::Pattern {
            rows: [0x80, 0, 0, 0, 0, 0, 0, 0],
            cell: 1.0,
            foreground: Rgba::BLACK,
            background: Rgba::WHITE,
        },
    )]);
    assert_eq!(at(&out, 0, 0)[0], 0);
    assert_eq!(at(&out, 1, 0)[0], 255);
    assert_eq!(at(&out, 8, 0)[0], 0);
    let image = Arc::new(Bitmap {
        width: 2,
        height: 1,
        rgba: vec![255, 0, 0, 255, 0, 0, 255, 255],
    });
    let tile = |mirror_x| {
        painted(vec![fill(
            area.clone(),
            Paint::Tile {
                image: image.clone(),
                placement: Transform {
                    xx: 10.0,
                    yy: 10.0,
                    ..Transform::default()
                },
                mirror_x,
                mirror_y: false,
            },
        )])
    };
    // Pixel 12 is the middle of a copy's first pixel, so nothing is mixed in.
    assert_eq!(at(&tile(false), 12, 0), [255, 0, 0, 255]);
    assert_eq!(at(&tile(true), 12, 0), [0, 0, 255, 255]);
}

#[test]
fn clip_and_opacity_apply_to_the_group_not_each_child() {
    let out = painted(vec![grouped(
        vec![
            square(0.0, 0.0, 10.0, Rgba::BLACK),
            square(5.0, 0.0, 10.0, Rgba::BLACK),
        ],
        0.5,
        BlendMode::Normal,
        Some(Path::rect(rect(0.0, 0.0, 12.0, 10.0))),
        Vec::new(),
    )]);
    near(at(&out, 7, 5)[3], 128, 1);
    near(at(&out, 11, 5)[3], 128, 1);
    assert_eq!(at(&out, 13, 5)[3], 0);
}

#[test]
fn a_blend_mode_mixes_the_group_with_what_is_under_it() {
    let under = square(0.0, 0.0, 4.0, Rgba::opaque(200, 200, 200));
    let over = |blend| {
        let child = square(0.0, 0.0, 4.0, Rgba::opaque(100, 100, 100));
        let out = painted(vec![
            under.clone(),
            grouped(vec![child], 1.0, blend, None, Vec::new()),
        ]);
        at(&out, 1, 1)[0]
    };
    near(over(BlendMode::Normal), 100, 0);
    near(over(BlendMode::Multiply), 78, 1);
    near(over(BlendMode::Screen), 222, 1);
    near(over(BlendMode::Darken), 100, 0);
    near(over(BlendMode::Lighten), 200, 0);
    near(over(BlendMode::Overlay), 188, 1);
}

#[test]
fn a_crop_keeps_part_of_a_picture_and_may_reach_past_it() {
    let image = Arc::new(Bitmap {
        width: 2,
        height: 1,
        rgba: vec![255, 0, 0, 255, 0, 0, 255, 255],
    });
    let placed = |crop, adjust| {
        painted(vec![Step::Image {
            image: image.clone(),
            placement: Transform {
                xx: 20.0,
                yy: 10.0,
                ..Transform::default()
            },
            crop,
            adjust,
        }])
    };
    let whole = placed(Crop::default(), Adjust::default());
    assert_eq!(at(&whole, 1, 5), [255, 0, 0, 255]);
    assert_eq!(at(&whole, 18, 5), [0, 0, 255, 255]);
    let right = placed(
        Crop {
            left: 0.5,
            ..Crop::default()
        },
        Adjust::default(),
    );
    assert_eq!(at(&right, 1, 5), [0, 0, 255, 255]);
    let past = placed(
        Crop {
            left: -1.0,
            ..Crop::default()
        },
        Adjust::default(),
    );
    assert_eq!(at(&past, 5, 5)[3], 0);
    assert_eq!(at(&past, 11, 5), [255, 0, 0, 255]);
    let faded = placed(
        Crop::default(),
        Adjust {
            transparency: 0.5,
            ..Adjust::default()
        },
    );
    near(at(&faded, 1, 5)[3], 128, 1);
}

#[test]
fn glyphs_are_painted_from_the_face_and_turned_about_their_point() {
    let fonts = FontSet::new(Vec::new(), Arc::default());
    let chosen = fonts
        .choose(&FontRequest {
            family: "Calibri",
            bold: false,
            italic: false,
            text: "I",
            language: None,
        })
        .unwrap();
    let face = fonts.face(chosen[0].1).unwrap();
    let (data, index) = face.program();
    let id = kernkraft_font::Program::parse(data, index)
        .unwrap()
        .glyph_by_unicode('I')
        .unwrap();
    let drawn = |turn_about| {
        Layer::new(
            LayerId(1),
            vec![Step::Glyphs {
                face: face.clone(),
                glyphs: vec![Glyph {
                    id,
                    x: 0.0,
                    y: 0.0,
                    size: 100.0,
                    turn_about,
                    text: Default::default(),
                }],
                text: Default::default(),
                paint: Paint::Solid(Rgba::BLACK),
                transform: Transform::default(),
            }],
        )
        .unwrap()
        .bounds
    };
    let upright = drawn(None);
    assert!(upright.y < -50.0 && upright.y + upright.height < 1.0);
    let turned = drawn(Some((0.0, 0.0)));
    assert!(turned.x < -50.0 && turned.x + turned.width < 1.0);
}

struct Random(u64);

impl Random {
    /// A number from 0 to `below`, by the linear congruence of Knuth's MMIX.
    fn below(&mut self, below: f64) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 11) as f64 / (1u64 << 53) as f64 * below
    }
}

fn random_step(random: &mut Random) -> Step {
    let point = |r: &mut Random| (r.below(80.0), r.below(80.0));
    let mut path = Path::new();
    path.move_to(point(random));
    path.line_to(point(random));
    path.cubic_to(point(random), point(random), point(random));
    let black = Paint::Solid(Rgba::BLACK);
    let step = if random.below(1.0) < 0.5 {
        fill(path, black)
    } else {
        let end = LineEnd {
            kind: EndKind::Diamond,
            width: EndSize::Large,
            length: EndSize::Large,
        };
        Step::Stroke {
            path,
            paint: black,
            stroke: Stroke {
                width: 1.0 + random.below(6.0),
                join: Join::Miter { limit: 8.0 },
                cap: Cap::Square,
                head: Some(end),
                tail: Some(end),
                ..Stroke::default()
            },
        }
    };
    let effect = match random.below(5.0) as u32 {
        0 => Effect::Glow {
            radius: random.below(9.0),
            colour: Rgba::BLACK,
        },
        1 => Effect::Blur {
            radius: random.below(9.0),
        },
        2 => Effect::OuterShadow {
            blur: random.below(9.0),
            distance: random.below(30.0),
            direction: random.below(360.0),
            colour: Rgba::BLACK,
            transform: Transform::default(),
        },
        _ => return step,
    };
    with_effect(vec![step], effect)
}

#[test]
fn bounds_contain_every_painted_pixel() {
    let mut random = Random(5);
    for _ in 0..40 {
        let steps = vec![random_step(&mut random), random_step(&mut random)];
        let mut layer = Layer::new(LayerId(1), steps).unwrap();
        let bounds = layer.bounds;
        layer.bounds = rect(-200.0, -200.0, 480.0, 480.0);
        let mut out = Pixels::default();
        cpu_painter()
            .paint(&[layer], 1.0, None, &mut out, &kernkraft_fs::NoProgress)
            .unwrap();
        let columns = bounds.x.floor() as i64..(bounds.x + bounds.width).ceil() as i64;
        let rows = bounds.y.floor() as i64..(bounds.y + bounds.height).ceil() as i64;
        let mut seen = 0;
        for y in -200..280 {
            for x in -200..280 {
                if at(&out, x, y)[3] != 0 {
                    seen += 1;
                    assert!(
                        columns.contains(&x) && rows.contains(&y),
                        "({x}, {y}) is outside {bounds:?}"
                    );
                }
            }
        }
        assert!(seen > 0);
    }
}

#[test]
fn a_moved_picture_is_painted_the_same() {
    let scene = |shift: f64| {
        let shadow = Effect::OuterShadow {
            blur: 20.0,
            distance: 15.0,
            direction: 45.0,
            colour: Rgba::BLACK,
            transform: Transform::default(),
        };
        let disc = fill(
            Path::ellipse(rect(shift, shift, 500.0, 500.0)),
            ramp(Space::Srgb),
        );
        painted(vec![with_effect(vec![disc], shadow)])
    };
    let (first, moved) = (scene(0.0), scene(101.0));
    // Both pictures hold the disc, so that two empty ones do not pass.
    assert_eq!(at(&first, 250, 250)[3], 255);
    for y in (0..540).step_by(3) {
        for x in (200..320).step_by(3) {
            // The gradient stays where it is, so only the coverage and the
            // shadow are compared.
            near(at(&first, x, y)[3], at(&moved, x + 101, y + 101)[3], 1);
        }
    }
}

/// Cancels once it has been asked `after` times.
struct CancelAfter {
    after: usize,
    asked: AtomicUsize,
}

impl Progress for CancelAfter {
    fn report(&self, _done: u64, _total: u64, _stage: &str) {}

    fn is_cancelled(&self) -> bool {
        self.asked.fetch_add(1, Ordering::SeqCst) >= self.after
    }
}

#[test]
fn cancel_stops_before_the_next_step() {
    let squares = (0..4).map(|i| square(f64::from(i) * 10.0, 0.0, 8.0, Rgba::BLACK));
    let layer = Layer::new(LayerId(1), squares.collect()).unwrap();
    let cancel = CancelAfter {
        after: 2,
        asked: AtomicUsize::new(0),
    };
    let mut out = Pixels::default();
    let result = cpu_painter().paint(&[layer], 1.0, None, &mut out, &cancel);
    assert!(matches!(result, Err(SceneError::Cancelled)));
    assert_eq!(cancel.asked.load(Ordering::SeqCst), 3);
    assert_eq!(out, Pixels::default());
}

#[test]
fn what_cannot_be_painted_is_an_error() {
    let layer = Layer::new(LayerId(1), vec![square(0.0, 0.0, 1e6, Rgba::BLACK)]).unwrap();
    let result = cpu_painter().paint(
        &[layer],
        1.0,
        None,
        &mut Pixels::default(),
        &kernkraft_fs::NoProgress,
    );
    assert!(matches!(result, Err(SceneError::TooLarge)));
    let endless = Layer::new(LayerId(1), vec![square(0.0, 0.0, f64::NAN, Rgba::BLACK)]);
    assert!(matches!(endless, Err(SceneError::BadGeometry)));
}

#[test]
fn a_pictures_colours_are_adjusted() {
    let painted_as = |rgb: [u8; 3], adjust| {
        let image = Arc::new(Bitmap {
            width: 1,
            height: 1,
            rgba: vec![rgb[0], rgb[1], rgb[2], 255],
        });
        let out = painted(vec![Step::Image {
            image,
            placement: Transform {
                xx: 4.0,
                yy: 4.0,
                ..Transform::default()
            },
            crop: Crop::default(),
            adjust,
        }]);
        at(&out, 1, 1)
    };
    // The share of red in the lightness of a grey (ITU-R BT.709) is 0.2126.
    let grey = painted_as(
        [255, 0, 0],
        Adjust {
            grey: true,
            ..Adjust::default()
        },
    );
    for channel in &grey[..3] {
        near(*channel, 54, 1);
    }
    let lighter = painted_as(
        [0, 0, 0],
        Adjust {
            brightness: 0.5,
            ..Adjust::default()
        },
    );
    near(lighter[0], 128, 1);
    // Twice as far from the middle: 0.25 below it becomes 0.5 below.
    let harder = painted_as(
        [64, 192, 128],
        Adjust {
            contrast: 1.0,
            ..Adjust::default()
        },
    );
    near(harder[0], 0, 1);
    near(harder[1], 255, 1);
    near(harder[2], 128, 2);
}

#[test]
fn overlapping_parts_of_a_line_are_painted_once() {
    let mut path = Path::new();
    path.move_to((0.0, 20.0));
    path.line_to((100.0, 20.0));
    let end = LineEnd {
        kind: EndKind::Oval,
        width: EndSize::Medium,
        length: EndSize::Medium,
    };
    let out = painted(vec![Step::Stroke {
        path,
        paint: Paint::Solid(Rgba {
            a: 128,
            ..Rgba::BLACK
        }),
        stroke: Stroke {
            width: 4.0,
            tail: Some(end),
            ..Stroke::default()
        },
    }]);
    // The line runs into the middle of its end.
    assert_eq!(at(&out, 97, 20)[3], 128);
    assert_eq!(at(&out, 50, 20)[3], 128);
    assert_eq!(at(&out, 103, 20)[3], 128);
}

#[test]
fn a_shaped_gradient_is_placed_as_its_shape_at_any_scale() {
    let whole = rect(10.0, 20.0, 101.0, 101.0);
    let out = painted_at(
        vec![fill(
            Path::rect(whole),
            Paint::Rect {
                inner: rect(60.5, 70.5, 0.0, 0.0),
                outer: whole,
                stops: black_to_white(Space::Srgb),
            },
        )],
        2.0,
    );
    // Pixel (171, 191) is at (85.75, 95.75) of the layer: half way out.
    near(at(&out, 171, 191)[0], 128, 2);
    near(at(&out, 121, 141)[0], 0, 2);
}

#[test]
fn skia_reads_no_font() {
    let fonts = FontSet::new(Vec::new(), Arc::default());
    let chosen = fonts
        .choose(&FontRequest {
            family: "Calibri",
            bold: false,
            italic: false,
            text: "Kern",
            language: None,
        })
        .unwrap();
    let face = fonts.face(chosen[0].1).unwrap();
    let (data, index) = face.program();
    let program = kernkraft_font::Program::parse(data, index).unwrap();
    let glyphs = "Kern".chars().zip(0..).map(|(letter, place)| Glyph {
        id: program.glyph_by_unicode(letter).unwrap(),
        x: f64::from(place) * 30.0,
        y: 40.0,
        size: 40.0,
        turn_about: None,
        text: Default::default(),
    });
    let out = painted(vec![Step::Glyphs {
        face: face.clone(),
        glyphs: glyphs.collect(),
        text: Default::default(),
        paint: Paint::Solid(Rgba::BLACK),
        transform: Transform::default(),
    }]);
    assert!(out.data.iter().any(|&v| v > 0));
    // Glyphs that Skia draws from a font are held in its font cache.
    assert_eq!(skia_safe::graphics::font_cache_used(), 0);
}

/// Every kind of effect on shapes and words that cross one another, so that a
/// cut through them cuts blurs, gradients and overlaps.
fn busy() -> Layer {
    Layer::new(LayerId(1), busy_steps()).unwrap()
}

/// Straight edges at odd places, a gradient and a picture, all crossing.
fn straight() -> Layer {
    let picture = Step::Image {
        image: Arc::new(Bitmap {
            width: 4,
            height: 4,
            rgba: (0..16u8)
                .flat_map(|i| [i * 16, 255 - i * 16, 90, 255])
                .collect(),
        }),
        placement: Transform {
            xx: 60.0,
            x0: 20.3,
            yy: 50.0,
            y0: 30.6,
            ..Transform::default()
        },
        crop: Crop::default(),
        adjust: Adjust::default(),
    };
    let steps = vec![
        fill(Path::rect(rect(3.2, 4.7, 90.5, 40.1)), ramp(Space::Srgb)),
        picture,
        square(41.5, 17.25, 55.0, RED),
    ];
    Layer::new(LayerId(1), steps).unwrap()
}

#[test]
fn an_area_has_the_same_pixels_as_that_part_of_the_whole() {
    let layer = straight();
    for scale in [1.0, 2.5] {
        let whole = painted_part(&mut cpu_painter(), &layer, scale, None);
        for area in [
            rect(0.0, 0.0, 40.0, 30.0),
            rect(33.3, 21.7, 55.5, 47.1),
            rect(70.0, 50.0, 500.0, 500.0),
        ] {
            let part = painted_part(&mut cpu_painter(), &layer, scale, Some(area));
            assert!(!part.data.is_empty());
            is_part_of(&part, &whole);
        }
    }
}

/// Skia's rasteriser cuts a curve at the edge of what it paints and divides
/// what is left anew, so an edge pixel of a part may differ from the whole's.
/// The difference is held to what the CPU and the GPU are allowed.
#[test]
fn an_area_of_curves_and_effects_is_that_part_of_the_whole_within_tolerance() {
    let layer = busy();
    for scale in [1.0, 2.5] {
        let whole = painted_part(&mut cpu_painter(), &layer, scale, None);
        for area in [
            rect(0.0, 0.0, 40.0, 30.0),
            rect(33.3, 21.7, 55.5, 47.1),
            rect(70.0, 50.0, 500.0, 500.0),
        ] {
            let part = painted_part(&mut cpu_painter(), &layer, scale, Some(area));
            assert!(!part.data.is_empty());
            is_near_part_of(&part, &whole);
        }
    }
}

#[test]
fn an_area_off_the_picture_paints_nothing() {
    let layer = busy();
    let out = painted_part(
        &mut cpu_painter(),
        &layer,
        1.0,
        Some(rect(9000.0, 0.0, 10.0, 10.0)),
    );
    assert_eq!(out, Pixels::default());
}

#[test]
fn an_area_of_a_layer_too_large_to_paint_whole_is_painted() {
    let layer = Layer::new(LayerId(1), vec![square(0.0, 0.0, 1e6, Rgba::BLACK)]).unwrap();
    let out = painted_part(
        &mut cpu_painter(),
        &layer,
        1.0,
        Some(rect(500.0, 500.0, 4.0, 4.0)),
    );
    assert_eq!((out.left, out.top, out.width, out.height), (500, 500, 4, 4));
    assert_eq!(out.data, [0, 0, 0, 255].repeat(16));
}

#[test]
fn an_area_that_is_not_a_rectangle_is_an_error() {
    for area in [rect(0.0, 0.0, f64::NAN, 1.0), rect(0.0, 0.0, -1.0, 1.0)] {
        let result = cpu_painter().paint(
            &[busy()],
            1.0,
            Some(area),
            &mut Pixels::default(),
            &kernkraft_fs::NoProgress,
        );
        assert!(matches!(result, Err(SceneError::BadGeometry)));
    }
}

#[test]
fn several_layers_paint_as_one_picture() {
    let under = Layer::new(LayerId(1), vec![square(0.0, 0.0, 10.0, RED)]).unwrap();
    let over = Layer::new(LayerId(2), vec![square(5.0, 5.0, 20.0, BLUE)]).unwrap();
    let empty = Layer::new(LayerId(3), Vec::new()).unwrap();
    let mut out = Pixels::default();
    cpu_painter()
        .paint(
            &[empty, under, over],
            1.0,
            None,
            &mut out,
            &kernkraft_fs::NoProgress,
        )
        .unwrap();
    assert_eq!((out.left, out.top, out.width, out.height), (0, 0, 25, 25));
    assert_eq!(at(&out, 2, 2), [255, 0, 0, 255]);
    assert_eq!(at(&out, 7, 7), [0, 0, 255, 255]);
    assert_eq!(at(&out, 20, 20), [0, 0, 255, 255]);
    assert_eq!(at(&out, 20, 2), [0; 4]);
}

#[test]
fn a_blend_in_a_later_layer_meets_the_layers_under_it() {
    let under = Layer::new(LayerId(1), vec![square(0.0, 0.0, 10.0, RED)]).unwrap();
    let blue = vec![square(0.0, 0.0, 10.0, BLUE)];
    let over = grouped(blue, 1.0, BlendMode::Screen, None, Vec::new());
    let over = Layer::new(LayerId(2), vec![over]).unwrap();
    let mut out = Pixels::default();
    cpu_painter()
        .paint(
            &[under, over],
            1.0,
            None,
            &mut out,
            &kernkraft_fs::NoProgress,
        )
        .unwrap();
    assert_eq!(at(&out, 5, 5), [255, 0, 255, 255]);
}

#[test]
fn no_layers_paint_nothing() {
    let mut out = Pixels::default();
    cpu_painter()
        .paint(&[], 1.0, None, &mut out, &kernkraft_fs::NoProgress)
        .unwrap();
    assert_eq!(out, Pixels::default());
}
