// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Drawing steps in greys, for paper printed without colour.

use std::sync::Arc;

use kernkraft_scene::{Bitmap, Effect, Paint, Rgba, Step, Stops};

/// The shares of red, green and blue in a grey (Rec. ITU-R BT.709).
const LUMA: [f64; 3] = [0.2126, 0.7152, 0.0722];

fn colour(c: Rgba) -> Rgba {
    let grey = (LUMA[0] * f64::from(c.r) + LUMA[1] * f64::from(c.g) + LUMA[2] * f64::from(c.b))
        .round() as u8;
    Rgba {
        r: grey,
        g: grey,
        b: grey,
        a: c.a,
    }
}

fn stops(mut stops: Stops) -> Stops {
    for stop in &mut stops.list {
        stop.1 = colour(stop.1);
    }
    stops
}

fn paint(paint: Paint) -> Paint {
    match paint {
        Paint::Solid(c) => Paint::Solid(colour(c)),
        Paint::Linear { from, to, stops: s } => Paint::Linear {
            from,
            to,
            stops: stops(s),
        },
        Paint::Radial {
            inner,
            outer,
            stops: s,
        } => Paint::Radial {
            inner,
            outer,
            stops: stops(s),
        },
        Paint::Rect {
            inner,
            outer,
            stops: s,
        } => Paint::Rect {
            inner,
            outer,
            stops: stops(s),
        },
        Paint::PathGradient {
            outline,
            centre,
            stops: s,
        } => Paint::PathGradient {
            outline,
            centre,
            stops: stops(s),
        },
        Paint::Pattern {
            rows,
            cell,
            foreground,
            background,
        } => Paint::Pattern {
            rows,
            cell,
            foreground: colour(foreground),
            background: colour(background),
        },
        Paint::Tile {
            image,
            placement,
            mirror_x,
            mirror_y,
        } => {
            let rgba = image
                .rgba
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|&[r, g, b, a]| {
                    let c = colour(Rgba { r, g, b, a });
                    [c.r, c.g, c.b, c.a]
                })
                .collect();
            Paint::Tile {
                image: Arc::new(Bitmap {
                    width: image.width,
                    height: image.height,
                    rgba,
                }),
                placement,
                mirror_x,
                mirror_y,
            }
        }
    }
}

fn effect(mut effect: Effect) -> Effect {
    match &mut effect {
        Effect::OuterShadow { colour: c, .. }
        | Effect::InnerShadow { colour: c, .. }
        | Effect::Glow { colour: c, .. } => *c = colour(*c),
        Effect::SoftEdge { .. } | Effect::Reflection { .. } | Effect::Blur { .. } => {}
    }
    effect
}

pub(super) fn steps(list: Vec<Step>) -> Vec<Step> {
    list.into_iter()
        .map(|step| match step {
            Step::Fill {
                path,
                paint: p,
                rule,
            } => Step::Fill {
                path,
                paint: paint(p),
                rule,
            },
            Step::Stroke {
                path,
                paint: p,
                stroke,
            } => Step::Stroke {
                path,
                paint: paint(p),
                stroke,
            },
            Step::Glyphs {
                face,
                glyphs,
                text,
                paint: p,
                transform,
            } => Step::Glyphs {
                face,
                glyphs,
                text,
                paint: paint(p),
                transform,
            },
            Step::Image {
                image,
                placement,
                crop,
                mut adjust,
            } => {
                adjust.grey = true;
                Step::Image {
                    image,
                    placement,
                    crop,
                    adjust,
                }
            }
            Step::Group {
                steps: inner,
                opacity,
                blend,
                clip,
                effects,
            } => Step::Group {
                steps: steps(inner),
                opacity,
                blend,
                clip,
                effects: effects.into_iter().map(effect).collect(),
            },
        })
        .collect()
}
