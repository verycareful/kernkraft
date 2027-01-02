// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A chart laid out in its box: its area, title and legend, and the plot
//! area the rest is given to.

use kernkraft_scene::{Path, Rect, Rgba, Step};

use crate::canvas::{shade, Canvas, Hold, Surface, LEFT, TOP};
use crate::model::*;
use crate::{cartesian, polar, surface, ChartError};

/// The room PowerPoint leaves around the parts of a chart.
pub const PAD: f64 = 7.0;
/// A title with no size of its own is this much larger than the chart's text.
const TITLE_SCALE: f64 = 1.4;
/// The length of a legend's line key and the side of its square, in shares of
/// the text's size.
const LINE_KEY: f64 = 2.0;
const SQUARE_KEY: f64 = 0.55;
/// The room between a key, its words and the next entry, in shares of the
/// text's size.
const KEY_GAP: f64 = 0.35;
const ENTRY_GAP: f64 = 1.0;
/// The most of the chart's width a legend beside the plot takes.
const LEGEND_SHARE: f64 = 0.4;

/// Paragraphs of words, each run with its look.
pub type Paragraphs = Vec<Vec<(String, TextLook)>>;

/// What a key stands for a series with.
#[derive(Debug, Clone)]
// A chart has a few keys at most, so their size does not matter.
#[allow(clippy::large_enum_variant)]
pub enum Key {
    Square(Format, Rgba),
    Line {
        format: Format,
        colour: Rgba,
        width: f64,
        line: bool,
        marker: Option<Mark>,
    },
}

/// A point's marker.
#[derive(Debug, Clone)]
pub struct Mark {
    pub symbol: String,
    pub size: f64,
    pub format: Format,
    pub colour: Rgba,
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub words: String,
    pub key: Key,
    index: u32,
}

/// The marker symbols series take in turn (`ST_MarkerStyle`, 21.2.3.27).
const SYMBOLS: [&str; 9] = [
    "diamond", "square", "triangle", "x", "star", "circle", "plus", "dot", "dash",
];
/// `ST_MarkerSize`'s default (21.2.3.26).
const MARKER_SIZE: f64 = 5.0;
/// The width of a series line that says none.
pub const SERIES_LINE: f64 = 2.25;

/// The marker of a series, or of one of its points, if it has one.
pub fn mark_of(
    canvas: &Canvas<'_>,
    group: &Group,
    series: &Series,
    point: Option<&crate::model::Point>,
) -> Option<Mark> {
    let own = point
        .and_then(|p| p.marker.as_ref())
        .or(series.marker.as_ref());
    let symbol = own.and_then(|m| m.symbol.as_deref());
    let shown = match symbol {
        Some("none") => false,
        Some(_) => true,
        None => group.markers,
    };
    shown.then(|| {
        let symbol = match symbol {
            Some(s) if s != "auto" => s.to_owned(),
            // Below the number of symbols.
            _ => SYMBOLS[series.index as usize % SYMBOLS.len()].to_owned(),
        };
        let format = own.map(|m| m.format.clone()).unwrap_or_default();
        // A series with no line still marks its points in its own colour.
        let mut colour = canvas.line_colour(&series.format, canvas.accent(series.index));
        if colour.a == 0 {
            colour = canvas.accent(series.index);
        }
        Mark {
            symbol,
            size: own.and_then(|m| m.size).unwrap_or(MARKER_SIZE),
            format,
            colour,
        }
    })
}

