// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The newer chart kinds drawn: waterfall, histogram, Pareto, box and
//! whisker and funnel here, treemap and sunburst in `chartex_tree`.

use kernkraft_drawing::Colour;
use kernkraft_scene::{Path, Rect, Rgba, Step};

use crate::canvas::{shade, Canvas, Hold, Surface, BOTTOM, CENTRE, LEFT, RIGHT, TOP};
use crate::chartex::{Axis, Binning, ChartEx, Layout, Series};
use crate::draw::PAD;
use crate::format;
use crate::model::{Format, TextLook};
use crate::scale::{Asked, Scale};
use crate::{chartex_tree, ChartError};

/// What a chart with a title element and no words of its own says.
const DEFAULT_TITLE: &str = "Chart Title";
/// A title with no size of its own.
const TITLE_SIZE: f64 = 14.0;
/// The gap between categories as a share of a bar where the axis says none.
const GAP: f64 = 0.5;
/// The room between a key, its words and the next entry, and the key's side,
/// in shares of the text's size.
const KEY_SIDE: f64 = 0.55;
const KEY_GAP: f64 = 0.35;
const ENTRY_GAP: f64 = 1.0;
const GRID: Rgba = Rgba::opaque(217, 217, 217);
pub(crate) const WHITE: Rgba = Rgba::opaque(255, 255, 255);
const HAIR: f64 = 0.75;
/// The room between an axis and its labels.
const TICK_ROOM: f64 = 4.0;
/// A percentage axis is marked every tenth.
const PERCENT_UNIT: f64 = 0.1;
const LINE_WIDTH: f64 = 2.25;
/// The radius of an outlier's or mean's mark.
const DOT: f64 = 1.5;
/// The reach of a whisker past the box, in box heights (Tukey's fences, as
/// Excel uses them).
const FENCE: f64 = 1.5;
/// Scott's rule's factor for a histogram's bin width.
const SCOTT: f64 = 3.5;
/// More bins than can be seen.
const MOST_BINS: usize = 1000;
/// The share of its slot a box takes, leaving a gap beside it.
const BOX_SHARE: f64 = 0.92;

/// One bar standing from `from` to `to` in its category's band.
struct Bar {
    from: f64,
    to: f64,
    colour: Rgba,
    format: Format,
    label: Option<String>,
}

/// The value axis's scale, labels and room.
struct Frame {
    plot: Rect,
    scale: Scale,
}

impl Frame {
    fn y(&self, value: f64) -> f64 {
        self.plot.y + self.plot.height * (1.0 - self.scale.share(value))
    }
}

fn value_text(code: Option<&str>, value: f64) -> String {
    format::number(code.unwrap_or("General"), value, false).text
}

fn title(canvas: &mut Canvas<'_>, model: &ChartEx, room: &mut Rect) -> Result<(), ChartError> {
    let Some(title) = &model.title else {
        return Ok(());
    };
    let words = if title.words.is_empty() {
        DEFAULT_TITLE
    } else {
        &title.words
    };
    let look = title.look.over(&TextLook {
        size: Some(TITLE_SIZE),
        ..model.look.clone()
    });
    let (_, height) = canvas.measure(words, &look)?;
    canvas.write(words, &look, (room.x + room.width / 2.0, room.y), TOP, 0.0)?;
    room.y += height + PAD;
    room.height -= height + PAD;
    Ok(())
}

/// An axis title's words, look and height.
fn axis_title(
    canvas: &Canvas<'_>,
    model: &ChartEx,
    axis: Option<&Axis>,
) -> Result<Option<(String, TextLook, f64)>, ChartError> {
    let Some(title) = axis.filter(|a| !a.hidden).and_then(|a| a.title.as_ref()) else {
        return Ok(None);
    };
    let words = if title.words.is_empty() {
        "Axis Title".to_owned()
    } else {
        title.words.clone()
    };
    let look = title.look.over(&model.look);
    let height = canvas.measure(&words, &look)?.1;
    Ok(Some((words, look, height)))
}

