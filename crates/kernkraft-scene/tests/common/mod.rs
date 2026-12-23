// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Scenes and pixel reads the tests share.

#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use kernkraft_fs::NoProgress;
use kernkraft_scene::{
    BlendMode, Effect, FillRule, Layer, LayerId, Paint, Painter, PainterOptions, Path, Pixels,
    Rect, Rgba, Step,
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
        .paint(&layer, scale, &mut out, &NoProgress)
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