/// Draws a marker about `at`.
pub fn marker(canvas: &mut Canvas<'_>, mark: &Mark, at: (f64, f64)) -> Result<(), ChartError> {
    let (x, y) = at;
    let r = mark.size / 2.0;
    let polygon = |points: &[(f64, f64)]| {
        let at: Vec<_> = points
            .iter()
            .map(|&(u, v)| (x + u * r, y + v * r))
            .collect();
        Path::polygon(&at)
    };
    let square = Rect {
        x: x - r,
        y: y - r,
        width: mark.size,
        height: mark.size,
    };
    let strokes: &[[(f64, f64); 2]] = match mark.symbol.as_str() {
        "x" => &[[(-1.0, -1.0), (1.0, 1.0)], [(-1.0, 1.0), (1.0, -1.0)]],
        "star" => &[
            [(-1.0, -1.0), (1.0, 1.0)],
            [(-1.0, 1.0), (1.0, -1.0)],
            [(0.0, -1.0), (0.0, 1.0)],
        ],
        "plus" => &[[(-1.0, 0.0), (1.0, 0.0)], [(0.0, -1.0), (0.0, 1.0)]],
        _ => &[],
    };
    if !strokes.is_empty() {
        let colour = canvas.line_colour(&mark.format, mark.colour);
        for [a, b] in strokes {
            canvas.hairline(
                (x + a.0 * r, y + a.1 * r),
                (x + b.0 * r, y + b.1 * r),
                colour,
                1.0,
            );
        }
        return Ok(());
    }
    let path = match mark.symbol.as_str() {
        "diamond" => polygon(&[(0.0, -1.2), (1.2, 0.0), (0.0, 1.2), (-1.2, 0.0)]),
        "triangle" => polygon(&[(0.0, -1.1), (1.1, 1.0), (-1.1, 1.0)]),
        "square" => Path::rect(square),
        "dash" => Path::rect(Rect {
            y: y - r / 4.0,
            height: r / 2.0,
            ..square
        }),
        "dot" => Path::rect(Rect {
            x,
            y: y - r / 4.0,
            width: r,
            height: r / 2.0,
        }),
        _ => Path::ellipse(square),
    };
    canvas.fill(&path, &mark.format, Some(mark.colour))?;
    canvas.stroke(&path, &mark.format, Some((mark.colour, 0.75)))
}

/// The key of a series drawn by `group`.
pub fn key_of(canvas: &Canvas<'_>, group: &Group, series: &Series) -> Key {
    let colour = canvas.accent(series.index);
    let as_line = match group.plot {
        Plot::Line => !group.three_d,
        Plot::Scatter | Plot::Stock => true,
        Plot::Radar => !group.filled,
        _ => false,
    };
    if as_line {
        let stock = group.plot == Plot::Stock;
        Key::Line {
            format: series.format.clone(),
            colour,
            width: series
                .format
                .line
                .as_ref()
                .and_then(|l| l.width)
                .unwrap_or(SERIES_LINE),
            line: group.lines && !stock,
            marker: mark_of(canvas, group, series, None),
        }
    } else {
        Key::Square(series.format.clone(), colour)
    }
}

pub fn draw_key(canvas: &mut Canvas<'_>, key: &Key, at: Rect) -> Result<(), ChartError> {
    let middle = (at.x + at.width / 2.0, at.y + at.height / 2.0);
    match key {
        Key::Square(format, colour) => canvas.block(at, format, Some(*colour), None),
        Key::Line {
            format,
            colour,
            width,
            line,
            marker: mark,
        } => {
            if *line {
                canvas.segment(
                    (at.x, middle.1),
                    (at.x + at.width, middle.1),
                    format,
                    Some((*colour, *width)),
                )?;
            }
            match mark {
                Some(mark) => marker(canvas, mark, middle),
                None => Ok(()),
            }
        }
    }
}

/// Whether the legend names points and not series: a chart of one series
/// whose points differ in colour.
fn by_point(model: &Model) -> Option<(&Group, &Series)> {
    let group = model.groups.first()?;
    let only = model.groups.len() == 1 && group.series.len() == 1;
    let pie = matches!(group.plot, Plot::Pie | Plot::Doughnut | Plot::OfPie { .. });
    let varied = group.vary_colours && (pie || only);
    group.series.first().filter(|_| varied).map(|s| (group, s))
}