/// The legend's words and colours: what a waterfall's colours stand for, a
/// treemap's branches, or the series.
fn entries(canvas: &Canvas<'_>, model: &ChartEx) -> Vec<(String, Rgba)> {
    match model.series.first().map(|s| s.layout) {
        Some(Layout::Waterfall) => ["Increase", "Decrease", "Total"]
            .iter()
            .zip(0..)
            .map(|(w, i)| ((*w).to_owned(), canvas.accent(i)))
            .collect(),
        Some(Layout::Treemap | Layout::Sunburst) => chartex_tree::branches(model)
            .into_iter()
            .zip(0..)
            .map(|(w, i)| (w, canvas.accent(i)))
            .collect(),
        _ => model
            .series
            .iter()
            .filter(|s| !s.hidden && s.layout != Layout::ParetoLine)
            .zip(0..)
            .map(|(s, i)| (s.name.clone(), canvas.accent(i)))
            .collect(),
    }
}

fn legend(canvas: &mut Canvas<'_>, model: &ChartEx, room: &mut Rect) -> Result<(), ChartError> {
    let Some(look) = &model.legend else {
        return Ok(());
    };
    let look = look.over(&model.look);
    let size = canvas.size_of(&look);
    let entries = entries(canvas, model);
    let mut widths = Vec::with_capacity(entries.len());
    let mut height: f64 = 0.0;
    for (words, _) in &entries {
        let (w, h) = canvas.measure(words, &look)?;
        widths.push(w + size * (KEY_SIDE + KEY_GAP));
        height = height.max(h);
    }
    let across: f64 =
        widths.iter().sum::<f64>() + size * ENTRY_GAP * widths.len().saturating_sub(1) as f64;
    let mut x = room.x + (room.width - across) / 2.0;
    let middle = room.y + height / 2.0;
    for ((words, colour), width) in entries.iter().zip(widths) {
        let side = size * KEY_SIDE;
        canvas.solid(
            Path::rect(Rect {
                x,
                y: middle - side / 2.0,
                width: side,
                height: side,
            }),
            *colour,
        );
        canvas.write(
            words,
            &look,
            (x + size * (KEY_SIDE + KEY_GAP), middle),
            LEFT,
            0.0,
        )?;
        x += width + size * ENTRY_GAP;
    }
    room.y += height + PAD;
    room.height -= height + PAD;
    Ok(())
}

