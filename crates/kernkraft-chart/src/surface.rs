// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Surface charts (21.2.2.202): values over categories and series, coloured
//! by the band of the value axis they lie in, seen at the view's angles.

use kernkraft_scene::{Path, Rect, Rgba};

use crate::canvas::{Canvas, LEFT, RIGHT, TOP};
use crate::cartesian::{plot_rect, series_axis, RULE};
use crate::draw::{name_of, PAD};
use crate::format;
use crate::model::*;
use crate::scale::{Asked, Scale};
use crate::view::Lens;
use crate::ChartError;

/// The view of a surface chart that gives none.
const VIEW: (f64, f64) = (15.0, 20.0);
/// How high the value axis is and how deep the series axis, as shares of the
/// category axis.
const HIGH: f64 = 0.6;
const DEEP: f64 = 0.7;

/// One band of values and the colour of the surface within it.
pub struct Band {
    pub low: f64,
    pub high: f64,
    pub colour: Rgba,
    pub label: String,
}

fn group(model: &Model) -> Option<&Group> {
    model.groups.iter().find(|g| g.plot == Plot::Surface)
}

fn value_axis(model: &Model) -> Option<&Axis> {
    model.axes.iter().find(|a| a.kind == AxisKind::Value)
}

/// Whether the eye is straight above, which shows contours.
fn from_above(model: &Model) -> bool {
    let tilt = model.view.map_or(VIEW.0, |v| v.rotate_x).to_radians();
    tilt.cos().abs() < 0.05
}

fn scale(model: &Model, group: &Group) -> Scale {
    let values = || {
        group
            .series
            .iter()
            .flat_map(|s| s.values.iter().flatten().copied())
    };
    Scale::of(
        values().fold(f64::INFINITY, f64::min).min(0.0),
        values().fold(f64::NEG_INFINITY, f64::max),
        &value_axis(model).map_or_else(Asked::default, |a| Asked {
            min: a.min,
            max: a.max,
            major: a.major,
            headroom: false,
            // Contours have no axis to stand along, and PowerPoint draws
            // half as many bands.
            intervals: if from_above(model) { 5 } else { 10 },
            ..Asked::default()
        }),
    )
}

/// The bands of a surface chart, which its legend names.
pub fn bands(canvas: &Canvas<'_>, model: &Model) -> Option<Vec<Band>> {
    let group = group(model)?;
    let marks = scale(model, group).majors();
    let code = value_axis(model)
        .and_then(|a| a.number_format.as_deref())
        .unwrap_or("General");
    let words = |v: f64| format::number(code, v, model.date1904).text;
    Some(
        marks
            .windows(2)
            .enumerate()
            .map(|(i, pair)| Band {
                low: pair[0],
                high: pair[1],
                // A handful of bands.
                colour: canvas.accent(i as u32),
                label: format!("{}-{}", words(pair[0]), words(pair[1])),
            })
            .collect(),
    )
}

/// The part of a polygon of (place, value) where the value is above `level`,
/// or below it for a negative `side`.
fn clip(polygon: &[([f64; 3], f64)], level: f64, side: f64) -> Vec<([f64; 3], f64)> {
    let mut out = Vec::new();
    for (i, &a) in polygon.iter().enumerate() {
        let b = polygon[(i + 1) % polygon.len()];
        let (inside_a, inside_b) = ((a.1 - level) * side >= 0.0, (b.1 - level) * side >= 0.0);
        if inside_a {
            out.push(a);
        }
        if inside_a != inside_b {
            let t = (level - a.1) / (b.1 - a.1);
            let mix = |k: usize| a.0[k] + (b.0[k] - a.0[k]) * t;
            out.push(([mix(0), mix(1), mix(2)], level));
        }
    }
    out
}

