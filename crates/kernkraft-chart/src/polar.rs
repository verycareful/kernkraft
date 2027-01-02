// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Charts about a centre: pies, doughnuts, pies with a second pie or bar,
//! and radar.

use std::f64::consts::{PI, TAU};

use kernkraft_scene::{Path, Rect, Rgba};

use crate::canvas::{shade, Canvas, Hold, BOTTOM, CENTRE, LEFT, RIGHT, TOP};
use crate::cartesian::RULE;
use crate::draw::{self, mark_of, marker, PAD, SERIES_LINE};
use crate::format;
use crate::model::*;
use crate::scale::{Asked, Scale, MOST_INTERVALS};
use crate::ChartError;

/// The pieces a whole turn is drawn in.
const PIECES: f64 = 180.0;
/// How thick a tilted pie is, as a share of its radius.
const THICK: f64 = 0.2;
/// The tilt of a three-dimensional pie that gives none.
const TILT: f64 = 30.0;

/// A point `radius` from `centre`, `angle` radians clockwise from twelve
/// o'clock, on a circle squashed by `squash`.
fn around(centre: (f64, f64), radius: f64, angle: f64, squash: f64) -> (f64, f64) {
    (
        centre.0 + radius * angle.sin(),
        centre.1 - radius * angle.cos() * squash,
    )
}

fn arc(centre: (f64, f64), radius: f64, from: f64, to: f64, squash: f64) -> Vec<(f64, f64)> {
    // A few hundred at most.
    let count = ((to - from).abs() / TAU * PIECES).ceil().max(1.0) as usize;
    (0..=count)
        .map(|i| {
            let angle = from + (to - from) * i as f64 / count as f64;
            around(centre, radius, angle, squash)
        })
        .collect()
}

/// A slice of the ring from `inner` to `outer`.
fn slice(centre: (f64, f64), outer: f64, inner: f64, from: f64, to: f64, squash: f64) -> Path {
    let mut points = arc(centre, outer, from, to, squash);
    if inner > 0.0 {
        points.extend(arc(centre, inner, to, from, squash));
    } else if to - from < TAU - 1e-9 {
        points.push(centre);
    }
    Path::polygon(&points)
}

fn point_format(series: &Series, index: u32) -> Format {
    let own = series.point(index).map(|p| &p.format);
    Format {
        fill: own.and_then(|f| f.fill.clone()),
        line: own
            .and_then(|f| f.line.clone())
            .or_else(|| series.format.line.clone()),
    }
}

/// One wedge: its value, the point it stands for (none for the rest that a
/// second pie breaks down) and its angles.
struct Wedge {
    point: Option<usize>,
    from: f64,
    to: f64,
}

fn wedges(values: &[(Option<usize>, f64)], start: f64) -> Vec<Wedge> {
    let total: f64 = values.iter().map(|v| v.1).sum();
    let mut at = start;
    values
        .iter()
        .filter(|v| v.1 > 0.0 && total > 0.0)
        .map(|&(point, value)| {
            let from = at;
            at += TAU * value / total;
            Wedge {
                point,
                from,
                to: at,
            }
        })
        .collect()
}

struct Disc {
    centre: (f64, f64),
    radius: f64,
    inner: f64,
    squash: f64,
    thick: f64,
}

