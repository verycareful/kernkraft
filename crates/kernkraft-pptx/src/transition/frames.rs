// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)
//! Where the pieces of the two slides are drawn during a transition. Places
//! are fractions of the slide, so (0, 0) is its top left and (1, 1) its
//! bottom right.

use std::f64::consts::{FRAC_PI_2, PI, TAU};

use super::{Transition, TransitionKind};

/// Which slide's picture a piece is cut from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// The slide being left.
    From,
    /// The slide arriving.
    To,
}

/// A corner of a piece: the point of the slide's picture and where it is
/// drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Vertex {
    pub source: (f64, f64),
    pub at: (f64, f64),
}

/// A convex polygon of one slide's picture, drawn as a fan of triangles.
#[derive(Debug, Clone, PartialEq)]
pub struct Piece {
    pub side: Side,
    pub vertices: Vec<Vertex>,
    pub opacity: f64,
    /// How far the piece is darkened, as a face turned from the light is.
    pub shade: f64,
}

/// One moment of a transition: the pieces in the order they are painted,
/// over black, and a white veil over them all.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TransitionFrame {
    pub pieces: Vec<Piece>,
    pub flash: f64,
}

type Point = (f64, f64);

/// The eye's distance from the slide in slide widths, which sets how strongly
/// the turning kinds are foreshortened.
const EYE: f64 = 2.5;

/// Strips a turning or bending face is cut into, so that drawing it with flat
/// triangles shows no bend in its lines.
const FACETS: u32 = 16;

/// Bars, tiles and the like across a slide. The counts are chosen to look as
/// PowerPoint's do.
const BARS: u32 = 8;
const RANDOM_BARS: u32 = 64;
const COLUMNS: u32 = 16;
const ROWS: u32 = 9;

/// Straight pieces to a full turn of a circle.
const ARC: u32 = 72;

const WHOLE: [Point; 4] = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)];

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> [Point; 4] {
    [(x0, y0), (x1, y0), (x1, y1), (x0, y1)]
}

/// A polygon of a slide's picture with each corner drawn where `map` says.
fn piece(side: Side, shape: &[Point], map: impl Fn(Point) -> Point) -> Piece {
    Piece {
        side,
        vertices: shape
            .iter()
            .map(|&p| Vertex {
                source: p,
                at: map(p),
            })
            .collect(),
        opacity: 1.0,
        shade: 0.0,
    }
}

fn still(side: Side) -> Piece {
    piece(side, &WHOLE, |p| p)
}

fn faded(mut piece: Piece, opacity: f64) -> Piece {
    piece.opacity = opacity.clamp(0.0, 1.0);
    piece
}

fn moved(side: Side, shape: &[Point], by: Point) -> Piece {
    piece(side, shape, |p| (p.0 + by.0, p.1 + by.1))
}

fn scaled(side: Side, shape: &[Point], about: Point, factor: f64) -> Piece {
    piece(side, shape, |p| {
        (
            about.0 + (p.0 - about.0) * factor,
            about.1 + (p.1 - about.1) * factor,
        )
    })
}

fn spun(side: Side, shape: &[Point], about: Point, angle: f64, factor: f64, by: Point) -> Piece {
    let (sin, cos) = angle.sin_cos();
    piece(side, shape, |p| {
        let (x, y) = ((p.0 - about.0) * factor, (p.1 - about.1) * factor);
        (
            about.0 + x * cos - y * sin + by.0,
            about.1 + x * sin + y * cos + by.1,
        )
    })
}

/// The step `dir` moves things by; the diagonals move both ways.
fn heading(direction: &str, unwritten: &str) -> Point {
    let direction = if direction.is_empty() {
        unwritten
    } else {
        direction
    };
    let x = if direction.contains('l') {
        -1.0
    } else if direction.contains('r') {
        1.0
    } else {
        0.0
    };
    let y = if direction.contains('u') {
        -1.0
    } else if direction.contains('d') {
        1.0
    } else {
        0.0
    };
    (x, y)
}