pub fn draw(
    canvas: &mut Canvas<'_>,
    model: &Model,
    room: Rect,
    manual: Option<(Rect, bool)>,
) -> Result<(), ChartError> {
    let outer = room;
    let room = manual.map_or(room, |m| m.0);
    canvas.block(room, &model.plot, None, None)?;
    let Some(group) = group(model) else {
        return Ok(());
    };
    let rows = group.series.len();
    let columns = group
        .series
        .iter()
        .map(|s| s.values.len())
        .max()
        .unwrap_or(0);
    if rows < 2 || columns < 2 {
        canvas.report("a surface of one row or column");
        return Ok(());
    }
    let scale = scale(model, group);
    let bands = bands(canvas, model).unwrap_or_default();
    let view = model.view;
    let tilt = view.map_or(VIEW.0, |v| v.rotate_x).to_radians();
    let turn = view.map_or(VIEW.1, |v| v.rotate_y).to_radians();
    let above = from_above(model);
    let deep = if above { 1.0 } else { DEEP };
    // From the cube (x along the categories, y up, z back along the series,
    // each about the middle) to the eye: across, up and away.
    let turned = move |p: [f64; 3]| {
        let [x, y, z] = [p[0] - 0.5, (p[1] - 0.5) * HIGH, (p[2] - 0.5) * deep];
        if above {
            return [x, z, -y];
        }
        let across = x * turn.cos() + z * turn.sin();
        let away = -x * turn.sin() + z * turn.cos();
        [
            across,
            y * tilt.cos() + away * tilt.sin(),
            away * tilt.cos() - y * tilt.sin(),
        ]
    };
    let corners: Vec<[f64; 3]> = (0..8)
        .map(|i| {
            turned([
                f64::from(i & 1),
                f64::from(i >> 1 & 1),
                f64::from(i >> 2 & 1),
            ])
        })
        .collect();
    let span = |k: usize| {
        corners.iter().fold((0f64, 0f64), |(low, high), c| {
            (low.min(c[k]), high.max(c[k]))
        })
    };
    let (across, up) = (span(0), span(1));
    let label = canvas.size_of(&model.look) * 2.0;
    let inner = Rect {
        x: room.x + label + PAD,
        y: room.y + PAD,
        width: (room.width - 2.0 * (label + PAD)).max(1.0),
        height: (room.height - label - 2.0 * PAD).max(1.0),
    };
    let lens = match view.filter(|v| !v.right_angle && !above) {
        Some(v) => match crate::view::refusal(&v) {
            Some(why) => {
                canvas.report(why);
                None
            }
            None => {
                // The box stands where those of other charts do, and a
                // series is as deep as a category is wide.
                let rect = plot_rect(canvas, model, outer, manual)?;
                let depth = v.depth / 100.0 * rows as f64 / columns as f64;
                Some(Lens::new(&v, rect, depth))
            }
        },
        None => None,
    };
    let fit = (inner.width / (across.1 - across.0)).min(inner.height / (up.1 - up.0));
    let (mid_x, mid_y) = (inner.x + inner.width / 2.0, inner.y + inner.height / 2.0);
    let place = move |p: [f64; 3]| {
        if let Some(lens) = lens {
            return lens.at(p[0], p[1], p[2]);
        }
        let e = turned(p);
        (
            mid_x + (e[0] - (across.0 + across.1) / 2.0) * fit,
            mid_y - (e[1] - (up.0 + up.1) / 2.0) * fit,
        )
    };
    if let Some(lens) = lens {
        let front = lens.at(0.0, 0.0, 0.0);
        canvas.hairline(front, lens.at(1.0, 0.0, 0.0), RULE.0, RULE.1);
        let marks: Vec<f64> = (0..rows).map(|j| j as f64 / (rows - 1) as f64).collect();
        series_axis(canvas, model, lens, &marks)?;
    }
    // The back wall's gridlines.
    if !above {
        for mark in scale.majors() {
            let y = scale.share(mark);
            let line = |canvas: &mut Canvas<'_>, a: [f64; 3], b: [f64; 3]| {
                canvas.hairline(place(a), place(b), RULE.0, RULE.1);
            };
            line(canvas, [0.0, y, 1.0], [1.0, y, 1.0]);
            line(canvas, [0.0, y, 0.0], [0.0, y, 1.0]);
        }
    }
    let corner = |i: usize, j: usize| {
        let value = group.series[j]
            .values
            .get(i)
            .copied()
            .flatten()
            .unwrap_or(scale.min);
        (
            [
                i as f64 / (columns - 1) as f64,
                scale.share(value).clamp(0.0, 1.0),
                j as f64 / (rows - 1) as f64,
            ],
            value,
        )
    };
    let mut triangles = Vec::new();
    for j in 0..rows - 1 {
        for i in 0..columns - 1 {
            let (a, b) = (corner(i, j), corner(i + 1, j));
            let (c, d) = (corner(i + 1, j + 1), corner(i, j + 1));
            for triangle in [[a, b, c], [a, c, d]] {
                let away: f64 = triangle
                    .iter()
                    .map(|p| match lens {
                        Some(lens) => -lens.nearness(p.0[0], p.0[1], p.0[2]),
                        None => turned(p.0)[2],
                    })
                    .sum();
                triangles.push((away, triangle));
            }
        }
    }
    // The far ones first.
    triangles.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (_, triangle) in triangles {
        for band in &bands {
            let part = clip(&clip(&triangle, band.low, 1.0), band.high, -1.0);
            if part.len() < 3 {
                continue;
            }
            let points: Vec<_> = part.iter().map(|p| place(p.0)).collect();
            let path = Path::polygon(&points);
            if group.wireframe {
                for edge in points.windows(2) {
                    canvas.hairline(edge[0], edge[1], band.colour, 1.0);
                }
            } else {
                canvas.solid(path, band.colour);
            }
        }
    }
    let look = model.look.clone();
    for i in 0..columns {
        let name = group
            .series
            .iter()
            .find_map(|s| s.categories.get(i).cloned().flatten())
            .unwrap_or_else(|| (i + 1).to_string());
        let at = place([i as f64 / (columns - 1) as f64, 0.0, 0.0]);
        canvas.write(&name, &look, (at.0, at.1 + 4.0), TOP, 0.0)?;
    }
    for (j, series) in group.series.iter().enumerate() {
        let at = place([1.0, 0.0, j as f64 / (rows - 1) as f64]);
        canvas.write(&name_of(series), &look, (at.0 + 4.0, at.1), LEFT, 0.0)?;
    }
    if !above {
        let code = value_axis(model)
            .and_then(|a| a.number_format.as_deref())
            .unwrap_or("General");
        for mark in scale.majors() {
            let at = place([0.0, scale.share(mark), 0.0]);
            let words = format::number(code, mark, model.date1904).text;
            canvas.write(&words, &look, (at.0 - 4.0, at.1), RIGHT, 0.0)?;
        }
    }
    Ok(())
}
