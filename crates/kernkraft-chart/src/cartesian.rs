// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Charts on two axes: bars, lines, areas, scatter, bubble and stock, flat
//! or with the depth a three-dimensional view gives them.

use kernkraft_scene::{Path, Rect, Rgba};

use crate::canvas::{Canvas, Hold, BOTTOM, CENTRE, LEFT, RIGHT, TOP};
use crate::draw::{self, faces, mark_of, marker, PAD, SERIES_LINE};
use crate::format;
use crate::model::*;
use crate::scale::{Asked, Scale, MOST_INTERVALS};
use crate::view::Lens;
use crate::ChartError;

/// The grey of axis lines and gridlines that say no colour (PowerPoint's
/// `tx1` at 15%).
pub const RULE: (Rgba, f64) = (Rgba::opaque(217, 217, 217), 0.75);
/// The length of a tick mark.
const TICK: f64 = 4.0;
/// An axis is divided so that its labels stand at least this many times their
/// size apart.
const LABEL_ROOM: f64 = 2.0;
/// The largest bubble's width, as a share of the plot's shorter side
/// (21.2.2.20, at a scale of 100%).
const BUBBLE_SHARE: f64 = 0.25;
/// The tilt and turn of a three-dimensional chart that gives none.
const VIEW: (f64, f64) = (15.0, 20.0);
/// The most of the plot's width or height that depth takes.
const DEPTH_SHARE: f64 = 0.3;

/// The category axis as it is divided.
struct Categories {
    labels: Vec<String>,
    /// Where each point stands, from 0 to 1.
    at: Vec<f64>,
    /// The width of one category, as a share of the axis.
    band: f64,
}

/// One pair of axes and what maps onto them.
struct Pair {
    x: Option<usize>,
    y: Option<usize>,
    scale: Scale,
    x_scale: Option<Scale>,
    categories: Categories,
    percent: bool,
}

#[derive(Clone, Copy)]
struct Plane {
    rect: Rect,
    horizontal: bool,
    /// The offset of the back wall of a three-dimensional chart whose axes
    /// are at right angles.
    depth: (f64, f64),
    /// The view of one seen in perspective.
    lens: Option<Lens>,
}

impl Plane {
    /// The point `along` the category axis and `up` the value axis, both
    /// from 0 to 1.
    fn at(&self, along: f64, up: f64) -> (f64, f64) {
        self.deep(along, up, 0.0)
    }

    /// The same point `back` from the front towards the back wall, from 0
    /// to 1.
    fn deep(&self, along: f64, up: f64, back: f64) -> (f64, f64) {
        if let Some(lens) = self.lens {
            return lens.at(along, up, back);
        }
        let r = self.rect;
        let (x, y) = if self.horizontal {
            (r.x + up * r.width, r.y + (1.0 - along) * r.height)
        } else {
            (r.x + along * r.width, r.y + (1.0 - up) * r.height)
        };
        (x + self.depth.0 * back, y - self.depth.1 * back)
    }

    /// Where the body of series `j` of `count` starts and ends, from the
    /// front of the chart to its back.
    fn body(&self, group: &Group, j: usize, count: usize) -> (f64, f64) {
        let rows = if group.grouping == Grouping::Standard {
            count.max(1)
        } else {
            1
        };
        let row = 1.0 / rows as f64;
        let start = if rows > 1 { j as f64 * row } else { 0.0 };
        if self.lens.is_some() {
            // The body in the middle of its row, the gap depth around it.
            let share = 1.0 / (1.0 + group.gap_depth.max(0.0) / 100.0);
            let near = start + row * (1.0 - share) / 2.0;
            (near, near + row * share)
        } else if group.grouping == Grouping::Standard {
            (start, start + row * 0.6)
        } else {
            (start, start + row)
        }
    }

    fn flat(&self) -> bool {
        self.lens.is_none() && self.depth == (0.0, 0.0)
    }
}

fn is_xy(plot: Plot) -> bool {
    matches!(plot, Plot::Scatter | Plot::Bubble)
}

/// The axes of a group: along the categories (or x values), and the values.
fn axes_of(model: &Model, group: &Group) -> (Option<usize>, Option<usize>) {
    let found: Vec<usize> = group
        .axes
        .iter()
        .filter_map(|&id| model.axes.iter().position(|a| a.id == id))
        .filter(|&i| model.axes[i].kind != AxisKind::Series)
        .collect();
    if is_xy(group.plot) {
        let flat = |i: &usize| matches!(model.axes[*i].side, Side::Bottom | Side::Top);
        let x = found.iter().copied().find(flat).or(found.first().copied());
        (x, found.iter().copied().find(|&i| Some(i) != x))
    } else {
        let value = |i: &usize| model.axes[*i].kind == AxisKind::Value;
        (
            found.iter().copied().find(|i| !value(i)),
            found.iter().copied().find(value),
        )
    }
}

fn stacked(group: &Group) -> bool {
    matches!(group.grouping, Grouping::Stacked | Grouping::PercentStacked)
}

/// For each series and point, where its value starts and ends on the value
/// axis: stacked on the ones before it, and as shares where the group is
/// percentages.
fn spans(model: &Model, group: &Group) -> Vec<Vec<Option<(f64, f64)>>> {
    let count = group
        .series
        .iter()
        .map(|s| s.values.len())
        .max()
        .unwrap_or(0);
    let mut totals = vec![0.0; count];
    if group.grouping == Grouping::PercentStacked {
        for series in &group.series {
            for (total, value) in totals.iter_mut().zip(&series.values) {
                *total += value.unwrap_or(0.0).abs();
            }
        }
    }
    let bar = group.plot == Plot::Bar;
    let (mut up, mut down) = (vec![0.0; count], vec![0.0; count]);
    group
        .series
        .iter()
        .map(|series| {
            (0..count)
                .map(|i| {
                    let value = series.values.get(i).copied().flatten();
                    let value = match (value, model.blanks) {
                        (None, Blanks::Zero) if !bar && i < series.values.len() => Some(0.0),
                        // A stack goes on over a gap.
                        (None, _) if stacked(group) && !bar => Some(0.0),
                        (value, _) => value,
                    }?;
                    let value = match group.grouping {
                        Grouping::PercentStacked if totals[i] != 0.0 => value / totals[i],
                        _ => value,
                    };
                    if !stacked(group) {
                        return Some((0.0, value));
                    }
                    // Bars stack below zero apart from those above it.
                    let base = if bar && value < 0.0 {
                        &mut down[i]
                    } else {
                        &mut up[i]
                    };
                    let from = *base;
                    *base += value;
                    Some((from, *base))
                })
                .collect()
        })
        .collect()
}

fn range(values: impl Iterator<Item = f64>) -> Option<(f64, f64)> {
    values.fold(None, |range, v| {
        Some(range.map_or((v, v), |(low, high): (f64, f64)| (low.min(v), high.max(v))))
    })
}