fn disc(
    canvas: &mut Canvas<'_>,
    model: &Model,
    group: &Group,
    series: &Series,
    wedges: &[Wedge],
    disc: &Disc,
    total: f64,
) -> Result<(), ChartError> {
    let explosion = |w: &Wedge| {
        let own = w
            .point
            // Points are capped on reading.
            .and_then(|i| series.point(i as u32))
            .and_then(|p| p.explosion);
        own.unwrap_or(series.explosion) / 100.0 * disc.radius
    };
    let centre = |w: &Wedge| {
        let out = explosion(w);
        around(disc.centre, out, (w.from + w.to) / 2.0, disc.squash)
    };
    let colour = |canvas: &Canvas<'_>, w: &Wedge| {
        let id = w.point.unwrap_or(series.values.len()) as u32;
        let format = point_format(series, id);
        let format = if group.vary_colours || format.fill.is_some() {
            format
        } else {
            Format {
                fill: series.format.fill.clone(),
                ..format
            }
        };
        let accent = canvas.accent(if group.vary_colours { id } else { series.index });
        (format, accent)
    };
    // The sides of a tilted pie, the far ones first.
    if disc.thick > 0.0 {
        let mut order: Vec<&Wedge> = wedges.iter().collect();
        order.sort_by(|a, b| {
            let depth = |w: &Wedge| -((w.from + w.to) / 2.0).cos();
            depth(a).total_cmp(&depth(b))
        });
        for w in order {
            let (format, accent) = colour(canvas, w);
            let side = shade(canvas.colour_of(&format, accent), -0.3);
            let c = centre(w);
            // The cuts whose face is turned towards the eye.
            for (angle, facing) in [(w.from, w.from - PI / 2.0), (w.to, w.to + PI / 2.0)] {
                if facing.cos() < 0.0 {
                    let rim = around(c, disc.radius, angle, disc.squash);
                    canvas.solid(
                        Path::polygon(&[
                            c,
                            rim,
                            (rim.0, rim.1 + disc.thick),
                            (c.0, c.1 + disc.thick),
                        ]),
                        side,
                    );
                }
            }
            let rim = arc(c, disc.radius, w.from, w.to, disc.squash);
            for edge in rim.windows(2) {
                let (a, b) = (edge[0], edge[1]);
                // Only the half that faces the eye.
                if a.1 >= c.1 || b.1 >= c.1 {
                    canvas.solid(
                        Path::polygon(&[a, b, (b.0, b.1 + disc.thick), (a.0, a.1 + disc.thick)]),
                        side,
                    );
                }
            }
        }
    }
    for w in wedges {
        let (format, accent) = colour(canvas, w);
        let path = slice(
            centre(w),
            disc.radius,
            disc.inner,
            w.from,
            w.to,
            disc.squash,
        );
        canvas.fill(&path, &format, Some(accent))?;
        canvas.stroke(&path, &format, Some((Rgba::opaque(255, 255, 255), 0.75)))?;
    }
    for w in wedges {
        let Some(i) = w.point else { continue };
        let Some((words, labels)) = draw::label_text(model, group, series, i, total) else {
            continue;
        };
        let middle = (w.from + w.to) / 2.0;
        let look = labels.look.over(&model.look);
        let (width, height) = canvas.measure(&words, &look)?;
        let inside = if disc.inner > 0.0 {
            (disc.radius + disc.inner) / 2.0
        } else {
            disc.radius * 0.65
        };
        let chord = (w.to - w.from).min(PI) / 2.0;
        let fits = 2.0 * inside * chord.sin() >= width.min(height * 3.0);
        let place = labels.place.unwrap_or(LabelPlace::Best);
        let radius = match place {
            LabelPlace::OutsideEnd => None,
            LabelPlace::InsideEnd => Some(disc.radius * 0.85),
            LabelPlace::Best if !fits && disc.inner == 0.0 => None,
            _ => Some(inside),
        };
        let c = centre(w);
        let (at, hold) = match radius {
            Some(radius) => (around(c, radius, middle, disc.squash), CENTRE),
            None => (
                around(c, disc.radius + PAD, middle, disc.squash),
                Hold {
                    x: (1.0 - middle.sin()) / 2.0,
                    y: (1.0 + middle.cos()) / 2.0,
                },
            ),
        };
        draw::label(canvas, &model.look, &words, &labels, at, hold)?;
    }
    Ok(())
}

