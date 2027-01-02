// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Matrices and equation arrays: cells in rows and columns.

use skrifa::raw::tables::math::MathConstant;

use crate::chars::Class;
use crate::model::{MathRun, Node};
use crate::MathError;

use super::{Atom, Layouter, MathBox, Style};

/// The strut every row has, above and below its baseline, in ems: TeX's
/// array strut at single spacing (`\strutbox`, 0.7 and 0.3 of 1.2 em).
const STRUT_UP: f64 = 0.84;
const STRUT_DOWN: f64 = 0.36;
/// The room between columns of a matrix, in ems (`\arraycolsep` on each
/// side).
const COLUMN_GAP: f64 = 1.0;
/// The room between the groups of an equation array that has more than one
/// alignment point in a row, in ems (a quad).
const GROUP_GAP: f64 = 1.0;
/// The mark that lines up the rows of an equation array.
const ALIGN: char = '&';

/// One cell, and where it stands in its column: -1 left, 0 center, 1 right.
struct Cell {
    boxed: MathBox,
    align: i8,
}

impl Layouter<'_> {
    pub(super) fn matrix(
        &self,
        rows: &[Vec<Vec<Node>>],
        columns: &[i8],
        properties: usize,
        style: Style,
        depth: usize,
    ) -> Result<Atom, MathError> {
        let em = self.size(properties, style);
        let inner = Style {
            display: false,
            ..style
        };
        let rows = rows
            .iter()
            .map(|row| {
                row.iter()
                    .enumerate()
                    .map(|(column, cell)| {
                        Ok(Cell {
                            boxed: self.line(cell, inner, depth)?.boxed,
                            align: columns.get(column).copied().unwrap_or(0),
                        })
                    })
                    .collect::<Result<Vec<_>, MathError>>()
            })
            .collect::<Result<Vec<_>, _>>()?;
        let boxed = self.grid(rows, em, |_| COLUMN_GAP * em);
        Ok(Atom::built(boxed, Class::Ordinary, em))
    }

    pub(super) fn equation_array(
        &self,
        rows: &[Vec<Node>],
        properties: usize,
        style: Style,
        depth: usize,
    ) -> Result<Atom, MathError> {
        let em = self.size(properties, style);
        let split: Vec<Vec<Vec<Node>>> = rows.iter().map(|row| pieces(row)).collect();
        let marked = split.iter().any(|row| row.len() > 1);
        let rows = split
            .iter()
            .map(|row| {
                row.iter()
                    .enumerate()
                    .map(|(column, cell)| {
                        // Before an alignment point the text is set against
                        // it from the left, after it from the right.
                        let align = if marked && column % 2 == 0 { 1 } else { -1 };
                        Ok(Cell {
                            boxed: self.line(cell, style, depth)?.boxed,
                            align,
                        })
                    })
                    .collect::<Result<Vec<_>, MathError>>()
            })
            .collect::<Result<Vec<_>, _>>()?;
        // The two sides of an alignment point touch; a further pair stands
        // apart.
        let boxed = self.grid(
            rows,
            em,
            |column| {
                if column % 2 == 0 {
                    GROUP_GAP * em
                } else {
                    0.0
                }
            },
        );
        Ok(Atom::built(boxed, Class::Ordinary, em))
    }

    /// The rows set one under another with their columns aligned, centered
    /// on the axis. `gap` gives the room before a column after the first.
    fn grid(&self, rows: Vec<Vec<Cell>>, em: f64, gap: impl Fn(usize) -> f64) -> MathBox {
        let count = rows.iter().map(Vec::len).max().unwrap_or(0);
        let mut widths = vec![0.0f64; count];
        for row in &rows {
            for (column, cell) in row.iter().enumerate() {
                widths[column] = widths[column].max(cell.boxed.width);
            }
        }
        let heights: Vec<(f64, f64)> = rows
            .iter()
            .map(|row| {
                row.iter()
                    .fold((STRUT_UP * em, STRUT_DOWN * em), |(up, down), cell| {
                        (up.max(cell.boxed.ascent), down.max(cell.boxed.descent))
                    })
            })
            .collect();
        let total: f64 = heights.iter().map(|(up, down)| up + down).sum();
        let axis = self.distance(MathConstant::AxisHeight, em);
        let mut top = -(axis + total / 2.0);
        let mut whole = MathBox::default();
        let width: f64 = widths.iter().sum::<f64>() + (1..count).map(&gap).sum::<f64>();
        for (row, (up, down)) in rows.into_iter().zip(heights) {
            let baseline = top + up;
            let mut left = 0.0;
            for (column, cell) in row.into_iter().enumerate() {
                if column > 0 {
                    left += gap(column);
                }
                let spare = widths[column] - cell.boxed.width;
                let x = left
                    + match cell.align {
                        -1 => 0.0,
                        1 => spare,
                        _ => spare / 2.0,
                    };
                whole.put(cell.boxed, x, baseline);
                left += widths[column];
            }
            whole.ascent = whole.ascent.max(-top);
            top = baseline + down;
            whole.descent = whole.descent.max(top);
        }
        whole.width = width;
        whole
    }
}

/// A row of an equation array cut at its alignment points, which stand in
/// its runs.
fn pieces(row: &[Node]) -> Vec<Vec<Node>> {
    let mut pieces = vec![Vec::new()];
    for node in row {
        let Node::Run(run) = node else {
            if let Some(last) = pieces.last_mut() {
                last.push(node.clone());
            }
            continue;
        };
        for (index, text) in run.text.split(ALIGN).enumerate() {
            if index > 0 {
                pieces.push(Vec::new());
            }
            if text.is_empty() {
                continue;
            }
            if let Some(last) = pieces.last_mut() {
                last.push(Node::Run(MathRun {
                    text: text.to_owned(),
                    break_before: false,
                    ..run.clone()
                }));
            }
        }
    }
    pieces
}