/// Lays out the value axis and category labels, and draws them with the
/// gridlines. `values` are the lowest and highest to be shown.
fn axes(
    canvas: &mut Canvas<'_>,
    model: &ChartEx,
    room: Rect,
    values: (f64, f64),
    categories: &[String],
    code: Option<&str>,
) -> Result<Frame, ChartError> {
    let none = Axis::default();
    let value = model
        .axes
        .iter()
        .find(|a| a.is_value && !a.percentage)
        .unwrap_or(&none);
    let category = model.axes.iter().find(|a| !a.is_value);
    let percent = model.axes.iter().find(|a| a.percentage && !a.hidden);
    let scale = Scale::of(
        values.0,
        values.1,
        &Asked {
            min: value.min,
            max: value.max,
            major: value.major,
            // PowerPoint leaves none past the largest value here.
            headroom: false,
            ..Asked::default()
        },
    );
    let code = value.number_format.as_deref().or(code);
    let look = value.look.over(&model.look);
    let marks = scale.majors();
    let mut left: f64 = 0.0;
    let mut high: f64 = 0.0;
    for &mark in &marks {
        let (w, h) = canvas.measure(&value_text(code, mark), &look)?;
        left = left.max(w);
        high = high.max(h);
    }
    if value.hidden {
        left = 0.0;
    }
    let right = match percent {
        Some(_) => canvas.measure("100%", &look)?.0 + TICK_ROOM,
        None => 0.0,
    };
    let value_title = axis_title(canvas, model, Some(value))?;
    let category_title = axis_title(canvas, model, category)?;
    let beside = value_title.as_ref().map_or(0.0, |t| t.2 + PAD);
    let beneath = category_title.as_ref().map_or(0.0, |t| t.2 + PAD);
    // Labels wider than their bands are turned.
    let across = (room.width - beside - left - TICK_ROOM - right) / categories.len().max(1) as f64;
    let category_look = category.map_or_else(|| model.look.clone(), |a| a.look.over(&model.look));
    let mut widest: f64 = 0.0;
    for words in categories {
        widest = widest.max(canvas.measure(words, &category_look)?.0);
    }
    let turned = widest > across;
    let below = TICK_ROOM
        + if turned {
            (widest + high) * std::f64::consts::FRAC_1_SQRT_2
        } else {
            high
        };
    let plot = Rect {
        x: room.x + beside + left + TICK_ROOM,
        y: room.y + high / 2.0,
        width: (room.width - beside - left - TICK_ROOM - right).max(1.0),
        height: (room.height - beneath - below - high / 2.0).max(1.0),
    };
    if let Some((words, look, height)) = &value_title {
        let middle = (room.x + height / 2.0, plot.y + plot.height / 2.0);
        canvas.write(words, look, middle, CENTRE, -90.0)?;
    }
    if let Some((words, look, _)) = &category_title {
        let under = (plot.x + plot.width / 2.0, plot.y + plot.height + below);
        canvas.write(words, look, under, TOP, 0.0)?;
    }
    let frame = Frame { plot, scale };
    for &mark in &marks {
        let y = frame.y(mark);
        if value.gridlines {
            canvas.hairline((plot.x, y), (plot.x + plot.width, y), GRID, HAIR);
        }
        if !value.hidden {
            canvas.write(
                &value_text(code, mark),
                &look,
                (plot.x - TICK_ROOM, y),
                RIGHT,
                0.0,
            )?;
        }
    }
    if percent.is_some() {
        for i in 0..=10u32 {
            let share = f64::from(i) * PERCENT_UNIT;
            canvas.write(
                &value_text(Some("0%"), share),
                &look,
                (
                    plot.x + plot.width + TICK_ROOM,
                    plot.y + plot.height * (1.0 - share),
                ),
                LEFT,
                0.0,
            )?;
        }
    }
    let foot = plot.y + plot.height;
    canvas.hairline((plot.x, foot), (plot.x + plot.width, foot), GRID, HAIR);
    if category.is_none_or(|a| !a.hidden) {
        let band = plot.width / categories.len().max(1) as f64;
        let (hold, turn) = if turned {
            (Hold { x: 1.0, y: 0.0 }, -45.0)
        } else {
            (TOP, 0.0)
        };
        for (i, words) in categories.iter().enumerate() {
            let x = plot.x + band * (i as f64 + 0.5);
            canvas.write(words, &category_look, (x, foot + TICK_ROOM), hold, turn)?;
        }
    }
    Ok(frame)
}

fn gap_of(model: &ChartEx) -> f64 {
    model
        .axes
        .iter()
        .find_map(|a| a.gap_width)
        .map_or(GAP, |g| g.max(0.0))
}

/// Draws one bar in each category's band.
fn bars(
    canvas: &mut Canvas<'_>,
    model: &ChartEx,
    frame: &Frame,
    bars: &[Bar],
    look: &TextLook,
    connectors: bool,
) -> Result<(), ChartError> {
    let gap = gap_of(model);
    let band = frame.plot.width / bars.len().max(1) as f64;
    let width = band / (1.0 + gap);
    let mut last: Option<(f64, f64)> = None;
    for (i, bar) in bars.iter().enumerate() {
        let x = frame.plot.x + band * i as f64 + (band - width) / 2.0;
        let (top, bottom) = (frame.y(bar.from.max(bar.to)), frame.y(bar.from.min(bar.to)));
        let rect = Rect {
            x,
            y: top,
            width,
            height: bottom - top,
        };
        // Bars that touch are told apart by a white edge.
        let edge = (gap == 0.0).then_some((WHITE, HAIR));
        canvas.block(rect, &bar.format, Some(bar.colour), edge)?;
        let end = frame.y(bar.to);
        if let (true, Some((x0, y0))) = (connectors, last) {
            canvas.hairline((x0, y0), (x, y0), GRID, HAIR);
        }
        last = Some((x + width, end));
        if let Some(words) = &bar.label {
            let (at, hold): (f64, Hold) = if bar.to < bar.from {
                (bottom + 1.0, TOP)
            } else {
                (top - 1.0, BOTTOM)
            };
            canvas.write(words, look, (x + width / 2.0, at), hold, 0.0)?;
        }
    }
    Ok(())
}

fn format_of(series: &Series, point: u32) -> Format {
    series
        .points
        .iter()
        .find(|p| p.0 == point)
        .map_or_else(|| series.format.clone(), |p| p.1.clone())
}

