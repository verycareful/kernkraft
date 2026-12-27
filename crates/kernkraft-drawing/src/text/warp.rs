// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! WordArt (`prstTxWarp`, ECMA-376 Part 1, 20.1.9.19). A warp with its paths
//! in pairs stretches each band of lines between a pair; one with an odd
//! number of paths stands its letters along them, a line to a path.

use kernkraft_scene::{FillRule, Glyph, Path, Point, Segment, Step, TextSpan, Transform};
use kernkraft_typeset::fonts::FontSet;
use kernkraft_typeset::line::{Line as SetLine, TextLayout};
use kernkraft_typeset::paragraph::Align;

use crate::fill::{fill_step, Fill};
use crate::frame::Surroundings;
use crate::geometry::{warp_outline, Adjustments, Size};
use crate::line::line_step;
use crate::text::render::{outlines, TextPlace};
use crate::text::Text;
use crate::DrawingError;

/// The pieces a curve of a warp's own path is measured in: finer than a
/// pixel on a box as wide as a slide.
const PATH_PIECES: u32 = 64;
/// The pieces a letter's outline is cut into are no longer than this share of
/// its size, so that straight edges bend with the warp.
const PIECE_SHARE: f64 = 1.0 / 16.0;
/// The most pieces of one segment of a letter.
const MOST_PIECES: u32 = 64;

/// A path as straight pieces, measured along its length.
struct Course {
    points: Vec<Point>,
    lengths: Vec<f64>,
}

fn between(a: Point, b: Point, t: f64) -> Point {
    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
}

/// The point at `t` of the Bezier curve with these control points.
fn bezier(control: &[Point], t: f64) -> Point {
    let mut points = [(0.0, 0.0); 4];
    let count = control.len().min(4);
    points[..count].copy_from_slice(&control[..count]);
    for left in (1..count).rev() {
        for i in 0..left {
            points[i] = between(points[i], points[i + 1], t);
        }
    }
    points[0]
}

/// The path's points with each curve and line cut into pieces; `pieces` says
/// how many from a segment's control points.
fn flattened(path: &Path, pieces: impl Fn(&[Point]) -> u32) -> Vec<(bool, Point)> {
    let mut out = Vec::new();
    let mut at = (0.0, 0.0);
    let mut start = (0.0, 0.0);
    for segment in &path.segments {
        let control: Vec<Point> = match *segment {
            Segment::MoveTo(to) => {
                out.push((true, to));
                at = to;
                start = to;
                continue;
            }
            Segment::LineTo(a) => vec![at, a],
            Segment::QuadTo(a, b) => vec![at, a, b],
            Segment::CubicTo(a, b, c) => vec![at, a, b, c],
            Segment::Close => vec![at, start],
        };
        let count = pieces(&control).clamp(1, MOST_PIECES);
        for piece in 1..=count {
            out.push((false, bezier(&control, f64::from(piece) / f64::from(count))));
        }
        at = control[control.len() - 1];
    }
    out
}

impl Course {
    fn of(path: &Path) -> Course {
        let points: Vec<Point> = flattened(path, |_| PATH_PIECES)
            .into_iter()
            .map(|(_, p)| p)
            .collect();
        let mut total = 0.0;
        let mut lengths = vec![0.0];
        for pair in points.windows(2) {
            total += (pair[1].0 - pair[0].0).hypot(pair[1].1 - pair[0].1);
            lengths.push(total);
        }
        Course { points, lengths }
    }

    fn length(&self) -> f64 {
        self.lengths.last().copied().unwrap_or_default()
    }

    /// The point `along` the path and the direction it takes there; past an
    /// end the path runs straight on.
    fn at(&self, along: f64) -> (Point, f64) {
        let last = self.points.len().saturating_sub(2);
        let piece = self
            .lengths
            .partition_point(|&l| l <= along)
            .saturating_sub(1)
            .min(last);
        let (Some(&a), Some(&b)) = (self.points.get(piece), self.points.get(piece + 1)) else {
            return (self.points.first().copied().unwrap_or_default(), 0.0);
        };
        let span = self.lengths[piece + 1] - self.lengths[piece];
        let t = if span > 0.0 {
            (along - self.lengths[piece]) / span
        } else {
            0.0
        };
        (between(a, b, t), (b.1 - a.1).atan2(b.0 - a.0))
    }
}

