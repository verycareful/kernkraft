// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Drawing steps part of the way from one list to another. Two lists blend
//! where they draw the same kinds of thing in the same order; where they do
//! not, the answer is `None` and the caller fades between them.

use std::sync::Arc;

use kernkraft_scene::{
    Adjust, Crop, Effect, Fade, Glyph, Paint, Path, Rect, Rgba, Segment, Step, Stops, Stroke,
    Transform,
};

pub(super) fn number(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

pub(super) fn point(a: (f64, f64), b: (f64, f64), t: f64) -> (f64, f64) {
    (number(a.0, b.0, t), number(a.1, b.1, t))
}

pub(super) fn rect(a: Rect, b: Rect, t: f64) -> Rect {
    Rect {
        x: number(a.x, b.x, t),
        y: number(a.y, b.y, t),
        width: number(a.width, b.width, t),
        height: number(a.height, b.height, t),
    }
}

pub(super) fn transform(a: &Transform, b: &Transform, t: f64) -> Transform {
    Transform {
        xx: number(a.xx, b.xx, t),
        xy: number(a.xy, b.xy, t),
        x0: number(a.x0, b.x0, t),
        yx: number(a.yx, b.yx, t),
        yy: number(a.yy, b.yy, t),
        y0: number(a.y0, b.y0, t),
    }
}

fn colour(a: Rgba, b: Rgba, t: f64) -> Rgba {
    // Both ends are bytes, so what lies between them is one too.
    let channel = |a: u8, b: u8| number(f64::from(a), f64::from(b), t).round() as u8;
    Rgba {
        r: channel(a.r, b.r),
        g: channel(a.g, b.g),
        b: channel(a.b, b.b),
        a: channel(a.a, b.a),
    }
}

fn path(a: &Path, b: &Path, t: f64) -> Option<Path> {
    if a.segments.len() != b.segments.len() {
        return None;
    }
    let segments = a
        .segments
        .iter()
        .zip(&b.segments)
        .map(|pair| {
            Some(match pair {
                (Segment::MoveTo(a), Segment::MoveTo(b)) => Segment::MoveTo(point(*a, *b, t)),
                (Segment::LineTo(a), Segment::LineTo(b)) => Segment::LineTo(point(*a, *b, t)),
                (Segment::QuadTo(a, c), Segment::QuadTo(b, d)) => {
                    Segment::QuadTo(point(*a, *b, t), point(*c, *d, t))
                }
                (Segment::CubicTo(a, c, e), Segment::CubicTo(b, d, f)) => {
                    Segment::CubicTo(point(*a, *b, t), point(*c, *d, t), point(*e, *f, t))
                }
                (Segment::Close, Segment::Close) => Segment::Close,
                _ => return None,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Path { segments })
}

fn stops(a: &Stops, b: &Stops, t: f64) -> Option<Stops> {
    (a.list.len() == b.list.len() && a.space == b.space).then(|| Stops {
        list: a
            .list
            .iter()
            .zip(&b.list)
            .map(|(a, b)| (number(a.0, b.0, t), colour(a.1, b.1, t)))
            .collect(),
        space: a.space,
    })
}

/// A solid colour as a gradient of one colour, so that it blends into one.
fn flat(colour: Rgba, like: &Stops) -> Stops {
    Stops {
        list: like.list.iter().map(|&(at, _)| (at, colour)).collect(),
        space: like.space,
    }
}

pub(super) fn paint(a: &Paint, b: &Paint, t: f64) -> Option<Paint> {
    Some(match (a, b) {
        (Paint::Solid(a), Paint::Solid(b)) => Paint::Solid(colour(*a, *b, t)),
        (
            Paint::Linear { from, to, stops: s },
            Paint::Linear {
                from: from2,
                to: to2,
                stops: s2,
            },
        ) => Paint::Linear {
            from: point(*from, *from2, t),
            to: point(*to, *to2, t),
            stops: stops(s, s2, t)?,
        },
        (Paint::Solid(a), Paint::Linear { from, to, stops: s }) => Paint::Linear {
            from: *from,
            to: *to,
            stops: stops(&flat(*a, s), s, t)?,
        },
        (Paint::Linear { from, to, stops: s }, Paint::Solid(b)) => Paint::Linear {
            from: *from,
            to: *to,
            stops: stops(s, &flat(*b, s), t)?,
        },
        (
            Paint::Radial {
                inner,
                outer,
                stops: s,
            },
            Paint::Radial {
                inner: inner2,
                outer: outer2,
                stops: s2,
            },
        ) => Paint::Radial {
            inner: rect(*inner, *inner2, t),
            outer: rect(*outer, *outer2, t),
            stops: stops(s, s2, t)?,
        },
        (
            Paint::Rect {
                inner,
                outer,
                stops: s,
            },
            Paint::Rect {
                inner: inner2,
                outer: outer2,
                stops: s2,
            },
        ) => Paint::Rect {
            inner: rect(*inner, *inner2, t),
            outer: rect(*outer, *outer2, t),
            stops: stops(s, s2, t)?,
        },
        (
            Paint::PathGradient {
                outline,
                centre,
                stops: s,
            },
            Paint::PathGradient {
                outline: outline2,
                centre: centre2,
                stops: s2,
            },
        ) => Paint::PathGradient {
            outline: path(outline, outline2, t)?,
            centre: point(*centre, *centre2, t),
            stops: stops(s, s2, t)?,
        },
        (
            Paint::Pattern {
                rows,
                cell,
                foreground,
                background,
            },
            Paint::Pattern {
                rows: rows2,
                cell: cell2,
                foreground: foreground2,
                background: background2,
            },
        ) if rows == rows2 => Paint::Pattern {
            rows: *rows,
            cell: number(*cell, *cell2, t),
            foreground: colour(*foreground, *foreground2, t),
            background: colour(*background, *background2, t),
        },
        (
            Paint::Tile {
                image,
                placement,
                mirror_x,
                mirror_y,
            },
            Paint::Tile {
                image: image2,
                placement: placement2,
                mirror_x: x2,
                mirror_y: y2,
            },
        ) if same(image, image2) && mirror_x == x2 && mirror_y == y2 => Paint::Tile {
            image: Arc::clone(image),
            placement: transform(placement, placement2, t),
            mirror_x: *mirror_x,
            mirror_y: *mirror_y,
        },
        _ => return None,
    })
}

/// Whether two pictures show the same thing.
pub(super) fn same(a: &Arc<kernkraft_scene::Bitmap>, b: &Arc<kernkraft_scene::Bitmap>) -> bool {
    Arc::ptr_eq(a, b) || a == b
}

fn stroke(a: &Stroke, b: &Stroke, t: f64) -> Option<Stroke> {
    let alike = a.cap == b.cap
        && a.join == b.join
        && a.dash == b.dash
        && a.compound == b.compound
        && a.head == b.head
        && a.tail == b.tail;
    alike.then(|| Stroke {
        width: number(a.width, b.width, t),
        ..a.clone()
    })
}

fn crop(a: Crop, b: Crop, t: f64) -> Crop {
    Crop {
        left: number(a.left, b.left, t),
        top: number(a.top, b.top, t),
        right: number(a.right, b.right, t),
        bottom: number(a.bottom, b.bottom, t),
    }
}

fn adjust(a: Adjust, b: Adjust, t: f64) -> Adjust {
    Adjust {
        brightness: number(a.brightness, b.brightness, t),
        contrast: number(a.contrast, b.contrast, t),
        transparency: number(a.transparency, b.transparency, t),
        grey: if t < 0.5 { a.grey } else { b.grey },
    }
}

fn fade(a: Fade, b: Fade, t: f64) -> Fade {
    Fade {
        from: point(a.from, b.from, t),
        to: point(a.to, b.to, t),
        start_alpha: number(a.start_alpha, b.start_alpha, t),
        start: number(a.start, b.start, t),
        end_alpha: number(a.end_alpha, b.end_alpha, t),
        end: number(a.end, b.end, t),
    }
}

fn effect(a: &Effect, b: &Effect, t: f64) -> Option<Effect> {
    use Effect as E;
    let n = |a: &f64, b: &f64| number(*a, *b, t);
    let c = |a: &Rgba, b: &Rgba| colour(*a, *b, t);
    Some(match (a, b) {
        (
            E::OuterShadow {
                blur,
                distance,
                direction,
                colour: k,
                transform: m,
            },
            E::OuterShadow {
                blur: blur2,
                distance: distance2,
                direction: direction2,
                colour: k2,
                transform: m2,
            },
        ) => E::OuterShadow {
            blur: n(blur, blur2),
            distance: n(distance, distance2),
            direction: n(direction, direction2),
            colour: c(k, k2),
            transform: transform(m, m2, t),
        },
        (
            E::InnerShadow {
                blur,
                distance,
                direction,
                colour: k,
            },
            E::InnerShadow {
                blur: blur2,
                distance: distance2,
                direction: direction2,
                colour: k2,
            },
        ) => E::InnerShadow {
            blur: n(blur, blur2),
            distance: n(distance, distance2),
            direction: n(direction, direction2),
            colour: c(k, k2),
        },
        (
            E::Glow { radius, colour: k },
            E::Glow {
                radius: radius2,
                colour: k2,
            },
        ) => E::Glow {
            radius: n(radius, radius2),
            colour: c(k, k2),
        },
        (E::SoftEdge { radius }, E::SoftEdge { radius: radius2 }) => E::SoftEdge {
            radius: n(radius, radius2),
        },
        (
            E::Reflection {
                blur,
                distance,
                direction,
                transform: m,
                fade: f,
            },
            E::Reflection {
                blur: blur2,
                distance: distance2,
                direction: direction2,
                transform: m2,
                fade: f2,
            },
        ) => E::Reflection {
            blur: n(blur, blur2),
            distance: n(distance, distance2),
            direction: n(direction, direction2),
            transform: transform(m, m2, t),
            fade: fade(*f, *f2, t),
        },
        (E::Blur { radius }, E::Blur { radius: radius2 }) => E::Blur {
            radius: n(radius, radius2),
        },
        _ => return None,
    })
}

pub(super) fn glyph(a: &Glyph, b: &Glyph, t: f64) -> Glyph {
    Glyph {
        id: a.id,
        x: number(a.x, b.x, t),
        y: number(a.y, b.y, t),
        text: a.text,
        size: number(a.size, b.size, t),
        turn_about: match (a.turn_about, b.turn_about) {
            (Some(a), Some(b)) => Some(point(a, b, t)),
            (a, b) => {
                if t < 0.5 {
                    a
                } else {
                    b
                }
            }
        },
    }
}

fn step(a: &Step, b: &Step, t: f64) -> Option<Step> {
    Some(match (a, b) {
        (
            Step::Fill {
                path: p,
                paint: k,
                rule,
            },
            Step::Fill {
                path: p2,
                paint: k2,
                rule: rule2,
            },
        ) if rule == rule2 => Step::Fill {
            path: path(p, p2, t)?,
            paint: paint(k, k2, t)?,
            rule: *rule,
        },
        (
            Step::Stroke {
                path: p,
                paint: k,
                stroke: s,
            },
            Step::Stroke {
                path: p2,
                paint: k2,
                stroke: s2,
            },
        ) => Step::Stroke {
            path: path(p, p2, t)?,
            paint: paint(k, k2, t)?,
            stroke: stroke(s, s2, t)?,
        },
        (
            Step::Glyphs {
                face,
                glyphs,
                text,
                paint: k,
                transform: m,
            },
            Step::Glyphs {
                face: face2,
                glyphs: glyphs2,
                paint: k2,
                transform: m2,
                ..
            },
        ) if Arc::ptr_eq(face, face2)
            && glyphs.len() == glyphs2.len()
            && glyphs.iter().zip(glyphs2).all(|(a, b)| a.id == b.id) =>
        {
            Step::Glyphs {
                face: Arc::clone(face),
                glyphs: glyphs
                    .iter()
                    .zip(glyphs2)
                    .map(|(a, b)| glyph(a, b, t))
                    .collect(),
                text: Arc::clone(text),
                paint: paint(k, k2, t)?,
                transform: transform(m, m2, t),
            }
        }
        (
            Step::Image {
                image,
                placement,
                crop: c,
                adjust: j,
            },
            Step::Image {
                image: image2,
                placement: placement2,
                crop: c2,
                adjust: j2,
            },
        ) if same(image, image2) => Step::Image {
            image: Arc::clone(image),
            placement: transform(placement, placement2, t),
            crop: crop(*c, *c2, t),
            adjust: adjust(*j, *j2, t),
        },
        (
            Step::Group {
                steps: s,
                opacity,
                blend,
                clip,
                effects,
            },
            Step::Group {
                steps: s2,
                opacity: opacity2,
                blend: blend2,
                clip: clip2,
                effects: effects2,
            },
        ) if blend == blend2 && effects.len() == effects2.len() => Step::Group {
            steps: steps(s, s2, t)?,
            opacity: number(*opacity, *opacity2, t),
            blend: *blend,
            clip: match (clip, clip2) {
                (Some(a), Some(b)) => Some(path(a, b, t)?),
                (None, None) => None,
                _ => return None,
            },
            effects: effects
                .iter()
                .zip(effects2)
                .map(|(a, b)| effect(a, b, t))
                .collect::<Option<Vec<_>>>()?,
        },
        _ => return None,
    })
}

/// The steps `t` of the way from `a` to `b`. At 0 and 1 they are `a`'s and
/// `b`'s own.
pub(super) fn steps(a: &[Step], b: &[Step], t: f64) -> Option<Vec<Step>> {
    if a.len() != b.len() {
        return None;
    }
    let between = a
        .iter()
        .zip(b)
        .map(|(a, b)| step(a, b, t))
        .collect::<Option<Vec<_>>>()?;
    Some(match t {
        t if t <= 0.0 => a.to_vec(),
        t if t >= 1.0 => b.to_vec(),
        _ => between,
    })
}