/// The names of a data's categories, at the level nearest the points.
fn names(model: &ChartEx, series: &Series) -> Vec<String> {
    model
        .data(series.data)
        .and_then(|d| d.levels.first().cloned())
        .unwrap_or_default()
}

fn values_of(model: &ChartEx, series: &Series) -> Vec<Option<f64>> {
    model
        .data(series.data)
        .map(|d| d.values.clone())
        .unwrap_or_default()
}

fn label_of(model: &ChartEx, series: &Series, value: f64, name: &str) -> Option<String> {
    let labels = series.labels.as_ref()?;
    let data_code = model.data(series.data).and_then(|d| d.format.as_deref());
    let mut parts = Vec::new();
    if labels.series {
        parts.push(series.name.clone());
    }
    if labels.category {
        parts.push(name.to_owned());
    }
    if labels.value {
        parts.push(value_text(
            labels.number_format.as_deref().or(data_code),
            value,
        ));
    }
    (!parts.is_empty()).then(|| parts.join(", "))
}

fn label_look(model: &ChartEx, series: &Series) -> TextLook {
    series
        .labels
        .as_ref()
        .map_or_else(|| model.look.clone(), |l| l.look.over(&model.look))
}

fn data_code<'a>(model: &'a ChartEx, series: &Series) -> Option<&'a str> {
    model
        .data(series.data)
        .and_then(|d| d.format.as_deref())
        .filter(|c| !c.is_empty())
}

fn waterfall(
    canvas: &mut Canvas<'_>,
    model: &ChartEx,
    series: &Series,
    room: Rect,
) -> Result<(), ChartError> {
    let names = names(model, series);
    let mut total = 0.0;
    let mut out = Vec::new();
    let mut reach = (0.0_f64, 0.0_f64);
    for (i, value) in (0u32..).zip(values_of(model, series)) {
        let value = value.unwrap_or(0.0);
        let subtotal = series.subtotals.contains(&i);
        let (from, to, kind) = if subtotal {
            total = value;
            (0.0, value, 2)
        } else {
            let from = total;
            total += value;
            (from, total, u32::from(value < 0.0))
        };
        reach = (reach.0.min(to), reach.1.max(to).max(from));
        let name = names.get(i as usize).map_or("", String::as_str);
        out.push(Bar {
            from,
            to,
            colour: canvas.accent(kind),
            format: format_of(series, i),
            label: label_of(model, series, value, name),
        });
    }
    let frame = axes(canvas, model, room, reach, &names, data_code(model, series))?;
    let look = label_look(model, series);
    bars(canvas, model, &frame, &out, &look, series.connectors)
}

/// The bins of a histogram as their words and counts.
fn bins(values: &[f64], binning: &Binning) -> Vec<(String, usize)> {
    let under = binning.underflow;
    let over = binning.overflow;
    let inside: Vec<f64> = values
        .iter()
        .copied()
        .filter(|&v| under.is_none_or(|u| v > u) && over.is_none_or(|o| v <= o))
        .collect();
    let low = under.unwrap_or_else(|| inside.iter().copied().fold(f64::INFINITY, f64::min));
    let high = over.unwrap_or_else(|| inside.iter().copied().fold(f64::NEG_INFINITY, f64::max));
    let mut out = Vec::new();
    if let Some(u) = under {
        let count = values.iter().filter(|&&v| v <= u).count();
        out.push((format!("\u{2264}{}", format::general(u)), count));
    }
    if low.is_finite() && high.is_finite() && high >= low {
        let width = bin_width(&inside, binning, high - low);
        // At least one bin, and no more than can be seen.
        let number = (((high - low) / width - 1e-9).ceil().max(1.0) as usize).min(MOST_BINS);
        let width = if number == MOST_BINS {
            (high - low) / MOST_BINS as f64
        } else {
            width
        };
        let mut counts = vec![0usize; number];
        for &v in &inside {
            let along = (v - low) / width;
            let at = if binning.closed_right {
                (along - 1e-9).ceil() - 1.0
            } else {
                (along + 1e-9).floor()
            };
            counts[(at.max(0.0) as usize).min(number - 1)] += 1;
        }
        for (i, count) in counts.into_iter().enumerate() {
            let from = format::general(low + width * i as f64);
            let to = format::general(low + width * (i + 1) as f64);
            let words = if binning.closed_right {
                let open = if i == 0 && under.is_none() { '[' } else { '(' };
                format!("{open}{from}, {to}]")
            } else {
                let last = i + 1 == number && over.is_none();
                let close = if last { ']' } else { ')' };
                format!("[{from}, {to}{close}")
            };
            out.push((words, count));
        }
    }
    if let Some(o) = over {
        let count = values.iter().filter(|&&v| v > o).count();
        out.push((format!(">{}", format::general(o)), count));
    }
    out
}