/// Where a point in space is seen on the slide; `z` is behind it.
fn project(x: f64, y: f64, z: f64) -> Point {
    let near = EYE / (EYE + z);
    (0.5 + (x - 0.5) * near, 0.5 + (y - 0.5) * near)
}

/// A slide as a face turned about a line, seen with perspective. `turn` maps
/// a place across the face (along `upright`'s other axis) to where it stands
/// and how far back. Facets facing away are left out.
fn face(side: Side, upright: bool, shade: f64, turn: impl Fn(f64) -> (f64, f64)) -> Vec<Piece> {
    let mut pieces = Vec::new();
    for i in 0..FACETS {
        let a = f64::from(i) / f64::from(FACETS);
        let b = f64::from(i + 1) / f64::from(FACETS);
        let shape = if upright {
            rect(a, 0.0, b, 1.0)
        } else {
            rect(0.0, a, 1.0, b)
        };
        if turn(b).0 <= turn(a).0 {
            continue;
        }
        let mut facet = piece(side, &shape, |p| {
            let (across, along) = if upright { (p.0, p.1) } else { (p.1, p.0) };
            let (place, depth) = turn(across);
            if upright {
                project(place, along, depth)
            } else {
                project(along, place, depth)
            }
        });
        facet.shade = shade.clamp(0.0, 1.0);
        pieces.push(facet);
    }
    pieces
}

/// A face turned `angle` about an upright or level line through (`middle`,
/// `axis` behind the slide).
fn about(across: f64, middle: f64, axis: f64, angle: f64) -> (f64, f64) {
    let (sin, cos) = angle.sin_cos();
    let (x, z) = (across - middle, -axis);
    (middle + x * cos + z * sin, axis - x * sin + z * cos)
}

/// The part of `shape` inside the slide.
fn within(shape: &[Point]) -> Vec<Point> {
    // Each edge of the slide as the inside test `sign * coordinate <= limit`.
    let edges = [(0, -1.0, 0.0), (0, 1.0, 1.0), (1, -1.0, 0.0), (1, 1.0, 1.0)];
    let mut kept = shape.to_vec();
    for (axis, sign, limit) in edges {
        let value = |p: Point| sign * if axis == 0 { p.0 } else { p.1 };
        let mut next = Vec::new();
        for (i, &a) in kept.iter().enumerate() {
            let b = kept[(i + 1) % kept.len()];
            if value(a) <= limit {
                next.push(a);
            }
            if (value(a) <= limit) != (value(b) <= limit) {
                let along = (limit - value(a)) / (value(b) - value(a));
                next.push((a.0 + (b.0 - a.0) * along, a.1 + (b.1 - a.1) * along));
            }
        }
        kept = next;
    }
    kept
}

/// Triangles from the slide's middle that fill the angles from `from` to
/// `to`, measured clockwise from the top.
fn sector(from: f64, to: f64) -> Vec<Vec<Point>> {
    let steps = ((to - from) / TAU * f64::from(ARC)).ceil().max(0.0) as u32;
    let at = |i: u32| {
        let angle = from + (to - from) * f64::from(i) / f64::from(steps);
        // Past the corners, so that clipping to the slide leaves no gap.
        (0.5 + angle.sin(), 0.5 - angle.cos())
    };
    (0..steps)
        .map(|i| within(&[(0.5, 0.5), at(i), at(i + 1)]))
        .filter(|t| t.len() > 2)
        .collect()
}

/// A scattered but fixed order: a number from 0 to 1 for each tile.
fn scattered(i: u32, j: u32) -> f64 {
    let mixed = i
        .wrapping_mul(0x9E37_79B1)
        .wrapping_add(j.wrapping_mul(0x85EB_CA77))
        .wrapping_add(0x27D4_EB2F);
    let mixed = (mixed ^ (mixed >> 15)).wrapping_mul(0x2C1B_3C6D);
    f64::from(mixed >> 8) / f64::from(u32::MAX >> 8)
}