pub fn pies(canvas: &mut Canvas<'_>, model: &Model, room: Rect) -> Result<(), ChartError> {
    canvas.block(room, &model.plot, None, None)?;
    let Some(group) = model.groups.first() else {
        return Ok(());
    };
    let rings = if group.plot == Plot::Doughnut {
        group.series.len()
    } else {
        1
    };
    let tilt = if group.three_d {
        model
            .view
            .map_or(TILT, |v| v.rotate_x.abs())
            .clamp(10.0, 90.0)
    } else {
        90.0
    };
    let squash = tilt.to_radians().sin();
    let start = group.first_slice.to_radians();
    let largest = group
        .series
        .iter()
        .flat_map(|s| {
            std::iter::once(s.explosion).chain(s.points.iter().filter_map(|p| p.explosion))
        })
        .fold(0.0, f64::max)
        / 100.0;
    let second = matches!(group.plot, Plot::OfPie { .. });
    let across = if second {
        room.width * 0.55
    } else {
        room.width
    };
    let thick_share = if group.three_d {
        THICK * tilt.to_radians().cos()
    } else {
        0.0
    };
    let radius = ((across - 2.0 * PAD) / 2.0)
        .min((room.height - 2.0 * PAD) / (2.0 * squash + thick_share * 2.0))
        .max(1.0)
        / (1.0 + largest);
    let centre = (room.x + across / 2.0, room.y + room.height / 2.0);
    let Some(first) = group.series.first() else {
        return Ok(());
    };
    let values = |s: &Series| -> Vec<(Option<usize>, f64)> {
        s.values
            .iter()
            .enumerate()
            .map(|(i, v)| (Some(i), v.unwrap_or(0.0).abs()))
            .collect()
    };
    let total: f64 = values(first).iter().map(|v| v.1).sum();
    if let Plot::OfPie { bar } = group.plot {
        let all = values(first);
        let (rest, mut main): (Vec<_>, Vec<_>) = all
            .into_iter()
            .partition(|v| v.0.is_some_and(|i| group.second.contains(&i)));
        let rest_total: f64 = rest.iter().map(|v| v.1).sum();
        main.push((None, rest_total));
        // The rest of the first pie faces the second.
        let share = if total > 0.0 { rest_total / total } else { 0.0 };
        let turned = PI / 2.0 + TAU * share / 2.0;
        let big = Disc {
            centre,
            radius,
            inner: 0.0,
            squash,
            thick: 0.0,
        };
        let main = wedges(&main, turned);
        disc(canvas, model, group, first, &main, &big, total)?;
        let small = radius * (group.second_size / 100.0).clamp(0.05, 2.0);
        let at = (room.x + room.width * 0.78, centre.1);
        let join = around(centre, radius, PI / 2.0 - TAU * share / 2.0, squash);
        let low = around(centre, radius, PI / 2.0 + TAU * share / 2.0, squash);
        let lines = group.series_lines.clone().unwrap_or_default();
        if bar {
            let (width, height) = (small * 0.7, small * 2.0);
            let left = at.0 - width / 2.0;
            let mut y = at.1 - height / 2.0;
            canvas.segment(join, (left, y), &lines, Some(RULE))?;
            canvas.segment(low, (left, y + height), &lines, Some(RULE))?;
            for &(point, value) in &rest {
                let part = if rest_total > 0.0 {
                    height * value / rest_total
                } else {
                    0.0
                };
                let id = point.unwrap_or(0) as u32;
                let format = point_format(first, id);
                let colour = canvas.accent(id);
                canvas.block(
                    Rect {
                        x: left,
                        y,
                        width,
                        height: part,
                    },
                    &format,
                    Some(colour),
                    None,
                )?;
                if let Some((words, labels)) =
                    point.and_then(|i| draw::label_text(model, group, first, i, total))
                {
                    let middle = (at.0, y + part / 2.0);
                    draw::label(canvas, &model.look, &words, &labels, middle, CENTRE)?;
                }
                y += part;
            }
        } else {
            canvas.segment(join, (at.0, at.1 - small * squash), &lines, Some(RULE))?;
            canvas.segment(low, (at.0, at.1 + small * squash), &lines, Some(RULE))?;
            let little = Disc {
                centre: at,
                radius: small,
                inner: 0.0,
                squash,
                thick: 0.0,
            };
            disc(
                canvas,
                model,
                group,
                first,
                &wedges(&rest, start),
                &little,
                total,
            )?;
        }
        return Ok(());
    }
    let hole = if group.plot == Plot::Doughnut {
        radius * (group.hole / 100.0).clamp(0.0, 0.9)
    } else {
        0.0
    };
    let ring = (radius - hole) / rings.max(1) as f64;
    for (n, series) in group.series.iter().take(rings).enumerate() {
        let values = values(series);
        let total: f64 = values.iter().map(|v| v.1).sum();
        let doughnut = group.plot == Plot::Doughnut;
        let shape = Disc {
            centre,
            radius: if doughnut {
                hole + ring * (n + 1) as f64
            } else {
                radius
            },
            inner: if doughnut {
                hole + ring * n as f64
            } else {
                0.0
            },
            squash,
            thick: radius * thick_share,
        };
        disc(
            canvas,
            model,
            group,
            series,
            &wedges(&values, start),
            &shape,
            total,
        )?;
    }
    Ok(())
}