/// The file's bin width or count, or Scott's rule at two figures.
fn bin_width(values: &[f64], binning: &Binning, span: f64) -> f64 {
    if let Some(size) = binning.size.filter(|&s| s > 0.0) {
        return size;
    }
    let whole = if span > 0.0 { span } else { 1.0 };
    if let Some(count) = binning.count {
        return whole / f64::from(count.max(1));
    }
    let n = values.len() as f64;
    let mean = values.iter().sum::<f64>() / n;
    let spread = values.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (n - 1.0);
    let raw = SCOTT * spread.sqrt() / n.cbrt();
    if !(raw.is_finite() && raw > 0.0) {
        return whole;
    }
    let unit = 10f64.powf(raw.log10().floor() - 1.0);
    (raw / unit).round() * unit
}

/// A column chart, a histogram or a Pareto chart.
fn columns(
    canvas: &mut Canvas<'_>,
    model: &ChartEx,
    series: &Series,
    room: Rect,
) -> Result<(), ChartError> {
    let values = values_of(model, series);
    let line = model.series.iter().find(|s| s.layout == Layout::ParetoLine);
    let mut columns: Vec<(String, f64)> = if let Some(binning) = &series.binning {
        let numbers: Vec<f64> = values.iter().copied().flatten().collect();
        bins(&numbers, binning)
            .into_iter()
            .map(|(words, count)| (words, count as f64))
            .collect()
    } else if series.aggregation {
        let mut sums: Vec<(String, f64)> = Vec::new();
        for (name, value) in names(model, series).into_iter().zip(&values) {
            let value = value.unwrap_or(0.0);
            match sums.iter_mut().find(|s| s.0 == name) {
                Some(sum) => sum.1 += value,
                None => sums.push((name, value)),
            }
        }
        sums
    } else {
        let names = names(model, series);
        values
            .iter()
            .enumerate()
            .map(|(i, v)| (names.get(i).cloned().unwrap_or_default(), v.unwrap_or(0.0)))
            .collect()
    };
    if line.is_some() {
        columns.sort_by(|a, b| b.1.total_cmp(&a.1));
    }
    let reach = columns
        .iter()
        .fold((0.0_f64, 0.0_f64), |r, c| (r.0.min(c.1), r.1.max(c.1)));
    let names: Vec<String> = columns.iter().map(|c| c.0.clone()).collect();
    let colour = canvas.accent(0);
    let out: Vec<Bar> = (0u32..)
        .zip(&columns)
        .map(|(i, (name, value))| Bar {
            from: 0.0,
            to: *value,
            colour,
            format: format_of(series, i),
            label: label_of(model, series, *value, name),
        })
        .collect();
    let code = if series.binning.is_some() {
        None
    } else {
        data_code(model, series)
    };
    let frame = axes(canvas, model, room, reach, &names, code)?;
    let look = label_look(model, series);
    bars(canvas, model, &frame, &out, &look, false)?;
    let Some(line) = line.filter(|l| !l.hidden) else {
        return Ok(());
    };
    let whole: f64 = columns.iter().map(|c| c.1.max(0.0)).sum();
    if whole <= 0.0 {
        return Ok(());
    }
    let band = frame.plot.width / columns.len() as f64;
    let mut path = Path::new();
    let mut so_far = 0.0;
    for (i, (_, value)) in columns.iter().enumerate() {
        so_far += value.max(0.0);
        let at = (
            frame.plot.x + band * (i as f64 + 0.5),
            frame.plot.y + frame.plot.height * (1.0 - so_far / whole),
        );
        if i == 0 {
            path.move_to(at);
        } else {
            path.line_to(at);
        }
    }
    let colour = canvas.accent(1);
    canvas.stroke(&path, &line.format, Some((colour, LINE_WIDTH)))
}