/// Each tile of a grid with its column, row and outline.
fn tiles(columns: u32, rows: u32) -> impl Iterator<Item = (u32, u32, [Point; 4])> {
    (0..rows).flat_map(move |j| {
        (0..columns).map(move |i| {
            let (w, h) = (1.0 / f64::from(columns), 1.0 / f64::from(rows));
            let (x, y) = (f64::from(i) * w, f64::from(j) * h);
            (i, j, rect(x, y, x + w, y + h))
        })
    })
}

fn centre(shape: &[Point]) -> Point {
    let n = shape.len() as f64;
    let sum = shape.iter().fold((0.0, 0.0), |s, p| (s.0 + p.0, s.1 + p.1));
    (sum.0 / n, sum.1 / n)
}

/// How far one part has run when parts start one after another: `order` from
/// 0 to 1 says when, and each takes `length` of the whole.
fn staggered(t: f64, order: f64, length: f64) -> f64 {
    ((t - order * (1.0 - length)) / length).clamp(0.0, 1.0)
}

fn smooth(t: f64) -> f64 {
    t * t * (3.0 - 2.0 * t)
}

impl Transition {
    /// The transition `ms` milliseconds after it began.
    pub fn at(&self, ms: f64) -> TransitionFrame {
        let mut frame = TransitionFrame::default();
        let t = if self.duration > 0.0 {
            (ms / self.duration).clamp(0.0, 1.0)
        } else {
            1.0
        };
        use TransitionKind as K;
        if t >= 1.0 || matches!(self.kind, K::None | K::Unknown) {
            frame.pieces.push(still(Side::To));
        } else if t <= 0.0 {
            frame.pieces.push(still(Side::From));
        } else {
            self.draw(t, &mut frame);
        }
        frame
    }