fn entries(canvas: &Canvas<'_>, model: &Model) -> Vec<Entry> {
    let mut entries = Vec::new();
    if let Some((_, series)) = by_point(model) {
        let count = series.values.len().max(series.categories.len());
        for i in 0..count {
            // Points are capped on reading, far below `u32`'s limit.
            let index = i as u32;
            let format = series
                .point(index)
                .map_or_else(|| series.format.clone(), |p| p.format.clone());
            let format = Format {
                line: format.line.clone(),
                fill: series.point(index).and_then(|p| p.format.fill.clone()),
            };
            entries.push(Entry {
                words: series
                    .categories
                    .get(i)
                    .cloned()
                    .flatten()
                    .unwrap_or_else(|| (i + 1).to_string()),
                key: Key::Square(format, canvas.accent(index)),
                index,
            });
        }
        return entries;
    }
    // Bars that run across are listed as they stand, from the top: the last
    // series first.
    let across = model
        .groups
        .iter()
        .any(|g| g.horizontal && matches!(g.grouping, Grouping::Clustered | Grouping::Standard));
    // A surface's legend names the bands of its values, which its drawing
    // adds itself.
    for group in &model.groups {
        if group.plot == Plot::Surface {
            continue;
        }
        for series in &group.series {
            entries.push(Entry {
                words: name_of(series),
                key: key_of(canvas, group, series),
                index: series.index,
            });
            for trend in &series.trendlines {
                let kind = match trend.kind {
                    TrendKind::Linear => "Linear",
                    TrendKind::Exponential => "Expon.",
                    TrendKind::Logarithmic => "Log.",
                    TrendKind::Power => "Power",
                    TrendKind::Polynomial(_) => "Poly.",
                    TrendKind::MovingAverage(n) => &format!("{n} per. Mov. Avg."),
                };
                entries.push(Entry {
                    words: trend
                        .name
                        .clone()
                        .unwrap_or_else(|| format!("{kind} ({})", name_of(series))),
                    key: Key::Line {
                        format: trend.format.clone(),
                        colour: canvas.accent(series.index),
                        width: 1.5,
                        line: true,
                        marker: None,
                    },
                    index: u32::MAX,
                });
            }
        }
    }
    if across {
        entries.reverse();
    }
    entries
}

pub fn name_of(series: &Series) -> String {
    series
        .name
        .clone()
        .unwrap_or_else(|| format!("Series{}", series.index.saturating_add(1)))
}

/// The words of the title: its own, or for a chart of one series the
/// series' name where no title was taken away.
fn title_words(model: &Model, base: &TextLook) -> Option<(Title, Paragraphs)> {
    let title = match &model.title {
        Some(title) => title.clone(),
        None if !model.title_deleted => Title::default(),
        None => return None,
    };
    let size = base.size.map_or(TITLE_SCALE * 10.0, |s| s * TITLE_SCALE);
    let own = title.look.over(&TextLook {
        size: Some(size),
        ..base.clone()
    });
    let paragraphs = if title.paragraphs.is_empty() {
        let mut series = model.groups.iter().flat_map(|g| &g.series);
        match (series.next(), series.next()) {
            (Some(only), None) => vec![vec![(only.name.clone()?, own)]],
            _ if model.title.is_some() => vec![vec![("Chart Title".to_owned(), own)]],
            _ => return None,
        }
    } else {
        title
            .paragraphs
            .iter()
            .map(|p| {
                p.iter()
                    .map(|(text, look)| (text.clone(), look.over(&own)))
                    .collect()
            })
            .collect()
    };
    Some((title, paragraphs))
}