/// The value a share `p` of the way through `sorted`, as Excel's
/// `QUARTILE.EXC` or `QUARTILE.INC`.
fn quantile(sorted: &[f64], p: f64, exclusive: bool) -> f64 {
    let n = sorted.len() as f64;
    let rank = if exclusive {
        p * (n + 1.0)
    } else {
        p * (n - 1.0) + 1.0
    };
    let rank = rank.clamp(1.0, n);
    // Within 1..=n, so within the slice.
    let below = sorted[rank.floor() as usize - 1];
    let above = sorted[rank.ceil() as usize - 1];
    below + (above - below) * rank.fract()
}

fn boxes(canvas: &mut Canvas<'_>, model: &ChartEx, room: Rect) -> Result<(), ChartError> {
    let shown: Vec<&Series> = model
        .series
        .iter()
        .filter(|s| !s.hidden && s.layout == Layout::BoxWhisker)
        .collect();
    let mut categories: Vec<String> = Vec::new();
    let mut reach = (f64::INFINITY, f64::NEG_INFINITY);
    // By series and then category, each sorted.
    let mut groups: Vec<Vec<(String, Vec<f64>)>> = Vec::new();
    for series in &shown {
        let mut own: Vec<(String, Vec<f64>)> = Vec::new();
        for (name, value) in names(model, series)
            .into_iter()
            .zip(values_of(model, series))
        {
            let Some(value) = value else {
                continue;
            };
            reach = (reach.0.min(value), reach.1.max(value));
            if !categories.contains(&name) {
                categories.push(name.clone());
            }
            match own.iter_mut().find(|g| g.0 == name) {
                Some(group) => group.1.push(value),
                None => own.push((name, vec![value])),
            }
        }
        for group in &mut own {
            group.1.sort_by(f64::total_cmp);
        }
        groups.push(own);
    }
    if categories.is_empty() {
        return Ok(());
    }
    let code = shown.first().and_then(|s| data_code(model, s));
    let frame = axes(canvas, model, room, reach, &categories, code)?;
    let gap = gap_of(model);
    let band = frame.plot.width / categories.len() as f64;
    let together = band / (1.0 + gap);
    let slot = together / shown.len() as f64;
    for ((i, series), own) in (0u32..).zip(&shown).zip(&groups) {
        let colour = canvas.accent(i);
        let edge = shade(colour, -0.25);
        for (name, values) in own {
            let Some(at) = categories.iter().position(|c| c == name) else {
                continue;
            };
            let x = frame.plot.x + band * at as f64 + (band - together) / 2.0 + slot * f64::from(i);
            let middle = x + slot / 2.0;
            let exclusive = series.quartile_exclusive;
            let first = quantile(values, 0.25, exclusive);
            let second = quantile(values, 0.5, exclusive);
            let third = quantile(values, 0.75, exclusive);
            let fence = (third - first) * FENCE;
            let far = |v: f64| v < first - fence || v > third + fence;
            let near = || values.iter().copied().filter(|&v| !far(v));
            let least = near().fold(first, f64::min);
            let most = near().fold(third, f64::max);
            for (end, from) in [(least, first), (most, third)] {
                canvas.hairline((middle, frame.y(from)), (middle, frame.y(end)), edge, HAIR);
                canvas.hairline(
                    (middle - slot / 4.0, frame.y(end)),
                    (middle + slot / 4.0, frame.y(end)),
                    edge,
                    HAIR,
                );
            }
            let width = slot * BOX_SHARE;
            let rect = Rect {
                x: middle - width / 2.0,
                y: frame.y(third),
                width,
                height: frame.y(first) - frame.y(third),
            };
            canvas.block(rect, &series.format, Some(colour), Some((edge, HAIR)))?;
            canvas.hairline(
                (rect.x, frame.y(second)),
                (rect.x + width, frame.y(second)),
                edge,
                HAIR,
            );
            for &v in values {
                let outlier = far(v);
                if outlier && series.outliers || !outlier && series.inner_points {
                    dot(canvas, (middle, frame.y(v)), colour);
                }
            }
            let mean = values.iter().sum::<f64>() / values.len() as f64;
            if series.mean_marker {
                let y = frame.y(mean);
                for turn in [-1.0, 1.0] {
                    canvas.hairline(
                        (middle - DOT, y - DOT * turn),
                        (middle + DOT, y + DOT * turn),
                        edge,
                        HAIR,
                    );
                }
            }
        }
    }
    Ok(())
}

