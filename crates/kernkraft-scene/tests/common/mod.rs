// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Scenes and pixel reads the tests share.

#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use kernkraft_fs::NoProgress;
use kernkraft_scene::{
    BlendMode, Effect, Fade, FillRule, Layer, LayerId, Paint, Painter, PainterOptions, Path,
    Pixels, Rect, Rgba, Space, Step, Stops, Transform,
};

pub fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

pub fn fill(path: Path, paint: Paint) -> Step {
    Step::Fill {
        path,
        paint,
        rule: FillRule::NonZero,
    }
}

pub fn square(x: f64, y: f64, side: f64, colour: Rgba) -> Step {
    fill(Path::rect(rect(x, y, side, side)), Paint::Solid(colour))
}

pub fn group(steps: Vec<Step>) -> Step {
    grouped(steps, 1.0, BlendMode::Normal, None, Vec::new())
}

pub fn with_effect(steps: Vec<Step>, effect: Effect) -> Step {
    grouped(steps, 1.0, BlendMode::Normal, None, vec![effect])
}

pub fn grouped(
    steps: Vec<Step>,
    opacity: f64,
    blend: BlendMode,
    clip: Option<Path>,
    effects: Vec<Effect>,
) -> Step {
    Step::Group {
        steps,
        opacity,
        blend,
        clip,
        effects,
    }
}

/// A painter on the CPU, whatever this machine has: it takes a GPU only with
/// a state folder it can write to, and nothing can be made under a device
/// file. The tests' expected values are for the CPU.
pub fn cpu_painter() -> Painter {
    Painter::new(PainterOptions {
        state_dir: "/dev/null/painter".into(),
        cache_bytes: 0,
        allow_software_gpu: false,
    })
}

pub fn painted(steps: Vec<Step>) -> Pixels {
    painted_at(steps, 1.0)
}

pub fn painted_at(steps: Vec<Step>, scale: f64) -> Pixels {
    let layer = Layer::new(LayerId(1), steps).unwrap();
    let mut out = Pixels::default();
    cpu_painter()
        .paint(&[layer], scale, None, &mut out, &NoProgress)
        .unwrap();
    out
}

/// The pixel at `(x, y)` of the scaled layer space.
pub fn at(pixels: &Pixels, x: i64, y: i64) -> [u8; 4] {
    let (column, row) = (x - pixels.left, y - pixels.top);
    if column < 0 || row < 0 || column >= i64::from(pixels.width) || row >= i64::from(pixels.height)
    {
        return [0; 4];
    }
    let start = (row as usize * pixels.width as usize + column as usize) * 4;
    pixels.data[start..start + 4].try_into().unwrap()
}

pub fn near(value: u8, expected: u8, by: u8) {
    assert!(
        value.abs_diff(expected) <= by,
        "{value} is not within {by} of {expected}"
    );
}

pub fn painted_part(
    painter: &mut Painter,
    layer: &Layer,
    scale: f64,
    area: Option<Rect>,
) -> Pixels {
    let mut out = Pixels::default();
    painter
        .paint(
            std::slice::from_ref(layer),
            scale,
            area,
            &mut out,
            &NoProgress,
        )
        .unwrap();
    out
}

/// The pixels of `part` with the whole's pixels at the same places.
fn beside<'a>(
    part: &'a Pixels,
    whole: &'a Pixels,
) -> impl Iterator<Item = ([u8; 4], [u8; 4])> + 'a {
    let inside = part.left >= whole.left
        && part.top >= whole.top
        && part.left + i64::from(part.width) <= whole.left + i64::from(whole.width)
        && part.top + i64::from(part.height) <= whole.top + i64::from(whole.height);
    assert!(inside, "the part reaches past the whole");
    (0..i64::from(part.height)).flat_map(move |row| {
        (0..i64::from(part.width)).map(move |column| {
            let (x, y) = (part.left + column, part.top + row);
            (at(part, x, y), at(whole, x, y))
        })
    })
}

/// That every pixel of `part` is the whole's pixel at the same place.
pub fn is_part_of(part: &Pixels, whole: &Pixels) {
    let other = beside(part, whole).filter(|(a, b)| a != b).count();
    assert_eq!(other, 0, "{other} pixels differ");
}

/// That `part` is the whole's pixels within the painter's tolerance: at most
/// 1 % of them more than 32 of 255 away, and 3 on average.
pub fn is_near_part_of(part: &Pixels, whole: &Pixels) {
    let (mut far, mut total, mut pixels) = (0u64, 0u64, 0u64);
    for (a, b) in beside(part, whole) {
        let apart = a.iter().zip(b).map(|(a, b)| a.abs_diff(b));
        total += apart.clone().map(u64::from).sum::<u64>();
        far += u64::from(apart.max().unwrap_or(0) > 32);
        pixels += 1;
    }
    let share = far as f64 / pixels as f64;
    let mean = total as f64 / (pixels * 4) as f64;
    assert!(share <= 0.01, "{share} of the pixels differ by far");
    assert!(mean <= 3.0, "the mean difference is {mean}");
}

/// Shapes under every effect, overlapping.
pub fn busy_steps() -> Vec<Step> {
    let colour = |a| Rgba {
        r: 30,
        g: 60,
        b: 120,
        a,
    };
    let shadow = Effect::OuterShadow {
        blur: 14.0,
        distance: 6.0,
        direction: 45.0,
        colour: colour(160),
        transform: Transform::default(),
    };
    let reflection = Effect::Reflection {
        blur: 3.0,
        distance: 1.0,
        direction: 90.0,
        transform: Transform {
            yy: -1.0,
            y0: 80.0,
            ..Transform::default()
        },
        fade: Fade {
            from: (0.0, 40.0),
            to: (0.0, 80.0),
            start_alpha: 0.6,
            start: 0.0,
            end_alpha: 0.0,
            end: 1.0,
        },
    };
    let glow = Effect::Glow {
        radius: 9.0,
        colour: colour(200),
    };
    let inner = Effect::InnerShadow {
        blur: 8.0,
        distance: 4.0,
        direction: 90.0,
        colour: colour(220),
    };
    let ramp = Paint::Linear {
        from: (0.0, 0.0),
        to: (120.0, 90.0),
        stops: Stops {
            list: vec![
                (0.0, Rgba::opaque(240, 200, 40)),
                (1.0, Rgba::opaque(200, 30, 90)),
            ],
            space: Space::Srgb,
        },
    };
    let shape = |x: f64, y: f64| fill(Path::ellipse(rect(x, y, 50.0, 38.0)), ramp.clone());
    vec![
        grouped(
            vec![shape(5.0, 5.0)],
            1.0,
            BlendMode::Normal,
            None,
            vec![shadow, reflection],
        ),
        grouped(
            vec![shape(45.0, 20.0)],
            0.8,
            BlendMode::Multiply,
            None,
            vec![glow, Effect::SoftEdge { radius: 7.0 }],
        ),
        grouped(
            vec![shape(25.0, 40.0)],
            1.0,
            BlendMode::Normal,
            None,
            vec![inner, Effect::Blur { radius: 2.0 }],
        ),
        fill(
            Path::ellipse(rect(60.0, 45.0, 45.0, 45.0)),
            Paint::Solid(colour(120)),
        ),
    ]
}