/// Draws the title and takes its room from the top of `room`.
fn title(canvas: &mut Canvas<'_>, model: &Model, room: &mut Rect) -> Result<(), ChartError> {
    let Some((title, paragraphs)) = title_words(model, &model.look) else {
        return Ok(());
    };
    let most = canvas.size.0 * 0.8;
    let (width, height) = canvas.measure_runs(&paragraphs, None)?;
    let wrap = (width > most).then_some(most);
    let (width, height) = match wrap {
        Some(_) => canvas.measure_runs(&paragraphs, wrap)?,
        None => (width, height),
    };
    let manual = title.manual.and_then(|m| Some((m.x?, m.y?)));
    let at = match manual {
        Some((x, y)) => (x * canvas.size.0, y * canvas.size.1),
        None => ((canvas.size.0 - width) / 2.0, room.y),
    };
    let frame = Rect {
        x: at.0,
        y: at.1,
        width,
        height,
    };
    canvas.block(frame, &title.format, None, None)?;
    canvas.write_runs(&paragraphs, (at.0 + width / 2.0, at.1), TOP, 0.0, wrap)?;
    if !title.overlay && manual.is_none() {
        let taken = height + PAD;
        room.y += taken;
        room.height -= taken;
    }
    Ok(())
}

/// Draws the legend's entries and takes its room from the side of `room` it
/// stands on.
fn legend(
    canvas: &mut Canvas<'_>,
    legend: &Legend,
    base: &TextLook,
    entries: &[Entry],
    room: &mut Rect,
) -> Result<(), ChartError> {
    let look = legend.look.over(base);
    let size = canvas.size_of(&look);
    let shown: Vec<&Entry> = entries
        .iter()
        .filter(|e| !legend.hidden.contains(&e.index))
        .collect();
    if shown.is_empty() {
        return Ok(());
    }
    let key_width = if shown.iter().any(|e| matches!(e.key, Key::Line { .. })) {
        size * LINE_KEY
    } else {
        size * SQUARE_KEY
    };
    let mut widths = Vec::new();
    let mut line = 0f64;
    let most = canvas.size.0 * LEGEND_SHARE;
    let beside = matches!(
        legend.place,
        LegendPlace::Right | LegendPlace::Left | LegendPlace::TopRight
    );
    let manual = legend.manual.and_then(|m| {
        Some(Rect {
            x: m.x? * canvas.size.0,
            y: m.y? * canvas.size.1,
            width: m.width? * canvas.size.0,
            height: m.height? * canvas.size.1,
        })
    });
    for entry in &shown {
        let (width, height) = canvas.measure(&entry.words, &look)?;
        widths.push(key_width + size * KEY_GAP + width.min(most));
        line = line.max(height);
    }
    let gap = size * ENTRY_GAP;
    let column = widths.iter().copied().fold(0.0, f64::max);
    // The entries of each row, as ranges.
    let in_column = match manual {
        Some(m) => {
            widths.iter().sum::<f64>() + gap * (widths.len() - 1) as f64 > m.width
                && m.height > 2.0 * line
                && column * 2.0 > m.width
        }
        None => beside,
    };
    let across = manual.map_or(canvas.size.0 - 2.0 * PAD, |m| m.width);
    let mut rows: Vec<Vec<usize>> = vec![Vec::new()];
    let mut used = 0.0;
    for (i, &width) in widths.iter().enumerate() {
        let full = in_column || used + width > across;
        if let Some(row) = rows.last_mut().filter(|r| !r.is_empty() && full) {
            let _ = row;
            rows.push(Vec::new());
            used = 0.0;
        }
        if let Some(row) = rows.last_mut() {
            row.push(i);
        }
        used += width + gap;
    }
    let step = line * if in_column { 1.35 } else { 1.1 };
    // At most as many rows as entries, which reading caps.
    let height = step * rows.len() as f64;
    let frame = manual.unwrap_or_else(|| {
        let middle_x = canvas.size.0 / 2.0;
        match legend.place {
            LegendPlace::Right | LegendPlace::TopRight => Rect {
                x: room.x + room.width - column,
                y: if legend.place == LegendPlace::Right {
                    room.y + (room.height - height) / 2.0
                } else {
                    room.y
                },
                width: column,
                height,
            },
            LegendPlace::Left => Rect {
                x: room.x,
                y: room.y + (room.height - height) / 2.0,
                width: column,
                height,
            },
            LegendPlace::Top | LegendPlace::Bottom => Rect {
                x: middle_x - across / 2.0,
                y: if legend.place == LegendPlace::Top {
                    room.y
                } else {
                    room.y + room.height - height
                },
                width: across,
                height,
            },
        }
    });
    canvas.block(frame, &legend.format, None, None)?;
    let mut y = match manual {
        Some(m) => m.y + (m.height - height) / 2.0,
        None => frame.y,
    };
    for row in &rows {
        let total: f64 =
            row.iter().map(|&i| widths[i]).sum::<f64>() + gap * row.len().saturating_sub(1) as f64;
        let mut x = if in_column {
            frame.x
        } else {
            frame.x + (frame.width - total) / 2.0
        };
        for &i in row {
            let key_height = size * SQUARE_KEY;
            draw_key(
                canvas,
                &shown[i].key,
                Rect {
                    x,
                    y: y + (step - key_height) / 2.0,
                    width: key_width,
                    height: key_height,
                },
            )?;
            canvas.write(
                &shown[i].words,
                &look,
                (x + key_width + size * KEY_GAP, y + step / 2.0),
                LEFT,
                0.0,
            )?;
            x += widths[i] + gap;
        }
        y += step;
    }
    if manual.is_none() && !legend.overlay {
        match legend.place {
            LegendPlace::Right | LegendPlace::TopRight => room.width -= column + 2.0 * PAD,
            LegendPlace::Left => {
                room.x += column + 2.0 * PAD;
                room.width -= column + 2.0 * PAD;
            }
            LegendPlace::Top => {
                room.y += height + PAD;
                room.height -= height + PAD;
            }
            LegendPlace::Bottom => room.height -= height + PAD,
        }
    }
    Ok(())
}