/// The smallest and largest value on the value axis at `axis`, and whether
/// it shows percentages.
fn value_range(model: &Model, axis: Option<usize>) -> ((f64, f64), bool) {
    let mut values = Vec::new();
    let mut percent = false;
    for group in &model.groups {
        if axes_of(model, group).1 != axis {
            continue;
        }
        percent |= group.grouping == Grouping::PercentStacked;
        for (series, spans) in group.series.iter().zip(spans(model, group)) {
            for (from, to) in spans.into_iter().flatten() {
                values.push(to);
                if stacked(group) {
                    values.push(from);
                }
            }
            for bars in series.error_bars.iter().filter(|b| !b.along_x) {
                for (i, value) in series.values.iter().enumerate() {
                    let Some(value) = value else { continue };
                    let (minus, plus) = crate::stats::error(bars, &series.values, i, *value);
                    values.extend([value - minus, value + plus]);
                }
            }
        }
    }
    let found = range(values.into_iter()).unwrap_or((0.0, 1.0));
    if percent {
        ((found.0.min(0.0), found.1.clamp(0.0, 1.0)), true)
    } else {
        (found, false)
    }
}

fn asked(axis: Option<&Axis>) -> Asked {
    axis.map_or_else(Asked::default, |a| Asked {
        min: a.min,
        max: a.max,
        major: a.major,
        minor: a.minor,
        log_base: a.log_base,
        ..Asked::default()
    })
}

/// The unit a date stands in on an axis of days, months or years.
fn date_unit(serial: f64, unit: &str, date1904: bool) -> Option<f64> {
    let date = format::date_of(serial, date1904)?;
    Some(match unit {
        "months" => f64::from(date.year()) * 12.0 + f64::from(date.month() - 1),
        "years" => f64::from(date.year()),
        _ => serial.floor(),
    })
}

/// The first day of a unit counted as [`date_unit`] counts, as a serial.
fn date_serial(value: f64, unit: &str, date1904: bool) -> Option<f64> {
    let (year, month) = match unit {
        "months" => ((value / 12.0).floor(), value.rem_euclid(12.0) + 1.0),
        "years" => (value, 1.0),
        _ => return Some(value),
    };
    // A year and a month within the calendar `date_of` gave.
    let date = jiff::civil::Date::new(year as i16, month as i8, 1).ok()?;
    let epoch = format::date_of(61.0, date1904)?;
    let days = epoch.until(date).ok()?.get_days();
    Some(f64::from(days) + 61.0)
}

/// More date slots than any plot can tell apart.
const MOST_SLOTS: f64 = 20_000.0;

fn categories(model: &Model, axis: Option<usize>, between: bool) -> Categories {
    let groups = || {
        model
            .groups
            .iter()
            .filter(|g| !is_xy(g.plot) && axes_of(model, g).0 == axis)
    };
    let series = || groups().flat_map(|g| &g.series);
    let count = series()
        .map(|s| s.values.len().max(s.categories.len()))
        .max()
        .unwrap_or(0);
    let axis = axis.map(|i| &model.axes[i]);
    let between = between || groups().any(|g| g.plot == Plot::Bar);
    let named = series().find(|s| !s.categories.is_empty());
    if let (Some(axis), Some(named)) = (axis.filter(|a| a.kind == AxisKind::Date), named) {
        // Dates far apart are counted in a coarser unit: a slot and a tick
        // for every day between them would be millions.
        let counted = |unit: &str| -> Vec<Option<f64>> {
            named
                .category_numbers
                .iter()
                .map(|n| n.and_then(|n| date_unit(n, unit, model.date1904)))
                .collect()
        };
        let mut unit = axis.base_unit.as_deref().unwrap_or("days");
        let mut at = counted(unit);
        for coarser in ["months", "years"] {
            let too_many = range(at.iter().copied().flatten())
                .is_some_and(|(low, high)| high - low > MOST_SLOTS);
            if too_many {
                unit = coarser;
                at = counted(unit);
            }
        }
        if let Some((low, high)) = range(at.iter().copied().flatten()) {
            let slots = high - low + if between { 1.0 } else { 0.0 };
            let slots = slots.max(1.0);
            let shift = if between { 0.5 } else { 0.0 };
            let code = axis
                .number_format
                .as_deref()
                .filter(|_| !axis.source_linked)
                .or(named.category_format.as_deref())
                .or(model.short_date.as_deref())
                .unwrap_or("d/m/yyyy");
            let step = axis
                .major
                .filter(|&m| m >= 1.0)
                .unwrap_or_else(|| (slots / f64::from(MOST_INTERVALS)).ceil().max(1.0));
            let mut labels = vec![String::new(); count];
            for (i, value) in at.iter().enumerate() {
                if let Some(v) = value.filter(|v| ((v - low) % step).abs() < 0.5) {
                    labels[i] = date_serial(v, unit, model.date1904)
                        .map(|s| format::number(code, s, model.date1904).text)
                        .unwrap_or_default();
                }
            }
            return Categories {
                labels,
                at: at
                    .iter()
                    .map(|v| v.map_or(0.0, |v| (v - low + shift) / slots))
                    .collect(),
                band: 1.0 / slots,
            };
        }
    }
    let labels = (0..count)
        .map(|i| match named {
            Some(s) => s.categories.get(i).cloned().flatten().unwrap_or_default(),
            None => (i + 1).to_string(),
        })
        .collect();
    let (band, shift) = if between || count < 2 {
        (1.0 / count.max(1) as f64, 0.5)
    } else {
        (1.0 / (count - 1) as f64, 0.0)
    };
    Categories {
        labels,
        at: (0..count).map(|i| (i as f64 + shift) * band).collect(),
        band,
    }
}

fn x_values(series: &Series) -> Vec<Option<f64>> {
    if series.x_values.iter().any(Option::is_some) {
        series.x_values.clone()
    } else {
        // Without numbers, the points are counted.
        (1..=series.values.len()).map(|i| Some(i as f64)).collect()
    }
}