fn dot(canvas: &mut Canvas<'_>, at: (f64, f64), colour: Rgba) {
    canvas.solid(
        Path::ellipse(Rect {
            x: at.0 - DOT,
            y: at.1 - DOT,
            width: 2.0 * DOT,
            height: 2.0 * DOT,
        }),
        colour,
    );
}

fn funnel(
    canvas: &mut Canvas<'_>,
    model: &ChartEx,
    series: &Series,
    room: Rect,
) -> Result<(), ChartError> {
    let names = names(model, series);
    let values = values_of(model, series);
    let most = values.iter().flatten().fold(0.0_f64, |m, v| m.max(v.abs()));
    let category = model.axes.iter().find(|a| !a.is_value);
    let axis_look = category.map_or_else(|| model.look.clone(), |a| a.look.over(&model.look));
    let mut left: f64 = 0.0;
    for name in &names {
        left = left.max(canvas.measure(name, &axis_look)?.0);
    }
    let plot = Rect {
        x: room.x + left + TICK_ROOM,
        width: (room.width - left - TICK_ROOM).max(1.0),
        ..room
    };
    let gap = gap_of(model);
    let band = plot.height / values.len().max(1) as f64;
    let height = band / (1.0 + gap);
    let colour = canvas.accent(0);
    let mut look = label_look(model, series);
    look.colour = look.colour.or_else(|| Some(Colour::srgb([255, 255, 255])));
    canvas.hairline((plot.x, plot.y), (plot.x, plot.y + plot.height), GRID, HAIR);
    for (i, value) in (0u32..).zip(&values) {
        let value = value.unwrap_or(0.0);
        let width = if most > 0.0 {
            plot.width * value.abs() / most
        } else {
            0.0
        };
        let middle = plot.y + band * (f64::from(i) + 0.5);
        let rect = Rect {
            x: plot.x + (plot.width - width) / 2.0,
            y: middle - height / 2.0,
            width,
            height,
        };
        canvas.block(rect, &format_of(series, i), Some(colour), None)?;
        let name = names.get(i as usize).map_or("", String::as_str);
        canvas.write(name, &axis_look, (plot.x - TICK_ROOM, middle), RIGHT, 0.0)?;
        if let Some(words) = label_of(model, series, value, name) {
            canvas.write(
                &words,
                &look,
                (plot.x + plot.width / 2.0, middle),
                CENTRE,
                0.0,
            )?;
        }
    }
    Ok(())
}

/// The steps that draw `model` in a box of `size` points, and what of it was
/// not drawn.
pub fn steps_ex(
    model: &ChartEx,
    size: (f64, f64),
    surface: Surface<'_>,
) -> Result<(Vec<Step>, Vec<String>), ChartError> {
    let mut canvas = Canvas::new(surface, size);
    canvas.block(
        Rect {
            x: 0.0,
            y: 0.0,
            width: size.0,
            height: size.1,
        },
        &model.space,
        None,
        None,
    )?;
    let mut room = Rect {
        x: PAD,
        y: PAD,
        width: size.0 - 2.0 * PAD,
        height: size.1 - 2.0 * PAD,
    };
    title(&mut canvas, model, &mut room)?;
    legend(&mut canvas, model, &mut room)?;
    let first = model.series.iter().find(|s| !s.hidden);
    match first.map(|s| (s.layout, s)) {
        Some((Layout::Waterfall, s)) => waterfall(&mut canvas, model, s, room)?,
        Some((Layout::Column, s)) => columns(&mut canvas, model, s, room)?,
        Some((Layout::BoxWhisker, _)) => boxes(&mut canvas, model, room)?,
        Some((Layout::Funnel, s)) => funnel(&mut canvas, model, s, room)?,
        Some((Layout::Treemap, s)) => chartex_tree::treemap(&mut canvas, model, s, room)?,
        Some((Layout::Sunburst, s)) => chartex_tree::sunburst(&mut canvas, model, s, room)?,
        Some((Layout::RegionMap, _)) => canvas.report("a map chart needs online data"),
        _ => canvas.report("a chart of a kind that is not drawn"),
    }
    Ok(canvas.finish())
}