pub fn radar(canvas: &mut Canvas<'_>, model: &Model, room: Rect) -> Result<(), ChartError> {
    canvas.block(room, &model.plot, None, None)?;
    let groups: Vec<&Group> = model
        .groups
        .iter()
        .filter(|g| g.plot == Plot::Radar)
        .collect();
    let all = || groups.iter().flat_map(|g| &g.series);
    let count = all().map(|s| s.values.len()).max().unwrap_or(0);
    if count == 0 {
        return Ok(());
    }
    let value_axis = model.axes.iter().find(|a| a.kind == AxisKind::Value);
    let spoke_axis = model.axes.iter().find(|a| a.kind != AxisKind::Value);
    let values = || all().flat_map(|s| s.values.iter().flatten().copied());
    let size = canvas.size_of(&model.look);
    // A small whole number.
    let intervals = ((room.height / 2.0 / (1.5 * size)).floor() as u32).clamp(2, MOST_INTERVALS);
    let scale = Scale::of(
        values().fold(0.0, f64::min),
        values().fold(0.0, f64::max),
        &value_axis.map_or_else(Asked::default, |a| Asked {
            min: a.min,
            max: a.max,
            major: a.major,
            minor: a.minor,
            log_base: a.log_base,
            intervals,
            ..Asked::default()
        }),
    );
    let look = spoke_axis.map_or_else(|| model.look.clone(), |a| a.look.over(&model.look));
    let names: Vec<String> = (0..count)
        .map(|i| {
            all()
                .find_map(|s| s.categories.get(i).cloned().flatten())
                .unwrap_or_else(|| (i + 1).to_string())
        })
        .collect();
    let mut widest = (0f64, 0f64);
    for name in &names {
        let (w, h) = canvas.measure(name, &look)?;
        widest = (widest.0.max(w), widest.1.max(h));
    }
    let centre = (room.x + room.width / 2.0, room.y + room.height / 2.0);
    let radius = (room.height / 2.0 - widest.1 - PAD)
        .min(room.width / 2.0 - widest.0 - PAD)
        .max(1.0);
    let angle = |i: usize| TAU * i as f64 / count as f64;
    let at = |i: usize, value: f64| {
        around(
            centre,
            radius * scale.share(value).clamp(0.0, 1.0),
            angle(i),
            1.0,
        )
    };
    let web = value_axis.and_then(|a| a.major_gridlines.clone());
    if let Some(format) = &web {
        for mark in scale.majors().into_iter().skip(1) {
            let ring: Vec<_> = (0..count).map(|i| at(i, mark)).collect();
            canvas.stroke(&Path::polygon(&ring), format, Some(RULE))?;
        }
    }
    let spoke = value_axis.map(|a| a.format.clone()).unwrap_or_default();
    for (i, name) in names.iter().enumerate() {
        canvas.segment(centre, at(i, scale.max), &spoke, Some(RULE))?;
        let a = angle(i);
        let end = around(centre, radius + 4.0, a, 1.0);
        let hold = if a.sin().abs() < 0.1 {
            if a.cos() > 0.0 {
                BOTTOM
            } else {
                TOP
            }
        } else if a.sin() > 0.0 {
            LEFT
        } else {
            RIGHT
        };
        canvas.write(name, &look, end, hold, 0.0)?;
    }
    let mut waiting = Vec::new();
    for group in &groups {
        for series in &group.series {
            let colour = canvas.accent(series.index);
            let points: Vec<(f64, f64)> = (0..count)
                .map(|i| {
                    at(
                        i,
                        series.values.get(i).copied().flatten().unwrap_or(scale.min),
                    )
                })
                .collect();
            let path = Path::polygon(&points);
            if group.filled {
                canvas.fill(&path, &series.format, Some(colour))?;
                canvas.stroke(&path, &series.format, None)?;
            } else {
                canvas.stroke(&path, &series.format, Some((colour, SERIES_LINE)))?;
                for (i, &p) in points.iter().enumerate() {
                    // Points are capped on reading.
                    if let Some(mark) = mark_of(canvas, group, series, series.point(i as u32)) {
                        marker(canvas, &mark, p)?;
                    }
                }
            }
            for (i, &p) in points.iter().enumerate() {
                if let Some(label) = draw::label_text(model, group, series, i, 0.0) {
                    waiting.push((label, p));
                }
            }
        }
    }
    if let Some(axis) = value_axis.filter(|a| !a.deleted && !a.no_labels) {
        let look = axis.look.over(&model.look);
        let code = axis.number_format.as_deref().unwrap_or("General");
        for mark in scale.majors() {
            let words = format::number(code, mark, model.date1904).text;
            let p = at(0, mark);
            canvas.write(&words, &look, (p.0 - 4.0, p.1), RIGHT, 0.0)?;
        }
    }
    for ((words, labels), at) in waiting {
        draw::label(canvas, &model.look, &words, &labels, at, BOTTOM)?;
    }
    Ok(())
}