fn pairs(model: &Model, length: (f64, f64), size: f64) -> Vec<Pair> {
    let mut keys: Vec<(Option<usize>, Option<usize>)> = Vec::new();
    for group in &model.groups {
        let key = axes_of(model, group);
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    let intervals = |length: f64| {
        // A small whole number.
        ((length / (LABEL_ROOM * size)).floor() as u32).clamp(2, MOST_INTERVALS)
    };
    let horizontal = model.groups.iter().any(|g| g.horizontal);
    let deep = model.groups.iter().any(|g| g.three_d);
    keys.into_iter()
        .map(|(x, y)| {
            let own = || model.groups.iter().filter(|g| axes_of(model, g) == (x, y));
            let ((low, mut high), percent) = value_range(model, y);
            let y_axis = y.map(|i| &model.axes[i]);
            let bubbles = own().any(|g| g.plot == Plot::Bubble);
            if bubbles {
                // Room for half of the largest bubble.
                high += high.abs() * BUBBLE_SHARE / 2.0;
            }
            let scale = Scale::of(
                low,
                high,
                &Asked {
                    headroom: !percent && !deep,
                    intervals: intervals(if horizontal { length.0 } else { length.1 }),
                    ..asked(y_axis)
                },
            );
            let x_scale = own().any(|g| is_xy(g.plot)).then(|| {
                let found = range(
                    own()
                        .flat_map(|g| &g.series)
                        .flat_map(|s| x_values(s).into_iter().flatten()),
                )
                .unwrap_or((0.0, 1.0));
                let high = if bubbles {
                    found.1 + found.1.abs() * BUBBLE_SHARE / 2.0
                } else {
                    found.1
                };
                Scale::of(
                    found.0,
                    high,
                    &Asked {
                        intervals: intervals(length.0),
                        ..asked(x.map(|i| &model.axes[i]))
                    },
                )
            });
            Pair {
                x,
                y,
                scale,
                x_scale,
                categories: categories(model, x, y_axis.is_none_or(|a| a.between)),
                percent,
            }
        })
        .collect()
}

fn reversed(model: &Model, axis: Option<usize>, share: f64) -> f64 {
    if axis.is_some_and(|i| model.axes[i].reversed) {
        1.0 - share
    } else {
        share
    }
}

impl Pair {
    fn up(&self, model: &Model, value: f64) -> f64 {
        reversed(model, self.y, self.scale.share(value)).clamp(0.0, 1.0)
    }

    fn along(&self, model: &Model, index: usize) -> f64 {
        let share = self.categories.at.get(index).copied().unwrap_or(0.0);
        reversed(model, self.x, share)
    }

    /// Where on the value axis the other axis crosses it.
    fn crossing(&self, model: &Model) -> f64 {
        let crosses = self.x.map_or(Crosses::AutoZero, |i| model.axes[i].crosses);
        let value = match crosses {
            Crosses::AutoZero => 0.0,
            Crosses::Minimum => self.scale.min,
            Crosses::Maximum => self.scale.max,
            Crosses::At(v) => v,
        };
        value.clamp(self.scale.min, self.scale.max)
    }

    /// The words of the value axis at its major marks.
    fn value_labels(&self, model: &Model) -> Vec<(f64, String)> {
        let axis = self.y.map(|i| &model.axes[i]);
        let source = model
            .groups
            .iter()
            .filter(|g| axes_of(model, g) == (self.x, self.y))
            .flat_map(|g| &g.series)
            .find_map(|s| s.value_format.as_deref());
        let own = axis.and_then(|a| a.number_format.as_deref());
        let linked = axis.is_some_and(|a| a.source_linked);
        let code = match (linked, self.percent) {
            (true, true) => "0%",
            (true, false) => source.or(own).unwrap_or("General"),
            (false, _) => own.or(source).unwrap_or("General"),
        };
        let unit = axis.and_then(|a| a.display_unit).unwrap_or(1.0);
        self.scale
            .majors()
            .into_iter()
            .map(|v| (v, format::number(code, v / unit, model.date1904).text))
            .collect()
    }

    fn x_labels(&self, model: &Model, scale: &Scale) -> Vec<(f64, String)> {
        let axis = self.x.map(|i| &model.axes[i]);
        let code = axis
            .and_then(|a| a.number_format.as_deref())
            .unwrap_or("General");
        scale
            .majors()
            .into_iter()
            .map(|v| (v, format::number(code, v, model.date1904).text))
            .collect()
    }
}

/// The plot area inside `room`, with what the labels and titles of the axes
/// take from its sides.
fn inside(
    canvas: &Canvas<'_>,
    model: &Model,
    pairs: &[Pair],
    room: Rect,
    horizontal: bool,
) -> Result<Rect, ChartError> {
    let (mut left, mut right, mut top, mut bottom): (f64, f64, f64, f64) = (0.0, 0.0, 6.0, 0.0);
    for (n, pair) in pairs.iter().enumerate() {
        for (axis, is_value) in [(pair.x, false), (pair.y, true)] {
            let Some(axis) = axis.map(|i| &model.axes[i]) else {
                continue;
            };
            if axis.deleted {
                continue;
            }
            let look = axis.look.over(&model.look);
            let vertical = is_value != horizontal;
            let mut needed = 0f64;
            if !axis.no_labels {
                let words: Vec<String> = if is_value {
                    pair.value_labels(model).into_iter().map(|l| l.1).collect()
                } else if let Some(scale) = &pair.x_scale {
                    pair.x_labels(model, scale)
                        .into_iter()
                        .map(|l| l.1)
                        .collect()
                } else {
                    pair.categories.labels.clone()
                };
                let mut widest = (0f64, 0f64);
                for word in &words {
                    let (w, h) = canvas.measure(word, &look)?;
                    widest = (widest.0.max(w), widest.1.max(h));
                }
                needed = if vertical {
                    widest.0.min(room.width * 0.3)
                } else {
                    let slot = room.width / words.len().max(1) as f64;
                    if !is_value && pair.x_scale.is_none() && widest.0 > slot {
                        // Turned or wrapped labels take more height.
                        (widest.0 * 0.75).min(room.height * 0.3)
                    } else {
                        widest.1
                    }
                };
                needed += PAD;
            }
            if let Some(title) = &axis.title {
                let height = canvas.measure("Ag", &title.look.over(&look)).map(|m| m.1)?;
                needed += height + PAD;
            }
            // The second value axis, and the far side of an axis turned
            // about, stand opposite.
            let far = matches!(axis.side, Side::Right | Side::Top) || (is_value && n > 0);
            let side = match (vertical, far) {
                (true, false) => &mut left,
                (true, true) => &mut right,
                (false, false) => &mut bottom,
                (false, true) => &mut top,
            };
            *side = side.max(needed);
        }
    }
    Ok(Rect {
        x: room.x + left,
        y: room.y + top,
        width: (room.width - left - right).max(1.0),
        height: (room.height - top - bottom).max(1.0),
    })
}

fn gridlines(
    canvas: &mut Canvas<'_>,
    model: &Model,
    pair: &Pair,
    plane: Plane,
) -> Result<(), ChartError> {
    for (axis, is_value) in [(pair.y, true), (pair.x, false)] {
        let Some(axis) = axis.map(|i| &model.axes[i]) else {
            continue;
        };
        for (format, minor) in [
            (&axis.minor_gridlines, true),
            (&axis.major_gridlines, false),
        ] {
            let Some(format) = format else { continue };
            let shares: Vec<f64> = if is_value {
                let marks = if minor {
                    pair.scale.minors()
                } else {
                    pair.scale.majors()
                };
                marks.into_iter().map(|v| pair.up(model, v)).collect()
            } else if let Some(scale) = &pair.x_scale {
                let marks = if minor {
                    scale.minors()
                } else {
                    scale.majors()
                };
                marks.into_iter().map(|v| scale.share(v)).collect()
            } else {
                let count = (1.0 / pair.categories.band).round().max(1.0);
                // A count of categories.
                (0..=count as usize).map(|i| i as f64 / count).collect()
            };
            for share in shares {
                let (a, b) = if is_value {
                    ((0.0, share), (1.0, share))
                } else {
                    ((share, 0.0), (share, 1.0))
                };
                if plane.flat() {
                    canvas.segment(plane.at(a.0, a.1), plane.at(b.0, b.1), format, Some(RULE))?;
                } else {
                    let back = |p: (f64, f64)| plane.deep(p.0, p.1, 1.0);
                    canvas.segment(back(a), back(b), format, Some(RULE))?;
                    // Across the side or the floor, to the front.
                    canvas.segment(plane.at(a.0, a.1), back(a), format, Some(RULE))?;
                }
            }
        }
    }
    Ok(())
}

/// Draws an axis: its line, marks, labels and title.
fn axis(
    canvas: &mut Canvas<'_>,
    model: &Model,
    pair: &Pair,
    is_value: bool,
    second: bool,
    plane: Plane,
) -> Result<(), ChartError> {
    let index = if is_value { pair.y } else { pair.x };
    let Some(axis) = index.map(|i| &model.axes[i]) else {
        return Ok(());
    };
    if axis.deleted {
        return Ok(());
    }
    let look = axis.look.over(&model.look);
    let vertical = is_value != plane.horizontal;
    let far = matches!(axis.side, Side::Right | Side::Top) || (is_value && second);
    // Where the axis line stands across the other axis.
    let line_at = match (is_value, far) {
        (true, true) => 1.0,
        (true, false) => 0.0,
        (false, _) => pair.up(model, pair.crossing(model)),
    };
    let end = |along: f64| {
        if is_value {
            plane.at(line_at, along)
        } else {
            plane.at(along, line_at)
        }
    };
    canvas.segment(end(0.0), end(1.0), &axis.format, Some(RULE))?;
    // Unit steps out of the plot, across the axis.
    let out = match (vertical, far) {
        (true, false) => (-1.0, 0.0),
        (true, true) => (1.0, 0.0),
        (false, false) => (0.0, 1.0),
        (false, true) => (0.0, -1.0),
    };
    let marks: Vec<(f64, String)> = if is_value {
        pair.value_labels(model)
            .into_iter()
            .map(|(v, words)| (pair.up(model, v), words))
            .collect()
    } else if let Some(scale) = &pair.x_scale {
        pair.x_labels(model, scale)
            .into_iter()
            .map(|(v, words)| (reversed(model, pair.x, scale.share(v)), words))
            .collect()
    } else {
        pair.categories
            .labels
            .iter()
            .enumerate()
            .map(|(i, words)| (pair.along(model, i), words.clone()))
            .collect()
    };
    let categorical = !is_value && pair.x_scale.is_none();
    if axis.major_mark != TickMark::None {
        let (to_in, to_out) = match axis.major_mark {
            TickMark::In => (TICK, 0.0),
            TickMark::Out => (0.0, TICK),
            _ => (TICK, TICK),
        };
        let shares: Vec<f64> = if categorical {
            let count = (1.0 / pair.categories.band).round().max(1.0);
            // A count of categories.
            (0..=count as usize).map(|i| i as f64 / count).collect()
        } else {
            marks.iter().map(|m| m.0).collect()
        };
        for share in shares {
            let p = end(share);
            canvas.segment(
                (p.0 - out.0 * to_in, p.1 - out.1 * to_in),
                (p.0 + out.0 * to_out, p.1 + out.1 * to_out),
                &axis.format,
                Some(RULE),
            )?;
        }
    }
    let mut widest = (0f64, 0f64);
    if !axis.no_labels {
        for (_, words) in &marks {
            let (w, h) = canvas.measure(words, &look)?;
            widest = (widest.0.max(w), widest.1.max(h));
        }
        // Labels stand beside the plot, not beside an axis line within it.
        let beside = if is_value {
            line_at
        } else if axis.labels_high {
            1.0
        } else if axis.labels_low || pair.scale.min < 0.0 {
            0.0
        } else {
            line_at
        };
        let length = if vertical {
            plane.rect.height
        } else {
            plane.rect.width
        };
        let slot = length * pair.categories.band;
        let turned = categorical && !vertical && widest.0 > slot * 0.95;
        let wraps = turned
            && marks
                .iter()
                .flat_map(|m| m.1.split_whitespace())
                .try_fold(true, |fits, word| {
                    canvas
                        .measure(word, &look)
                        .map(|m| fits && m.0 <= slot * 0.95)
                })?;
        let turn = axis
            .look
            .rotation
            .filter(|&r| r != 0.0)
            .unwrap_or(if turned && !wraps { -45.0 } else { 0.0 });
        let room = if vertical { widest.1 } else { widest.0 };
        // Every label that would run into the one before is left out.
        let skip = axis.label_skip.unwrap_or_else(|| {
            if categorical && !wraps && turn == 0.0 && slot > 0.0 {
                // A few labels at most.
                (room / slot).ceil().max(1.0) as usize
            } else if turn != 0.0 && slot > 0.0 {
                (widest.1 * 1.2 / slot).ceil().max(1.0) as usize
            } else {
                1
            }
        });
        for (i, (share, words)) in marks.iter().enumerate() {
            if categorical && i % skip != 0 || words.is_empty() {
                continue;
            }
            let p = if is_value {
                plane.at(beside, *share)
            } else {
                plane.at(*share, beside)
            };
            let at = (p.0 + out.0 * (TICK + 2.0), p.1 + out.1 * (TICK + 1.0));
            let hold = match (vertical, far) {
                (true, false) => RIGHT,
                (true, true) => LEFT,
                (false, false) if turn < 0.0 => Hold { x: 0.9, y: 0.0 },
                (false, false) => TOP,
                (false, true) => BOTTOM,
            };
            if wraps {
                canvas.write_runs(
                    &[vec![(words.clone(), look.clone())]],
                    at,
                    hold,
                    0.0,
                    Some(slot * 0.95),
                )?;
            } else {
                canvas.write(words, &look, at, hold, turn)?;
            }
        }
    }
    if let Some(title) = &axis.title {
        let own = title.look.over(&look);
        let paragraphs: Vec<Vec<(String, TextLook)>> = if title.paragraphs.is_empty() {
            vec![vec![("Axis Title".to_owned(), own)]]
        } else {
            title
                .paragraphs
                .iter()
                .map(|p| p.iter().map(|(t, l)| (t.clone(), l.over(&own))).collect())
                .collect()
        };
        let turn = if vertical {
            title.look.rotation.filter(|&r| r != 0.0).unwrap_or(-90.0)
        } else {
            0.0
        };
        let past = TICK
            + PAD
            + if axis.no_labels {
                0.0
            } else if vertical {
                widest.0
            } else {
                widest.1
            };
        let middle = plane.at(
            if is_value { line_at } else { 0.5 },
            if is_value { 0.5 } else { line_at },
        );
        let hold = match (vertical, far) {
            (true, false) => RIGHT,
            (true, true) => LEFT,
            (false, false) => TOP,
            (false, true) => BOTTOM,
        };
        let at = (middle.0 + out.0 * past, middle.1 + out.1 * past);
        canvas.write_runs(&paragraphs, at, hold, turn, None)?;
    }
    Ok(())
}

/// A bar between the corners `a` and `b` of its front, `deep` away from the
/// eye.
fn solid_bar(
    canvas: &mut Canvas<'_>,
    a: (f64, f64),
    b: (f64, f64),
    deep: (f64, f64),
    format: &Format,
    colour: Rgba,
    shape: &str,
) -> Result<(), ChartError> {
    let (left, right) = (a.0.min(b.0), a.0.max(b.0));
    let (top, bottom) = (a.1.min(b.1), a.1.max(b.1));
    let back = |p: (f64, f64)| (p.0 + deep.0, p.1 - deep.1);
    let front = canvas.colour_of(format, colour);
    let (upper, side) = faces(front);
    if deep == (0.0, 0.0) {
        let rect = Rect {
            x: left,
            y: top,
            width: right - left,
            height: bottom - top,
        };
        return canvas.block(rect, format, Some(colour), None);
    }
    if shape.starts_with("cone") || shape.starts_with("pyramid") {
        let apex = ((left + right) / 2.0 + deep.0 / 2.0, top - deep.1 / 2.0);
        canvas.solid(
            Path::polygon(&[(left, bottom), (right, bottom), apex]),
            front,
        );
        canvas.solid(
            Path::polygon(&[(right, bottom), back((right, bottom)), apex]),
            side,
        );
        return Ok(());
    }
    if shape == "cylinder" {
        let ellipse = |y: f64| {
            Path::ellipse(Rect {
                x: left + deep.0 / 2.0,
                y: y - deep.1,
                width: right - left,
                height: deep.1,
            })
        };
        canvas.solid(ellipse(bottom), front);
        canvas.solid(
            Path::rect(Rect {
                x: left + deep.0 / 2.0,
                y: top - deep.1 / 2.0,
                width: right - left,
                height: bottom - top,
            }),
            front,
        );
        canvas.solid(ellipse(top), upper);
        return Ok(());
    }
    canvas.solid(
        Path::polygon(&[
            (left, top),
            back((left, top)),
            back((right, top)),
            (right, top),
        ]),
        upper,
    );
    canvas.solid(
        Path::polygon(&[
            (right, top),
            back((right, top)),
            back((right, bottom)),
            (right, bottom),
        ]),
        side,
    );
    canvas.solid(
        Path::polygon(&[(left, top), (right, top), (right, bottom), (left, bottom)]),
        front,
    );
    Ok(())
}

/// A label waiting to be written over every series.
struct Waiting {
    words: String,
    labels: Labels,
    at: (f64, f64),
    hold: Hold,
}

fn bars(
    canvas: &mut Canvas<'_>,
    model: &Model,
    group: &Group,
    pair: &Pair,
    plane: Plane,
    waiting: &mut Vec<Waiting>,
) -> Result<(), ChartError> {
    let spans = spans(model, group);
    // Three-dimensional bars that are not clustered stand one behind another.
    let rows = group.three_d && group.grouping == Grouping::Standard;
    let beside = if stacked(group) || rows {
        1.0
    } else {
        group.series.len().max(1) as f64
    };
    let overlap = if stacked(group) {
        1.0
    } else if group.three_d {
        0.0
    } else {
        (group.overlap / 100.0).clamp(-1.0, 1.0)
    };
    let band = pair.categories.band;
    let width = band / (beside - (beside - 1.0) * overlap + group.gap_width / 100.0);
    let used = width * (beside - (beside - 1.0) * overlap);
    let base = pair.crossing(model);
    let mut order: Vec<usize> = (0..group.series.len()).collect();
    if rows {
        order.reverse();
    }
    for &j in &order {
        let series = &group.series[j];
        let depth = |share: f64| (plane.depth.0 * share, plane.depth.1 * share);
        let (from_depth, deep) = if rows {
            let row = 1.0 / group.series.len() as f64;
            (depth(j as f64 * row), depth(row * 0.6))
        } else {
            (depth(0.0), depth(1.0))
        };
        let slot = if beside > 1.0 { j as f64 } else { 0.0 };
        for (i, span) in spans[j].iter().enumerate() {
            let Some((from, to)) = *span else { continue };
            let from = if stacked(group) { from } else { base };
            let centre = pair.categories.at.get(i).copied().unwrap_or(0.0);
            let start = centre - used / 2.0 + slot * width * (1.0 - overlap);
            let near = reversed(model, pair.x, start);
            let far = reversed(model, pair.x, start + width);
            let shift = |p: (f64, f64)| (p.0 + from_depth.0, p.1 - from_depth.1);
            let a = shift(plane.at(near, pair.up(model, from)));
            let b = shift(plane.at(far, pair.up(model, to)));
            // Points are capped on reading, far below `u32`'s limit.
            let id = i as u32;
            let point = series.point(id);
            let own = point.map(|p| &p.format);
            let format = Format {
                fill: own
                    .and_then(|f| f.fill.clone())
                    .or_else(|| series.format.fill.clone()),
                line: own
                    .and_then(|f| f.line.clone())
                    .or_else(|| series.format.line.clone()),
            };
            let varied = group.vary_colours && group.series.len() == 1;
            let colour = canvas.accent(if varied { id } else { series.index });
            let format = if varied && own.is_none() {
                Format {
                    fill: None,
                    ..format
                }
            } else {
                format
            };
            solid_bar(canvas, a, b, deep, &format, colour, &group.shape)?;
            let total = group
                .series
                .iter()
                .filter_map(|s| s.values.get(i).copied().flatten())
                .sum();
            if let Some((words, labels)) = draw::label_text(model, group, series, i, total) {
                let middle = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
                let tip = if plane.horizontal {
                    (b.0, middle.1)
                } else {
                    (middle.0, b.1)
                };
                let root = if plane.horizontal {
                    (a.0, middle.1)
                } else {
                    (middle.0, a.1)
                };
                // The way the bar grows.
                let rising = (to >= from) != pair.y.is_some_and(|y| model.axes[y].reversed);
                let (outward, inward) = match (plane.horizontal, rising) {
                    (false, true) => (BOTTOM, TOP),
                    (false, false) => (TOP, BOTTOM),
                    (true, true) => (LEFT, RIGHT),
                    (true, false) => (RIGHT, LEFT),
                };
                let place = labels.place.unwrap_or(if stacked(group) {
                    LabelPlace::Centre
                } else {
                    LabelPlace::OutsideEnd
                });
                let (at, hold) = match place {
                    LabelPlace::Centre => (middle, CENTRE),
                    LabelPlace::InsideEnd => (tip, inward),
                    LabelPlace::InsideBase => (root, outward),
                    _ => (tip, outward),
                };
                waiting.push(Waiting {
                    words,
                    labels,
                    at,
                    hold,
                });
            }
        }
    }
    Ok(())
}

/// A curve through the points (a Catmull-Rom spline), or straight pieces.
fn trace(path: &mut Path, points: &[(f64, f64)], smooth: bool) {
    let Some(&first) = points.first() else {
        return;
    };
    path.move_to(first);
    for i in 1..points.len() {
        let (a, b) = (points[i - 1], points[i]);
        if smooth {
            let before = points[i.saturating_sub(2)];
            let after = points[(i + 1).min(points.len() - 1)];
            path.cubic_to(
                (a.0 + (b.0 - before.0) / 6.0, a.1 + (b.1 - before.1) / 6.0),
                (b.0 - (after.0 - a.0) / 6.0, b.1 - (after.1 - a.1) / 6.0),
                b,
            );
        } else {
            path.line_to(b);
        }
    }
}

/// Where each point of a series of lines, areas or x-y values stands.
fn places(
    model: &Model,
    group: &Group,
    pair: &Pair,
    plane: Plane,
    series: &Series,
    spans: &[Option<(f64, f64)>],
    back: f64,
) -> Vec<Option<(f64, f64)>> {
    let xs = pair.x_scale.map(|scale| (scale, x_values(series)));
    spans
        .iter()
        .enumerate()
        .map(|(i, span)| {
            let (_, value) = (*span)?;
            let along = match &xs {
                Some((scale, xs)) => {
                    let x = xs.get(i).copied().flatten()?;
                    reversed(model, pair.x, scale.share(x))
                }
                None => pair.along(model, i),
            };
            let _ = group;
            Some(plane.deep(along, pair.up(model, value), back))
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn point_labels(
    model: &Model,
    group: &Group,
    series: &Series,
    points: &[Option<(f64, f64)>],
    waiting: &mut Vec<Waiting>,
) {
    for (i, point) in points.iter().enumerate() {
        let Some(at) = *point else { continue };
        if series.values.get(i).copied().flatten().is_none() {
            continue;
        }
        let Some((words, labels)) = draw::label_text(model, group, series, i, 0.0) else {
            continue;
        };
        let (at, hold) = match labels.place.unwrap_or(LabelPlace::Right) {
            LabelPlace::Centre => (at, CENTRE),
            LabelPlace::Above => ((at.0, at.1 - 4.0), BOTTOM),
            LabelPlace::Below => ((at.0, at.1 + 4.0), TOP),
            LabelPlace::Left => ((at.0 - 5.0, at.1), RIGHT),
            _ => ((at.0 + 5.0, at.1), LEFT),
        };
        waiting.push(Waiting {
            words,
            labels,
            at,
            hold,
        });
    }
}

/// Lines, and x-y values joined or marked.
fn lines(
    canvas: &mut Canvas<'_>,
    model: &Model,
    group: &Group,
    pair: &Pair,
    plane: Plane,
    waiting: &mut Vec<Waiting>,
) -> Result<(), ChartError> {
    let spans = spans(model, group);
    let mut order: Vec<usize> = (0..group.series.len()).collect();
    if group.three_d {
        order.reverse();
    }
    for &j in &order {
        let series = &group.series[j];
        let (near, far) = if group.three_d {
            plane.body(group, j, group.series.len())
        } else {
            (0.0, 0.0)
        };
        let points = places(model, group, pair, plane, series, &spans[j], near);
        // PowerPoint labels a ribbon seen in perspective at its back edge.
        let labelled = if plane.lens.is_some() {
            places(model, group, pair, plane, series, &spans[j], far)
        } else {
            points.clone()
        };
        let colour = canvas.accent(series.index);
        if group.three_d {
            // A ribbon in the series' own row.
            let behind = places(model, group, pair, plane, series, &spans[j], far);
            let front = canvas.colour_of(&series.format, colour);
            let known: Vec<_> = points
                .iter()
                .zip(&behind)
                .filter_map(|(a, b)| a.zip(*b))
                .collect();
            for pair in known.windows(2) {
                let ((a, a_behind), (b, b_behind)) = (pair[0], pair[1]);
                canvas.solid(Path::polygon(&[a, a_behind, b_behind, b]), front);
                canvas.hairline(a, b, faces(front).1, 0.75);
            }
        } else if group.lines {
            let mut run = Vec::new();
            let mut runs = Vec::new();
            for point in &points {
                match point {
                    Some(p) => run.push(*p),
                    None if model.blanks == Blanks::Span => {}
                    None => runs.push(std::mem::take(&mut run)),
                }
            }
            runs.push(run);
            let mut path = Path::new();
            for run in &runs {
                trace(&mut path, run, series.smooth);
            }
            canvas.stroke(&path, &series.format, Some((colour, SERIES_LINE)))?;
        }
        if !group.three_d {
            for (i, point) in points.iter().enumerate() {
                let Some(at) = *point else { continue };
                // Points are capped on reading, far below `u32`'s limit.
                let own = series.point(i as u32);
                if let Some(mark) = mark_of(canvas, group, series, own) {
                    marker(canvas, &mark, at)?;
                }
            }
        }
        crate::stats::decorate(canvas, model, series, &points, |along, value| {
            let along = match &pair.x_scale {
                Some(scale) => reversed(model, pair.x, scale.share(along)),
                // Categories count from 1 along a trend line.
                None => reversed(
                    model,
                    pair.x,
                    pair.categories.at.first().copied().unwrap_or(0.0)
                        + (along - 1.0) * pair.categories.band,
                ),
            };
            plane.at(along, reversed(model, pair.y, pair.scale.share(value)))
        })?;
        point_labels(model, group, series, &labelled, waiting);
    }
    let marked = |i: usize| -> Vec<(f64, f64)> {
        group
            .series
            .iter()
            .zip(&spans)
            .filter_map(|(s, spans)| {
                places(model, group, pair, plane, s, spans, 0.0)
                    .get(i)
                    .copied()
                    .flatten()
            })
            .collect()
    };
    let count = spans.iter().map(Vec::len).max().unwrap_or(0);
    let rules = group.drop_lines.is_some() || group.high_low_lines.is_some();
    let boxes = group.up_down_bars.as_ref();
    if rules || boxes.is_some() {
        for i in 0..count {
            let points = marked(i);
            let Some((top, bottom)) = range(points.iter().map(|p| p.1)) else {
                continue;
            };
            let x = points[0].0;
            if let Some(format) = &group.high_low_lines {
                let black = (Rgba::opaque(64, 64, 64), 0.75);
                canvas.segment((x, top), (x, bottom), format, Some(black))?;
            }
            if let Some(format) = &group.drop_lines {
                let floor = plane.at(0.0, pair.up(model, pair.crossing(model))).1;
                canvas.segment((x, top), (x, floor), format, Some(RULE))?;
            }
            if let (Some((up, down)), [open, .., close]) = (boxes, points.as_slice()) {
                let width =
                    pair.categories.band * plane.rect.width / (1.0 + group.gap_width / 100.0);
                // Higher on the page is a smaller `y`.
                let (format, fill) = if close.1 <= open.1 {
                    (up, Rgba::opaque(255, 255, 255))
                } else {
                    (down, Rgba::opaque(64, 64, 64))
                };
                canvas.block(
                    Rect {
                        x: x - width / 2.0,
                        y: open.1.min(close.1),
                        width,
                        height: (open.1 - close.1).abs(),
                    },
                    format,
                    Some(fill),
                    Some((Rgba::opaque(64, 64, 64), 0.75)),
                )?;
            }
        }
    }
    Ok(())
}

fn areas(
    canvas: &mut Canvas<'_>,
    model: &Model,
    group: &Group,
    pair: &Pair,
    plane: Plane,
    waiting: &mut Vec<Waiting>,
) -> Result<(), ChartError> {
    let spans = spans(model, group);
    let base = pair.crossing(model);
    let mut order: Vec<usize> = (0..group.series.len()).collect();
    if group.three_d && group.grouping == Grouping::Standard {
        order.reverse();
    }
    for &j in &order {
        let series = &group.series[j];
        let (near, far) = if group.three_d {
            plane.body(group, j, group.series.len())
        } else {
            (0.0, 0.0)
        };
        // Each point along the top and the foot, at the front of the body
        // and at its back.
        let mut upper = Vec::new();
        let mut lower = Vec::new();
        let mut behind = Vec::new();
        for (i, span) in spans[j].iter().enumerate() {
            let along = pair.along(model, i);
            let (from, to) = span.unwrap_or((base, base));
            let from = if stacked(group) { from } else { base };
            let (from, to) = (pair.up(model, from), pair.up(model, to));
            upper.push(plane.deep(along, to, near));
            lower.push(plane.deep(along, from, near));
            behind.push((plane.deep(along, to, far), plane.deep(along, from, far)));
        }
        let mut outline = upper.clone();
        outline.extend(lower.iter().rev());
        let colour = canvas.accent(series.index);
        // In a stack, only the last series has its top showing.
        if group.three_d {
            let front = canvas.colour_of(&series.format, colour);
            if let (Some(&top), Some(&foot), Some(&(top_behind, foot_behind))) =
                (upper.last(), lower.last(), behind.last())
            {
                canvas.solid(
                    Path::polygon(&[top, top_behind, foot_behind, foot]),
                    faces(front).1,
                );
            }
            let topmost = !stacked(group) || j + 1 == group.series.len();
            for (i, edge) in upper.windows(2).enumerate().filter(|_| topmost) {
                let (a, b) = (edge[0], edge[1]);
                canvas.solid(
                    Path::polygon(&[a, behind[i].0, behind[i + 1].0, b]),
                    faces(front).0,
                );
            }
        }
        let path = Path::polygon(&outline);
        canvas.fill(&path, &series.format, Some(colour))?;
        canvas.stroke(&path, &series.format, None)?;
        let middles: Vec<_> = upper
            .iter()
            .zip(&lower)
            .map(|(a, b)| Some((a.0, (a.1 + b.1) / 2.0)))
            .collect();
        for (i, point) in middles.iter().enumerate() {
            let Some(at) = *point else { continue };
            if let Some((words, labels)) = draw::label_text(model, group, series, i, 0.0) {
                waiting.push(Waiting {
                    words,
                    labels,
                    at,
                    hold: CENTRE,
                });
            }
        }
    }
    Ok(())
}

fn bubbles(
    canvas: &mut Canvas<'_>,
    model: &Model,
    group: &Group,
    pair: &Pair,
    plane: Plane,
    waiting: &mut Vec<Waiting>,
) -> Result<(), ChartError> {
    let largest = group
        .series
        .iter()
        .flat_map(|s| s.sizes.iter().flatten())
        .fold(0.0f64, |m, &v| m.max(v));
    let widest =
        plane.rect.width.min(plane.rect.height) * BUBBLE_SHARE * group.bubble_scale / 100.0;
    let spans = spans(model, group);
    for (series, spans) in group.series.iter().zip(&spans) {
        let points = places(model, group, pair, plane, series, spans, 0.0);
        let colour = canvas.accent(series.index);
        for (i, point) in points.iter().enumerate() {
            let Some(at) = *point else { continue };
            let size = series.sizes.get(i).copied().flatten().unwrap_or(1.0);
            if size <= 0.0 {
                continue;
            }
            // A bubble's area, not its width, follows its value.
            let across = if largest > 0.0 {
                widest * (size / largest).sqrt()
            } else {
                widest / 2.0
            };
            let path = Path::ellipse(Rect {
                x: at.0 - across / 2.0,
                y: at.1 - across / 2.0,
                width: across,
                height: across,
            });
            // Points are capped on reading, far below `u32`'s limit.
            let format = series.point(i as u32).map_or(&series.format, |p| &p.format);
            canvas.fill(&path, format, Some(colour))?;
            canvas.stroke(&path, format, None)?;
            if let Some((words, labels)) = draw::label_text(model, group, series, i, 0.0) {
                // Beside the bubble, clear of its rim.
                let (at, hold) = match labels.place.unwrap_or(LabelPlace::Right) {
                    LabelPlace::Centre => (at, CENTRE),
                    LabelPlace::Above => ((at.0, at.1 - across / 2.0), BOTTOM),
                    LabelPlace::Below => ((at.0, at.1 + across / 2.0), TOP),
                    LabelPlace::Left => ((at.0 - across / 2.0 - 4.0, at.1), RIGHT),
                    _ => ((at.0 + across / 2.0 + 4.0, at.1), LEFT),
                };
                waiting.push(Waiting {
                    words,
                    labels,
                    at,
                    hold,
                });
            }
        }
    }
    Ok(())
}

/// The names along the depth of a chart whose series stand one behind
/// another, where it has a series axis.
fn series_names(canvas: &mut Canvas<'_>, model: &Model, plane: Plane) -> Result<(), ChartError> {
    let axis = model
        .axes
        .iter()
        .find(|a| a.kind == AxisKind::Series && !a.deleted && !a.no_labels);
    let group = model
        .groups
        .iter()
        .find(|g| g.three_d && g.grouping == Grouping::Standard);
    let (Some(axis), Some(group)) = (axis, group) else {
        return Ok(());
    };
    let look = axis.look.over(&model.look);
    let (right, foot) = (
        plane.rect.x + plane.rect.width,
        plane.rect.y + plane.rect.height,
    );
    for (j, series) in group.series.iter().enumerate() {
        let along = (j as f64 + 0.5) / group.series.len() as f64;
        let (x, y) = match plane.lens {
            Some(lens) => lens.at(1.0, 0.0, along),
            None => (right + plane.depth.0 * along, foot - plane.depth.1 * along),
        };
        let at = (x + TICK, y);
        canvas.write(&draw::name_of(series), &look, at, LEFT, 0.0)?;
    }
    Ok(())
}

/// How far the back wall of a three-dimensional chart is from its front.
fn depth(model: &Model, pairs: &[Pair], rect: Rect) -> (f64, f64) {
    let Some(group) = model.groups.iter().find(|g| g.three_d) else {
        return (0.0, 0.0);
    };
    let view = model.view;
    let turn = view.map_or(VIEW.1, |v| v.rotate_y).to_radians();
    let tilt = view.map_or(VIEW.0, |v| v.rotate_x).to_radians();
    let band = pairs.first().map_or(0.1, |p| p.categories.band);
    let count = group.series.len().max(1) as f64;
    // A row is as deep as one bar is wide, and rows stand one behind another.
    let (rows, beside) = match group.grouping {
        Grouping::Standard => (count, 1.0),
        Grouping::Clustered => (1.0, count),
        _ => (1.0, 1.0),
    };
    let along = if group.horizontal {
        rect.height
    } else {
        rect.width
    };
    let percent = view.map_or(100.0, |v| v.depth) / 100.0;
    let long = along * band / (beside + group.gap_width / 100.0) * rows * percent;
    let long = long.min(rect.width.min(rect.height));
    (
        (long * turn.sin().abs()).min(rect.width * DEPTH_SHARE),
        (long * tilt.sin().abs()).min(rect.height * DEPTH_SHARE),
    )
}

/// The part of `room` the data is drawn in, inside the axes' labels and the
/// data table, or where the chart's own layout puts it.
pub(crate) fn plot_rect(
    canvas: &mut Canvas<'_>,
    model: &Model,
    room: Rect,
    manual: Option<(Rect, bool)>,
) -> Result<Rect, ChartError> {
    let horizontal = model.groups.iter().any(|g| g.horizontal);
    let size = canvas.size_of(&model.look);
    let mut room = room;
    let table = crate::table::height(canvas, model)?;
    room.height -= table;
    let first = pairs(model, (room.width, room.height), size);
    let rect = match manual {
        Some((rect, true)) => rect,
        Some((rect, false)) => inside(canvas, model, &first, rect, horizontal)?,
        None => {
            let mut rect = inside(canvas, model, &first, room, horizontal)?;
            if table > 0.0 {
                let head = crate::table::head_width(canvas, model)?;
                let shift = (room.x + head - rect.x).max(0.0);
                rect.x += shift;
                rect.width -= shift;
            }
            rect
        }
    };
    let mut rect = rect;
    if manual.is_none() {
        let named = model
            .axes
            .iter()
            .any(|a| a.kind == AxisKind::Series && !a.deleted && !a.no_labels);
        if named {
            let mut widest = 0f64;
            for series in model.groups.iter().flat_map(|g| &g.series) {
                widest = widest.max(canvas.measure(&draw::name_of(series), &model.look)?.0);
            }
            rect.width = (rect.width - widest - PAD).max(1.0);
        }
    }
    Ok(rect)
}

/// The series axis of a chart seen in perspective: its line along the side
/// of the floor, with a mark at each of `marks`, shares of the depth.
pub(crate) fn series_axis(
    canvas: &mut Canvas<'_>,
    model: &Model,
    lens: Lens,
    marks: &[f64],
) -> Result<(), ChartError> {
    let Some(axis) = model
        .axes
        .iter()
        .find(|a| a.kind == AxisKind::Series && !a.deleted)
    else {
        return Ok(());
    };
    canvas.segment(
        lens.at(1.0, 0.0, 0.0),
        lens.at(1.0, 0.0, 1.0),
        &axis.format,
        Some(RULE),
    )?;
    if axis.major_mark != TickMark::None {
        for &back in marks {
            let p = lens.at(1.0, 0.0, back);
            canvas.segment(p, (p.0 + TICK, p.1), &axis.format, Some(RULE))?;
        }
    }
    Ok(())
}

/// The view of a chart whose three-dimensional lines and areas are seen in
/// perspective.
fn lens(canvas: &Canvas<'_>, model: &Model, rect: Rect) -> Option<Lens> {
    let view = model.view.filter(|v| !v.right_angle)?;
    let deep = || model.groups.iter().filter(|g| g.three_d);
    let group = deep().next()?;
    if deep().any(|g| g.plot == Plot::Bar) {
        canvas.report("the perspective of a 3-D bar chart");
        return None;
    }
    if let Some(why) = crate::view::refusal(&view) {
        canvas.report(why);
        return None;
    }
    let categories = group
        .series
        .iter()
        .map(|s| s.values.len())
        .max()
        .unwrap_or(0)
        .max(1);
    let rows = if group.grouping == Grouping::Standard {
        group.series.len().max(1)
    } else {
        1
    };
    // A row is as deep as a category is wide.
    let depth = view.depth / 100.0 * rows as f64 / categories as f64;
    Some(Lens::new(&view, rect, depth.max(f64::EPSILON)))
}

pub fn draw(
    canvas: &mut Canvas<'_>,
    model: &Model,
    room: Rect,
    manual: Option<(Rect, bool)>,
) -> Result<(), ChartError> {
    let horizontal = model.groups.iter().any(|g| g.horizontal);
    let size = canvas.size_of(&model.look);
    let rect = plot_rect(canvas, model, room, manual)?;
    let pairs = pairs(model, (rect.width, rect.height), size);
    let lens = lens(canvas, model, rect);
    let (dx, dy) = match lens {
        Some(_) => (0.0, 0.0),
        None => depth(model, &pairs, rect),
    };
    let plane = Plane {
        lens,
        rect: Rect {
            x: rect.x,
            y: rect.y + dy,
            width: rect.width - dx,
            height: rect.height - dy,
        },
        horizontal,
        depth: (dx, dy),
    };
    if plane.flat() {
        canvas.block(plane.rect, &model.plot, None, None)?;
    } else {
        let wall = Path::polygon(&[
            plane.deep(0.0, 1.0, 1.0),
            plane.deep(1.0, 1.0, 1.0),
            plane.deep(1.0, 0.0, 1.0),
            plane.deep(0.0, 0.0, 1.0),
        ]);
        let floor = Path::polygon(&[
            plane.deep(0.0, 0.0, 0.0),
            plane.deep(0.0, 0.0, 1.0),
            plane.deep(1.0, 0.0, 1.0),
            plane.deep(1.0, 0.0, 0.0),
        ]);
        // The floor of bars that lie down is under their values' axis.
        let (wall, floor) = if plane.horizontal {
            let r = plane.rect;
            let (left, bottom, right) = (r.x, r.y + r.height, r.x + r.width);
            (
                Path::polygon(&[
                    (left + dx, r.y - dy),
                    (right + dx, r.y - dy),
                    (right + dx, bottom - dy),
                    (left + dx, bottom - dy),
                ]),
                Path::polygon(&[
                    (left, bottom),
                    (left + dx, bottom - dy),
                    (right + dx, bottom - dy),
                    (right, bottom),
                ]),
            )
        } else {
            (wall, floor)
        };
        canvas.fill(&wall, &model.wall, None)?;
        canvas.stroke(&wall, &model.wall, None)?;
        canvas.fill(&floor, &model.floor, None)?;
        canvas.stroke(&floor, &model.floor, Some(RULE))?;
    }
    if let Some(pair) = pairs.first() {
        gridlines(canvas, model, pair, plane)?;
    }
    if let Some(lens) = plane.lens {
        let rows = model
            .groups
            .iter()
            .find(|g| g.three_d && g.grouping == Grouping::Standard)
            .map_or(1, |g| g.series.len().max(1));
        let marks: Vec<f64> = (0..=rows).map(|j| j as f64 / rows as f64).collect();
        series_axis(canvas, model, lens, &marks)?;
    }
    series_names(canvas, model, plane)?;
    let mut waiting = Vec::new();
    // Areas lie under bars, and bars under lines.
    let rank = |g: &Group| match g.plot {
        Plot::Area => 0,
        Plot::Bar => 1,
        _ => 2,
    };
    let mut groups: Vec<&Group> = model.groups.iter().collect();
    groups.sort_by_key(|g| rank(g));
    for group in groups {
        let key = axes_of(model, group);
        let Some(pair) = pairs.iter().find(|p| (p.x, p.y) == key) else {
            continue;
        };
        match group.plot {
            Plot::Bar => bars(canvas, model, group, pair, plane, &mut waiting)?,
            Plot::Area => areas(canvas, model, group, pair, plane, &mut waiting)?,
            Plot::Line | Plot::Scatter | Plot::Stock => {
                lines(canvas, model, group, pair, plane, &mut waiting)?;
            }
            Plot::Bubble => bubbles(canvas, model, group, pair, plane, &mut waiting)?,
            _ => canvas.report("a pie or radar over a chart with axes"),
        }
    }
    for (n, pair) in pairs.iter().enumerate() {
        axis(canvas, model, pair, false, n > 0, plane)?;
        axis(canvas, model, pair, true, n > 0, plane)?;
    }
    for label in waiting {
        draw::label(
            canvas,
            &model.look,
            &label.words,
            &label.labels,
            label.at,
            label.hold,
        )?;
    }
    if let Some(pair) = pairs.first() {
        crate::table::draw(canvas, model, plane.rect, pair.categories.labels.len())?;
    }
    Ok(())
}