/// The plot area a hand put down, in points. `inner` says whether the axes'
/// labels are outside it.
fn placed(manual: Option<Manual>, size: (f64, f64)) -> Option<(Rect, bool)> {
    let m = manual?;
    let (x, y) = (m.x? * size.0, m.y? * size.1);
    Some((
        Rect {
            x,
            y,
            width: m.width? * size.0,
            height: m.height? * size.1,
        },
        m.inner,
    ))
}

/// How many colours the chart's series take: one for each series, or for
/// each point of a lone series whose points are coloured apart.
fn coloured(model: &Model) -> u32 {
    let mut series = model.groups.iter().flat_map(|g| &g.series);
    let count = match (series.next(), series.next()) {
        (Some(only), None) if model.groups.iter().any(|g| g.vary_colours) => only.values.len(),
        _ => model.groups.iter().map(|g| g.series.len()).sum(),
    };
    u32::try_from(count).unwrap_or(u32::MAX - 1)
}

/// The steps that draw `model` in a box of `size` points, and what of it was
/// not drawn.
pub fn steps(
    model: &Model,
    size: (f64, f64),
    surface: Surface<'_>,
) -> Result<(Vec<Step>, Vec<String>), ChartError> {
    let mut canvas = Canvas::new(surface, size);
    canvas.take_style(model.style, coloured(model));
    let outer = Rect {
        x: 0.0,
        y: 0.0,
        width: size.0,
        height: size.1,
    };
    canvas.block(outer, &model.space, None, None)?;
    let mut room = Rect {
        x: PAD,
        y: PAD,
        width: size.0 - 2.0 * PAD,
        height: size.1 - 2.0 * PAD,
    };
    title(&mut canvas, model, &mut room)?;
    let mut keys = entries(&canvas, model);
    let bands = surface::bands(&canvas, model);
    keys.extend(bands.iter().flatten().enumerate().map(|(i, b)| Entry {
        words: b.label.clone(),
        key: Key::Square(Format::default(), b.colour),
        // Far below `u32`'s limit.
        index: i as u32,
    }));
    if let Some(own) = &model.legend {
        legend(&mut canvas, own, &model.look, &keys, &mut room)?;
    }
    let plot = placed(model.plot_manual, size);
    match model.groups.first().map(|g| g.plot) {
        Some(Plot::Pie | Plot::Doughnut | Plot::OfPie { .. }) => {
            polar::pies(&mut canvas, model, plot.map_or(room, |p| p.0))?;
        }
        Some(Plot::Radar) => polar::radar(&mut canvas, model, plot.map_or(room, |p| p.0))?,
        Some(Plot::Surface) => surface::draw(&mut canvas, model, room, plot)?,
        Some(_) => cartesian::draw(&mut canvas, model, room, plot)?,
        None => canvas.report("a chart of a kind that is not drawn"),
    }
    Ok(canvas.finish())
}

