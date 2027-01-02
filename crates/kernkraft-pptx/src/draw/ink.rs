// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Ink drawn from its strokes, in its frame (MS-ODRAWXML 2.1.4).

use kernkraft_drawing::Frame;
use kernkraft_scene::{
    BlendMode, Cap, FillRule, Join, Paint, Path, Point, Rect, Rgba, Step, Stroke,
};

use crate::deck::Part;
use crate::ink::{self, Brush, Trace};
use crate::parts;
use crate::shapes::Shape;
use crate::xml;
use crate::{Kind, PptxError};

use super::{Canvas, Local, Source};

/// The opacity of a highlighter. PowerPoint darkens what is under it, which a
/// layer painted on its own cannot, so what is under shows through instead.
const HIGHLIGHT: f64 = 0.5;
/// How wide a pen with force is, as a share of its brush: this much with no
/// force, and this much more for all of it, so its brush's width at half
/// force. Measured from PowerPoint's own pictures of ink drawn with a pen
/// (widths across 40 pieces of stroke with forces from 0.01 to 0.5).
const LEAST_FORCE: f64 = 0.15;
const FORCE_RANGE: f64 = 1.7;

impl Canvas<'_> {
    /// The strokes of the content part `shape`, drawn in a box of `size`.
    pub(super) fn ink(
        &self,
        source: Source<'_>,
        shape: &Shape,
        size: Frame,
    ) -> Result<(Local, Kind), PptxError> {
        let traces = match self.traces(source.part, shape) {
            Ok(traces) => traces,
            Err(error) => {
                self.report(format!("{}: {error}", shape.name));
                return Ok((self.outline("Ink", size)?, Kind::Other));
            }
        };
        Ok((
            Local {
                steps: ink_steps(&traces, size.rect),
                texts: Vec::new(),
            },
            Kind::Ink,
        ))
    }

    /// The traces of the ink part the content part names.
    pub(super) fn traces(&self, part: &Part, shape: &Shape) -> Result<Vec<Trace>, PptxError> {
        let target = xml::related(&part.doc, shape.node, "id")
            .and_then(|id| part.target(id))
            .ok_or_else(|| PptxError::BadValue("ink with no part".to_owned()))?;
        let found = parts::current(self.package, self.edited, target, self.limits)?;
        ink::read(&found.doc)
    }
}

/// The steps of the traces of an ink object whose frame is `size` at the
/// origin.
pub(crate) fn ink_steps(traces: &[Trace], size: Rect) -> Vec<Step> {
    let Some(extent) = ink::extent(traces) else {
        return Vec::new();
    };
    let (sx, sy) = (size.width / extent.width, size.height / extent.height);
    traces
        .iter()
        .flat_map(|trace| {
            let places: Vec<(Point, f64)> = trace
                .samples
                .iter()
                .map(|sample| {
                    let (x, y) = trace.place(sample);
                    let place = ((x - extent.x) * sx, (y - extent.y) * sy);
                    let force = trace.pressure(sample).filter(|_| trace.brush.pressure);
                    let share = force.map_or(1.0, |f| LEAST_FORCE + FORCE_RANGE * f);
                    (place, trace.brush.width * share / 2.0)
                })
                .collect();
            stroke_steps(&places, &trace.brush, trace.force.is_some())
        })
        .collect()
}

fn disc((x, y): Point, radius: f64) -> Path {
    Path::ellipse(Rect {
        x: x - radius,
        y: y - radius,
        width: 2.0 * radius,
        height: 2.0 * radius,
    })
}

/// The band from one disc to the next, wound as the discs are.
fn band(from: (Point, f64), to: (Point, f64)) -> Option<Path> {
    let ((ax, ay), a) = from;
    let ((bx, by), b) = to;
    let length = (bx - ax).hypot(by - ay);
    if length <= 0.0 {
        return None;
    }
    let (nx, ny) = (-(by - ay) / length, (bx - ax) / length);
    Some(Path::polygon(&[
        (ax - nx * a, ay - ny * a),
        (bx - nx * b, by - ny * b),
        (bx + nx * b, by + ny * b),
        (ax + nx * a, ay + ny * a),
    ]))
}

/// The steps of one trace: its places, each with half the pen's width there.
fn stroke_steps(places: &[(Point, f64)], brush: &Brush, force: bool) -> Vec<Step> {
    let [r, g, b] = brush.colour;
    let alpha = if brush.highlighter { HIGHLIGHT } else { 1.0 } * (1.0 - brush.transparency);
    let paint = Paint::Solid(Rgba { r, g, b, a: 255 });
    let half = brush.width / 2.0;
    let mut drawn = Vec::new();
    match places {
        [] => {}
        [only] => drawn.push(Step::Fill {
            path: disc(only.0, only.1),
            paint,
            rule: FillRule::NonZero,
        }),
        _ if force && brush.pressure && !brush.highlighter => {
            let mut path = Path::new();
            for (at, &place) in places.iter().enumerate() {
                path.segments.extend(disc(place.0, place.1).segments);
                if let Some(next) = places.get(at + 1) {
                    if let Some(joined) = band(place, *next) {
                        path.segments.extend(joined.segments);
                    }
                }
            }
            drawn.push(Step::Fill {
                path,
                paint,
                rule: FillRule::NonZero,
            });
        }
        _ => {
            let mut path = Path::new();
            path.move_to(places[0].0);
            for place in &places[1..] {
                path.line_to(place.0);
            }
            let (cap, join) = if brush.highlighter {
                (Cap::Square, Join::Bevel)
            } else {
                (Cap::Round, Join::Round)
            };
            drawn.push(Step::Stroke {
                path,
                paint,
                stroke: Stroke {
                    width: 2.0 * half,
                    cap,
                    join,
                    ..Stroke::default()
                },
            });
        }
    }
    if alpha < 1.0 && !drawn.is_empty() {
        // The stroke is faded as one, so where it crosses itself it is no
        // darker.
        return vec![Step::Group {
            steps: drawn,
            opacity: alpha,
            blend: BlendMode::Normal,
            clip: None,
            effects: Vec::new(),
        }];
    }
    drawn
}