    fn draw(&self, t: f64, frame: &mut TransitionFrame) {
        use Side::{From, To};
        use TransitionKind as K;
        let out = &mut frame.pieces;
        let upright = !(self.direction == "u" || self.direction == "d");
        // The sign of travel, for the kinds that go left or right, up or down.
        let onward = if matches!(self.direction.as_str(), "r" | "d") {
            1.0
        } else {
            -1.0
        };
        match self.kind {
            K::None | K::Unknown => out.push(still(To)),
            K::Cut => {
                if !self.through_black {
                    out.push(still(To));
                }
            }
            K::Fade | K::Morph => {
                // Morph's own pairing of objects is not drawn here.
                if self.through_black {
                    let side = if t < 0.5 { From } else { To };
                    out.push(faded(still(side), (2.0 * t - 1.0).abs()));
                } else {
                    out.push(still(From));
                    out.push(faded(still(To), t));
                }
            }
            K::Push | K::Pan => {
                let d = heading(&self.direction, if self.kind == K::Pan { "u" } else { "l" });
                out.push(moved(From, &WHOLE, (d.0 * t, d.1 * t)));
                out.push(moved(To, &WHOLE, (d.0 * (t - 1.0), d.1 * (t - 1.0))));
            }
            K::Cover => {
                let d = heading(&self.direction, "l");
                out.push(still(From));
                out.push(moved(To, &WHOLE, (d.0 * (t - 1.0), d.1 * (t - 1.0))));
            }
            K::Uncover => {
                let d = heading(&self.direction, "l");
                out.push(still(To));
                out.push(moved(From, &WHOLE, (d.0 * t, d.1 * t)));
            }
            K::Reveal => {
                let shift = onward * 0.1;
                let (side, moved_by, veil) = if t < 0.5 {
                    (From, shift * t * 2.0, 2.0 * t)
                } else {
                    (To, shift * (t - 1.0) * 2.0, 2.0 - 2.0 * t)
                };
                let shown = moved(side, &WHOLE, (moved_by, 0.0));
                if self.through_black {
                    out.push(faded(shown, 1.0 - veil));
                } else {
                    out.push(shown);
                    frame.flash = veil;
                }
            }
            K::Wipe => {
                let d = heading(&self.direction, "l");
                let shown = if d.0 > 0.0 {
                    rect(0.0, 0.0, t, 1.0)
                } else if d.0 < 0.0 {
                    rect(1.0 - t, 0.0, 1.0, 1.0)
                } else if d.1 > 0.0 {
                    rect(0.0, 0.0, 1.0, t)
                } else {
                    rect(0.0, 1.0 - t, 1.0, 1.0)
                };
                out.push(still(From));
                out.push(piece(To, &shown, |p| p));
            }
            K::Strips => {
                // A slanting edge crossing from one corner to the other.
                let d = heading(&self.direction, "lu");
                let flip = |p: Point| {
                    (
                        if d.0 < 0.0 { 1.0 - p.0 } else { p.0 },
                        if d.1 < 0.0 { 1.0 - p.1 } else { p.1 },
                    )
                };
                let reach = 2.0 * t;
                let behind = within(&[(0.0, 0.0), (reach, 0.0), (0.0, reach)]);
                let behind: Vec<Point> = behind.into_iter().map(flip).collect();
                out.push(still(From));
                out.push(piece(To, &behind, |p| p));
            }
            K::Split => {
                let level = self.orientation != "vert";
                let closing = self.direction == "in";
                let bands = if closing {
                    [(0.0, t / 2.0), (1.0 - t / 2.0, 1.0)]
                } else {
                    [(0.5 - t / 2.0, 0.5), (0.5, 0.5 + t / 2.0)]
                };
                out.push(still(From));
                for (a, b) in bands {
                    let shape = if level {
                        rect(0.0, a, 1.0, b)
                    } else {
                        rect(a, 0.0, b, 1.0)
                    };
                    out.push(piece(To, &shape, |p| p));
                }
            }
            K::Blinds | K::RandomBars | K::Comb => {
                let across = self.direction == "vert";
                let count = if self.kind == K::RandomBars {
                    RANDOM_BARS
                } else {
                    BARS
                };
                if self.kind != K::Comb {
                    out.push(still(From));
                }
                for i in 0..count {
                    let a = f64::from(i) / f64::from(count);
                    let w = 1.0 / f64::from(count);
                    let bar = |from: f64, to: f64| {
                        if across {
                            rect(from, 0.0, to, 1.0)
                        } else {
                            rect(0.0, from, 1.0, to)
                        }
                    };
                    match self.kind {
                        K::Blinds => out.push(piece(To, &bar(a, a + w * t), |p| p)),
                        K::RandomBars => {
                            if scattered(i, 0) < t {
                                out.push(piece(To, &bar(a, a + w), |p| p));
                            }
                        }
                        _ => {
                            // Teeth of the two slides slide past each other.
                            let way = if i % 2 == 0 { 1.0 } else { -1.0 };
                            let by = |d: f64| if across { (0.0, d) } else { (d, 0.0) };
                            out.push(moved(From, &bar(a, a + w), by(way * t)));
                            out.push(moved(To, &bar(a, a + w), by(way * (t - 1.0))));
                        }
                    }
                }
            }
            K::Checkerboard => {
                let level = self.direction != "vert";
                out.push(still(From));
                for (i, j, shape) in tiles(BARS, BARS) {
                    // Every other tile starts half way through.
                    let late = f64::from((i + j) % 2) / 3.0;
                    let run = ((t - late) * 1.5).clamp(0.0, 1.0);
                    let [(x0, y0), _, (x1, y1), _] = shape;
                    let shown = if level {
                        rect(x0, y0, x0 + (x1 - x0) * run, y1)
                    } else {
                        rect(x0, y0, x1, y0 + (y1 - y0) * run)
                    };
                    if run > 0.0 {
                        out.push(piece(To, &shown, |p| p));
                    }
                }
            }
            K::Dissolve | K::Random => {
                out.push(still(From));
                for (i, j, shape) in tiles(COLUMNS * 2, ROWS * 2) {
                    if scattered(i, j) < t {
                        out.push(piece(To, &shape, |p| p));
                    }
                }
            }
            K::Circle | K::Diamond => {
                out.push(still(From));
                let corners = if self.kind == K::Circle { ARC } else { 4 };
                // Just far enough to take in the slide's corners at the end.
                let radius = t * if self.kind == K::Circle {
                    0.5_f64.hypot(0.5)
                } else {
                    1.0
                };
                let shape: Vec<Point> = (0..corners)
                    .map(|i| {
                        let angle = TAU * f64::from(i) / f64::from(corners);
                        (0.5 + radius * angle.sin(), 0.5 - radius * angle.cos())
                    })
                    .collect();
                out.push(piece(To, &within(&shape), |p| p));
            }
            K::Plus => {
                out.push(still(From));
                // The four quarters of the old slide draw back to the corners.
                let half = t / 2.0;
                out.push(piece(To, &rect(0.5 - half, 0.0, 0.5 + half, 1.0), |p| p));
                out.push(piece(
                    To,
                    &rect(0.0, 0.5 - half, 0.5 - half, 0.5 + half),
                    |p| p,
                ));
                out.push(piece(
                    To,
                    &rect(0.5 + half, 0.5 - half, 1.0, 0.5 + half),
                    |p| p,
                ));
            }
            K::Wedge | K::Wheel | K::WheelReverse => {
                out.push(still(From));
                let sectors = if self.kind == K::Wedge {
                    vec![(-PI * t, PI * t)]
                } else {
                    let spokes = self.spokes.clamp(1, ARC);
                    let each = TAU / f64::from(spokes);
                    (0..spokes)
                        .map(|i| {
                            let start = each * f64::from(i);
                            if self.kind == K::Wheel {
                                (start, start + each * t)
                            } else {
                                (start + each * (1.0 - t), start + each)
                            }
                        })
                        .collect()
                };
                for (from, to) in sectors {
                    for shape in sector(from, to) {
                        out.push(piece(To, &shape, |p| p));
                    }
                }
            }
            // A box: the new slide opens from the middle, or the old one
            // closes onto it. Neither picture moves.
            K::Zoom => {
                let (under, over, size) = if self.direction == "in" {
                    (To, From, 1.0 - t)
                } else {
                    (From, To, t)
                };
                let (near, far) = ((1.0 - size) / 2.0, (1.0 + size) / 2.0);
                out.push(still(under));
                out.push(piece(over, &rect(near, near, far, far), |p| p));
            }
            K::Warp => {
                if self.direction == "in" {
                    out.push(still(From));
                    out.push(faded(scaled(To, &WHOLE, (0.5, 0.5), 0.2 + 0.8 * t), t));
                } else {
                    out.push(still(To));
                    let grown = scaled(From, &WHOLE, (0.5, 0.5), 1.0 + t);
                    out.push(faded(grown, 1.0 - t));
                }
            }
            K::Newsflash => {
                out.push(still(From));
                let angle = (1.0 - t) * 2.0 * TAU;
                out.push(spun(To, &WHOLE, (0.5, 0.5), angle, t, (0.0, 0.0)));
            }
            K::FlyThrough => {
                let inward = self.direction != "out";
                let (old, new) = if inward {
                    (1.0 + 2.0 * t, 0.4 + 0.6 * smooth(t))
                } else {
                    (1.0 - 0.6 * t, 3.0 - 2.0 * smooth(t))
                };
                out.push(faded(scaled(From, &WHOLE, (0.5, 0.5), old), 1.0 - t));
                out.push(faded(scaled(To, &WHOLE, (0.5, 0.5), new), t));
            }
            K::Flash => {
                out.push(still(if t < 0.2 { From } else { To }));
                frame.flash = if t < 0.2 {
                    t / 0.2
                } else {
                    1.0 - (t - 0.2) / 0.8
                };
            }
            K::Flip => {
                let angle = PI * smooth(t) * onward;
                let (side, turned) = if t < 0.5 {
                    (From, angle)
                } else {
                    (To, angle - PI * onward)
                };
                let shade = 0.5 * turned.sin().abs();
                out.extend(face(side, true, shade, |x| about(x, 0.5, 0.0, turned)));
            }
            K::Prism => {
                // Two faces of a box turning about its middle. An inverted box
                // is seen from inside, and content alone leaves the old
                // slide's background still behind it.
                let inside = if self.inverted { -1.0 } else { 1.0 };
                if self.content_only {
                    out.push(faded(still(From), 1.0 - t));
                }
                let quarter = FRAC_PI_2 * smooth(t) * onward;
                let axis = 0.5 * inside;
                let turned = |side, angle: f64, out: &mut Vec<Piece>| {
                    let shade = 0.5 * angle.sin().abs();
                    out.extend(face(side, upright, shade, |x| {
                        about(x, 0.5, axis, angle * inside)
                    }));
                };
                if t < 0.5 {
                    turned(To, quarter - FRAC_PI_2 * onward, out);
                    turned(From, quarter, out);
                } else {
                    turned(From, quarter, out);
                    turned(To, quarter - FRAC_PI_2 * onward, out);
                }
            }
            K::Switch | K::Gallery | K::Conveyor | K::Ferris => {
                let s = smooth(t);
                let lift = (PI * s).sin();
                for (side, place) in [(From, s), (To, s - 1.0)] {
                    let (across, depth, angle) = match self.kind {
                        // Past each other, the old one going behind.
                        K::Switch => (
                            onward * place.abs() * 0.6 * if side == From { lift } else { -lift },
                            if side == From { s } else { 1.0 - s },
                            onward * 0.5 * lift,
                        ),
                        // Panels along a wall.
                        K::Gallery => (-onward * place * 1.1, 0.4 * lift, onward * 0.4 * lift),
                        K::Conveyor => (-onward * place * 1.05, 0.5 * lift, -onward * 0.3 * lift),
                        // Round a great wheel.
                        _ => (-onward * place, 0.6 * lift, -onward * place * 0.6),
                    };
                    let shade = 0.3 * lift;
                    out.extend(face(side, true, shade, |x| {
                        let (place, back) = about(x, 0.5, 0.0, angle);
                        (place + across, back + depth)
                    }));
                }
                if self.kind == K::Switch && t < 0.5 {
                    // The old slide is in front until they cross.
                    out.reverse();
                }
            }
            K::Doors | K::Window => {
                let level = self.orientation == "horz" || self.direction == "horz";
                let opening = self.kind == K::Doors;
                let (under, door, open) = if opening {
                    (To, From, smooth(t))
                } else {
                    (From, To, 1.0 - smooth(t))
                };
                let near = if opening {
                    0.6 + 0.4 * t
                } else {
                    1.0 - 0.4 * t
                };
                out.push(faded(
                    scaled(under, &WHOLE, (0.5, 0.5), near),
                    0.4 + 0.6 * if opening { t } else { 1.0 - t },
                ));
                for (from, to, hinge) in [(0.0, 0.5, 0.0), (0.5, 1.0, 1.0)] {
                    let angle = FRAC_PI_2 * open * if hinge == 0.0 { 1.0 } else { -1.0 };
                    let (sin, cos) = angle.sin_cos();
                    let shape = if level {
                        rect(0.0, from, 1.0, to)
                    } else {
                        rect(from, 0.0, to, 1.0)
                    };
                    let mut leaf = piece(door, &shape, |p| {
                        let (across, along) = if level { (p.1, p.0) } else { (p.0, p.1) };
                        let from_hinge = across - hinge;
                        let place = hinge + from_hinge * cos;
                        let depth = -(from_hinge * sin).abs();
                        if level {
                            project(along, place, depth)
                        } else {
                            project(place, along, depth)
                        }
                    });
                    leaf.shade = 0.5 * sin.abs();
                    out.push(leaf);
                }
            }
            K::FallOver | K::Crush => {
                out.push(still(To));
                if self.kind == K::FallOver {
                    let pivot = if self.mirrored { 0.0 } else { 1.0 };
                    let angle = FRAC_PI_2 * t * t * (1.0 - 2.0 * pivot);
                    out.push(faded(
                        spun(From, &WHOLE, (pivot, 1.0), angle, 1.0, (0.0, 0.0)),
                        1.0 - t * t,
                    ));
                } else {
                    for (i, j, shape) in tiles(4, 3) {
                        let c = centre(&shape);
                        let by = ((0.5 - c.0) * t, (0.5 - c.1) * t + t * t);
                        let angle = (scattered(i, j) - 0.5) * PI * t;
                        out.push(spun(From, &shape, c, angle, 1.0 - t, by));
                    }
                }
            }
            K::Curtains => {
                out.push(still(To));
                // Each half is drawn aside into folds.
                for (from, to, way) in [(0.0, 0.5, -1.0), (0.5, 1.0, 1.0)] {
                    let folds = FACETS / 2;
                    for i in 0..folds {
                        let w = (to - from) / f64::from(folds);
                        let a = from + w * f64::from(i);
                        let edge = if way < 0.0 { 0.0 } else { 1.0 };
                        let gather = |x: f64| edge + (x - edge) * (1.0 - smooth(t));
                        let mut fold =
                            piece(From, &rect(a, 0.0, a + w, 1.0), |p| (gather(p.0), p.1));
                        fold.shade = f64::from(i % 2) * 0.5 * (PI * t).sin();
                        out.push(fold);
                    }
                }
            }
            K::Drape | K::Wind | K::Ripple => {
                let s = smooth(t);
                out.push(still(if self.kind == K::Ripple { From } else { To }));
                for (i, j, shape) in tiles(COLUMNS, ROWS) {
                    match self.kind {
                        K::Ripple => {
                            // A ring of the new slide spreads from the middle.
                            let c = centre(&shape);
                            let far = (c.0 - 0.5).hypot(c.1 - 0.5) / 0.5_f64.hypot(0.5);
                            let run = staggered(t, far, 0.4);
                            if run > 0.0 {
                                let swell = 1.0 + 0.3 * (PI * run).sin();
                                out.push(faded(scaled(To, &shape, c, swell), run));
                            }
                        }
                        K::Drape => {
                            // The old slide falls away like cloth.
                            let sway = f64::from(i) / f64::from(COLUMNS);
                            let drop = s * s * (1.2 + 0.2 * (sway * 3.0 * TAU).sin());
                            out.push(moved(From, &shape, (0.0, drop)));
                        }
                        _ => {
                            let order = (f64::from(i) + scattered(i, j)) / f64::from(COLUMNS);
                            let order = if self.mirrored { order } else { 1.0 - order };
                            let run = staggered(t, order.clamp(0.0, 1.0), 0.4);
                            let way = if self.mirrored { -1.0 } else { 1.0 };
                            let by = (way * run * 1.2, -0.2 * (PI * run).sin());
                            out.push(faded(moved(From, &shape, by), 1.0 - run));
                        }
                    }
                }
            }
            K::Vortex | K::Glitter | K::Honeycomb | K::Fracture | K::Shred => {
                let d = heading(&self.direction, "l");
                let strips = self.pattern == "strip";
                let (columns, rows) = match self.kind {
                    K::Shred if strips => (COLUMNS * 2, 1),
                    K::Fracture => (6, 4),
                    _ => (COLUMNS, ROWS),
                };
                out.push(still(To));
                for (i, j, shape) in tiles(columns, rows) {
                    let c = centre(&shape);
                    let chance = scattered(i, j);
                    match self.kind {
                        K::Glitter | K::Honeycomb => {
                            // Tiles turn over one after another across.
                            let along = if d.0 < 0.0 {
                                1.0 - c.0
                            } else if d.0 > 0.0 {
                                c.0
                            } else if d.1 < 0.0 {
                                1.0 - c.1
                            } else {
                                c.1
                            };
                            let order = (along * 0.7 + chance * 0.3).clamp(0.0, 1.0);
                            let run = staggered(t, order, 0.35);
                            if run < 1.0 {
                                let width = (PI * run).cos().abs();
                                let side = if run < 0.5 { From } else { To };
                                out.push(piece(side, &shape, |p| (c.0 + (p.0 - c.0) * width, p.1)));
                            }
                        }
                        K::Vortex => {
                            let run = staggered(t, chance, 0.6);
                            let angle = run * TAU;
                            let by = (d.0 * run * 1.3, d.1 * run * 1.3 + (angle.sin()) * 0.2);
                            out.push(faded(
                                spun(From, &shape, c, angle, 1.0 - 0.7 * run, by),
                                1.0 - run,
                            ));
                        }
                        K::Fracture => {
                            let run = staggered(t, chance, 0.6);
                            let by = ((c.0 - 0.5) * run, run * run * 1.5);
                            let angle = (chance - 0.5) * TAU * run;
                            out.push(faded(
                                spun(From, &shape, c, angle, 1.0, by),
                                1.0 - run * run,
                            ));
                        }
                        _ => {
                            let way = if i % 2 == j % 2 { 1.0 } else { -1.0 };
                            let grow = if self.direction == "out" {
                                1.0 + t
                            } else {
                                1.0 - t
                            };
                            let fall = way * t * t * if strips { 1.0 } else { 0.3 };
                            let by = (0.0, fall);
                            out.push(faded(spun(From, &shape, c, 0.0, grow, by), 1.0 - t));
                        }
                    }
                }
            }
            K::Prestige => {
                // A puff: the old slide swells away and the new one gathers.
                out.push(faded(
                    scaled(From, &WHOLE, (0.5, 0.5), 1.0 + 0.3 * t),
                    1.0 - t,
                ));
                out.push(faded(scaled(To, &WHOLE, (0.5, 0.5), 0.8 + 0.2 * t), t));
                frame.flash = 0.5 * (PI * t).sin();
            }
            K::PeelOff | K::PageCurlSingle | K::PageCurlDouble => {
                // A page turns about its spine: its left edge, or the middle
                // for a double page.
                let double = self.kind == K::PageCurlDouble;
                let spine = if double { 0.5 } else { 0.0 };
                let flip = |p: Point| if self.mirrored { (1.0 - p.0, p.1) } else { p };
                let angle = PI * smooth(t);
                out.push(still(To));
                if double {
                    out.push(piece(From, &rect(0.0, 0.0, 0.5, 1.0), |p| p));
                }
                for i in 0..FACETS {
                    let w = (1.0 - spine) / f64::from(FACETS);
                    let a = spine + w * f64::from(i);
                    let mut leaf = piece(From, &rect(a, 0.0, a + w, 1.0), |p| {
                        let out_from = p.0 - spine;
                        // Further from the spine lags, which curls the page.
                        let bent = angle - 0.6 * (PI * t).sin() * out_from / (1.0 - spine);
                        let at =
                            project(spine + out_from * bent.cos(), p.1, -out_from * bent.sin());
                        flip(at)
                    });
                    for vertex in &mut leaf.vertices {
                        vertex.source = flip(vertex.source);
                    }
                    leaf.shade = 0.4 * angle.sin();
                    leaf.opacity = if self.kind == K::PeelOff {
                        1.0 - t * t
                    } else {
                        1.0
                    };
                    out.push(leaf);
                }
            }
            K::Airplane | K::Origami => {
                // The old slide folds to a point of paper and flies off.
                out.push(still(To));
                let fold = (t * 2.0).min(1.0);
                let flight = (t * 2.0 - 1.0).max(0.0);
                let way = if self.mirrored { -1.0 } else { 1.0 };
                let by = (way * flight * 1.5, -flight * flight);
                for (top, bottom) in [(0.0, 0.5), (1.0, 0.5)] {
                    let wing = [(0.0, top), (1.0, top), (1.0, bottom), (0.0, bottom)];
                    let mut leaf = piece(From, &wing, |p| {
                        let tip = if (p.0 > 0.5) == (way > 0.0) { 1.0 } else { 0.0 };
                        let narrow = fold * (0.4 + 0.55 * tip);
                        let size = 1.0 - 0.6 * fold;
                        let y = p.1 + (0.5 - p.1) * narrow;
                        (
                            0.5 + (p.0 - 0.5) * size + by.0,
                            0.5 + (y - 0.5) * size + by.1,
                        )
                    });
                    leaf.shade = if top > 0.5 { 0.3 * fold } else { 0.0 };
                    out.push(leaf);
                }
            }
        }
    }
}