/// The words of one data label, or `None` where the point shows none.
pub fn label_text(
    model: &Model,
    group: &Group,
    series: &Series,
    index: usize,
    total: f64,
) -> Option<(String, Labels)> {
    // Points are capped on reading, far below `u32`'s limit.
    let id = index as u32;
    let labels = series
        .point_labels
        .iter()
        .find(|l| l.0 == id)
        .map(|l| &l.1)
        .or(series.labels.as_ref())
        .or(group.labels.as_ref())?;
    if labels.deleted {
        return None;
    }
    if let Some(text) = &labels.text {
        return Some((text.clone(), labels.clone()));
    }
    let value = series.values.get(index).copied().flatten()?;
    let code = labels
        .number_format
        .as_deref()
        .or(series.value_format.as_deref())
        .unwrap_or("General");
    let mut parts = Vec::new();
    if labels.series {
        parts.push(name_of(series));
    }
    if labels.category {
        let name = series.categories.get(index).cloned().flatten();
        let x = series.x_values.get(index).copied().flatten();
        parts.extend(name.or_else(|| x.map(crate::format::general)));
    }
    if labels.value {
        let number = crate::format::number(code, value, model.date1904);
        parts.push(number.text);
    }
    if labels.percent && total != 0.0 {
        let share = value / total;
        let code = labels
            .number_format
            .as_deref()
            .filter(|c| c.contains('%'))
            .unwrap_or("0%");
        parts.push(crate::format::number(code, share, false).text);
    }
    if labels.bubble_size {
        let size = series.sizes.get(index).copied().flatten();
        parts.extend(size.map(crate::format::general));
    }
    let separator = labels.separator.as_deref().unwrap_or(
        // A pie's labels of a name and a percentage stand on two lines.
        if labels.percent && labels.category {
            "\n"
        } else {
            ", "
        },
    );
    (!parts.is_empty()).then(|| (parts.join(separator), labels.clone()))
}

/// Writes a data label at `at`, on its own box where it has one.
pub fn label(
    canvas: &mut Canvas<'_>,
    base: &TextLook,
    words: &str,
    labels: &Labels,
    at: (f64, f64),
    hold: Hold,
) -> Result<(), ChartError> {
    let look = labels.look.over(base);
    let (width, height) = canvas.measure(words, &look)?;
    if labels.format != Format::default() {
        let frame = Rect {
            x: at.0 - hold.x * width - 2.0,
            y: at.1 - hold.y * height - 1.0,
            width: width + 4.0,
            height: height + 2.0,
        };
        canvas.block(frame, &labels.format, None, None)?;
    }
    canvas.write(words, &look, at, hold, 0.0)
}

/// The face colours of a solid: the top lighter, the side darker.
pub fn faces(front: Rgba) -> (Rgba, Rgba) {
    (shade(front, -0.15), shade(front, -0.3))
}