/// The lines of each band, shared out in order.
fn bands(lines: &[SetLine], count: usize) -> Vec<Vec<&SetLine>> {
    let mut bands: Vec<Vec<&SetLine>> = (0..count).map(|_| Vec::new()).collect();
    for (index, line) in lines.iter().enumerate() {
        let band = if lines.len() <= count {
            index
        } else {
            index * count / lines.len()
        };
        if let Some(held) = bands.get_mut(band) {
            held.push(line);
        }
    }
    bands
}

/// Letters of one look, ready to be moved.
struct Letter<'a> {
    line: &'a SetLine,
    /// The middle of the letter's room along its line.
    middle: f64,
    look: (usize, usize),
    bullet: bool,
    path: Path,
    size: f64,
}

fn letters<'a>(
    lines: &[&'a SetLine],
    layout: &TextLayout,
    fonts: &FontSet,
) -> Result<Vec<Letter<'a>>, DrawingError> {
    let mut out = Vec::new();
    for &line in lines {
        for glyph in layout.glyphs.get(line.glyphs.clone()).unwrap_or_default() {
            let face = fonts.face(glyph.face)?;
            let drawn = Glyph {
                id: glyph.id,
                x: glyph.x,
                y: glyph.y,
                size: glyph.size,
                turn_about: glyph.turn_about,
                // Warped letters are drawn as outlines.
                text: TextSpan::default(),
            };
            let middle = line
                .cells
                .iter()
                .find(|c| !glyph.bullet && (c.start..c.end).contains(&glyph.cluster))
                .map_or(glyph.x, |c| (c.x0 + c.x1) / 2.0);
            out.push(Letter {
                line,
                middle,
                look: (line.paragraph, if glyph.bullet { 0 } else { glyph.run }),
                bullet: glyph.bullet,
                path: outlines(&face, &[drawn], &Transform::default())?,
                size: glyph.size,
            });
        }
    }
    Ok(out)
}

/// The path with every point moved by `to`, each segment first cut fine
/// enough to bend.
fn bent(path: &Path, size: f64, to: impl Fn(Point) -> Point) -> Path {
    let piece = size * PIECE_SHARE;
    let count = |control: &[Point]| {
        let length: f64 = control
            .windows(2)
            .map(|w| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1))
            .sum();
        // A length in range once clamped.
        (length / piece).ceil().clamp(1.0, f64::from(MOST_PIECES)) as u32
    };
    let mut out = Path::new();
    for (moves, point) in flattened(path, count) {
        if moves {
            if !out.segments.is_empty() {
                out.close();
            }
            out.move_to(to(point));
        } else {
            out.line_to(to(point));
        }
    }
    if !out.segments.is_empty() {
        out.close();
    }
    out
}

/// The path with every point moved by `to`, curves kept as curves: for a
/// move that does not bend.
fn carried(path: &Path, to: impl Fn(Point) -> Point) -> Path {
    Path {
        segments: path
            .segments
            .iter()
            .map(|segment| match *segment {
                Segment::MoveTo(a) => Segment::MoveTo(to(a)),
                Segment::LineTo(a) => Segment::LineTo(to(a)),
                Segment::QuadTo(a, b) => Segment::QuadTo(to(a), to(b)),
                Segment::CubicTo(a, b, c) => Segment::CubicTo(to(a), to(b), to(c)),
                Segment::Close => Segment::Close,
            })
            .collect(),
    }
}

