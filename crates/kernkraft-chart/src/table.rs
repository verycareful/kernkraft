// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The data table under a plot area (21.2.2.54): a row a series and a column
//! a category, under the categories they belong to.

use kernkraft_scene::Rect;

use crate::canvas::{Canvas, CENTRE, LEFT};
use crate::cartesian::RULE;
use crate::draw::{draw_key, key_of, name_of, PAD};
use crate::format;
use crate::model::*;
use crate::ChartError;

/// The height of a row, in shares of its text's size.
const ROW: f64 = 1.6;

fn series(model: &Model) -> impl Iterator<Item = (&Group, &Series)> {
    model
        .groups
        .iter()
        .flat_map(|g| g.series.iter().map(move |s| (g, s)))
}

fn row_height(canvas: &Canvas<'_>, model: &Model, table: &DataTable) -> f64 {
    canvas.size_of(&table.look.over(&model.look)) * ROW
}

/// The room the table takes below the plot area.
pub fn height(canvas: &Canvas<'_>, model: &Model) -> Result<f64, ChartError> {
    Ok(model.data_table.as_ref().map_or(0.0, |table| {
        row_height(canvas, model, table) * series(model).count() as f64 + PAD
    }))
}

/// The width of the column of series names.
pub fn head_width(canvas: &Canvas<'_>, model: &Model) -> Result<f64, ChartError> {
    let Some(table) = &model.data_table else {
        return Ok(0.0);
    };
    let look = table.look.over(&model.look);
    let mut widest = 0f64;
    for (_, series) in series(model) {
        widest = widest.max(canvas.measure(&name_of(series), &look)?.0);
    }
    let key = if table.keys {
        row_height(canvas, model, table)
    } else {
        0.0
    };
    Ok(widest + key + PAD)
}

/// Draws the table under `plot`, which the categories' labels stand at the
/// foot of.
pub fn draw(
    canvas: &mut Canvas<'_>,
    model: &Model,
    plot: Rect,
    columns: usize,
) -> Result<(), ChartError> {
    let Some(table) = &model.data_table else {
        return Ok(());
    };
    if columns == 0 {
        return Ok(());
    }
    let look = table.look.over(&model.look);
    let high = row_height(canvas, model, table);
    let head = head_width(canvas, model)?;
    let rows = series(model).count();
    let top = plot.y + plot.height + canvas.size_of(&look) * ROW + PAD;
    let wide = plot.width / columns as f64;
    let (left, right) = (plot.x - head, plot.x + plot.width);
    let line = Some(RULE);
    for (row, (group, series)) in series(model).enumerate() {
        let y = top + high * row as f64;
        if table.horizontal && row > 0 {
            canvas.segment((left, y), (right, y), &table.format, line)?;
        }
        let mut x = left + PAD / 2.0;
        if table.keys {
            let key = key_of(canvas, group, series);
            let side = high * 0.35;
            draw_key(
                canvas,
                &key,
                Rect {
                    x,
                    y: y + (high - side) / 2.0,
                    width: side * 2.0,
                    height: side,
                },
            )?;
            x += high;
        }
        canvas.write(&name_of(series), &look, (x, y + high / 2.0), LEFT, 0.0)?;
        for column in 0..columns {
            if let Some(value) = series.values.get(column).copied().flatten() {
                let code = series.value_format.as_deref().unwrap_or("General");
                let words = format::number(code, value, model.date1904).text;
                let at = (plot.x + wide * (column as f64 + 0.5), y + high / 2.0);
                canvas.write(&words, &look, at, CENTRE, 0.0)?;
            }
        }
    }
    let bottom = top + high * rows as f64;
    if table.outline {
        canvas.segment((left, top), (left, bottom), &table.format, line)?;
        canvas.segment((right, top), (right, bottom), &table.format, line)?;
        canvas.segment((left, top), (right, top), &table.format, line)?;
        canvas.segment((left, bottom), (right, bottom), &table.format, line)?;
    }
    if table.vertical {
        for column in 0..columns {
            let x = plot.x + wide * column as f64;
            canvas.segment((x, top), (x, bottom), &table.format, line)?;
        }
    }
    Ok(())
}