/// The steps of warped text.
pub(crate) fn warped(
    text: &Text,
    layout: &TextLayout,
    fonts: &FontSet,
    place: &TextPlace,
    around: &Surroundings<'_>,
    (name, adjustments): &(String, Adjustments),
) -> Result<Vec<Step>, DrawingError> {
    // PowerPoint's export lays a warp over the whole box: the insets do not
    // narrow it.
    let size = Size {
        width: place.rect.width,
        height: place.rect.height,
    };
    let outline = warp_outline(name, size, adjustments)?;
    let courses: Vec<Course> = outline.paths.iter().map(|p| Course::of(&p.path)).collect();
    let follows = courses.len() % 2 == 1;
    let count = if follows {
        courses.len()
    } else {
        courses.len() / 2
    };
    let shown = &layout.lines[..layout.shown.min(layout.lines.len())];
    let mut steps = Vec::new();
    for (band, lines) in bands(shown, count).into_iter().enumerate() {
        let found = letters(&lines, layout, fonts)?;
        // A band is stretched by its ink, as PowerPoint's export is: the
        // letters' own edges reach the paths.
        let ink = found
            .iter()
            .flat_map(|letter| flattened(&letter.path, |_| PATH_PIECES))
            .fold(None, |held: Option<[f64; 4]>, (_, (x, y))| {
                let [a, b, c, d] = held.unwrap_or([x, y, x, y]);
                Some([a.min(x), b.min(y), c.max(x), d.max(y)])
            });
        let Some([left, top, right, bottom]) = ink else {
            continue;
        };
        for letter in found {
            let path = if follows {
                let Some(course) = courses.get(band) else {
                    continue;
                };
                let r = letter.line.rect;
                let room = course.length() - r.width;
                let align = text
                    .paragraphs
                    .get(letter.line.paragraph)
                    .map(|p| p.style.align);
                let start = match align {
                    Some(Align::Left) => 0.0,
                    Some(Align::Right) => room,
                    _ => room / 2.0,
                };
                let (middle, baseline) = (letter.middle, letter.line.baseline);
                let ((px, py), angle) = course.at(start + middle - r.x);
                let (sin, cos) = angle.sin_cos();
                carried(&letter.path, |(x, y)| {
                    let (dx, dy) = (x - middle, y - baseline);
                    place
                        .transform
                        .apply((px + cos * dx - sin * dy, py + sin * dx + cos * dy))
                })
            } else {
                let (Some(upper), Some(lower)) = (courses.get(2 * band), courses.get(2 * band + 1))
                else {
                    continue;
                };
                let share = |at: f64, from: f64, to: f64| {
                    if to > from {
                        (at - from) / (to - from)
                    } else {
                        0.0
                    }
                };
                bent(&letter.path, letter.size, |(x, y)| {
                    let (u, v) = (share(x, left, right), share(y, top, bottom));
                    let (a, _) = upper.at(u * upper.length());
                    let (b, _) = lower.at(u * lower.length());
                    place.transform.apply(between(a, b, v))
                })
            };
            paint_letter(text, &letter.look, letter.bullet, path, around, &mut steps)?;
        }
    }
    Ok(merged(steps))
}

fn paint_letter(
    text: &Text,
    &(paragraph, run): &(usize, usize),
    bullet: bool,
    path: Path,
    around: &Surroundings<'_>,
    steps: &mut Vec<Step>,
) -> Result<(), DrawingError> {
    let Some(look) = text.looks.get(paragraph).and_then(|l| l.get(run)) else {
        return Ok(());
    };
    let coloured = text
        .bullets
        .get(paragraph)
        .and_then(|b| b.colour.clone())
        .filter(|_| bullet)
        .map(Fill::Solid);
    let fill = coloured.as_ref().unwrap_or(&look.fill);
    steps.extend(fill_step(fill, path.clone(), FillRule::NonZero, around)?);
    if let Some(line) = look.line.as_ref().filter(|_| !bullet) {
        steps.extend(line_step(line, path, around)?);
    }
    Ok(())
}

/// Letters painted alike as one path, so that a paragraph is one fill.
fn merged(steps: Vec<Step>) -> Vec<Step> {
    let mut out: Vec<Step> = Vec::new();
    for step in steps {
        if let (
            Some(Step::Fill { path, paint, rule }),
            Step::Fill {
                path: next,
                paint: other,
                rule: _,
            },
        ) = (out.last_mut(), &step)
        {
            if paint == other && *rule == FillRule::NonZero {
                path.segments.extend_from_slice(&next.segments);
                continue;
            }
        }
        out.push(step);
    }
    out
}
