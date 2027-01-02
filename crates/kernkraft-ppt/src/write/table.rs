// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A table, which the file keeps as a group of cell rectangles and border
//! lines marked as one (MS-ODRAW sections 2.2.59 and 2.3.4.36), as `a:tbl`
//! (ECMA-376 Part 1, 21.1.3). The grid is read from where the cells lie; the
//! least row heights the file also keeps are those of the cells as they lie.

use crate::drawing::{flag, Box4, Properties, Shape};
use crate::write::geometry;
use crate::write::look;
use crate::write::shapes::{self, Writer};
use crate::write::xml::emu;
use crate::PptError;

/// `tableProperties` and its bits (MS-ODRAW sections 2.3.4.36 and 2.2.59).
const TABLE_FLAGS: u16 = 0x039F;
const IS_TABLE: u32 = 1 << 0;
const IS_RIGHT_TO_LEFT: u32 = 1 << 2;

/// Edges closer than this many master units are one grid line.
const EDGE_SLACK: i32 = 2;

/// A grid of more places than this is drawn as its shapes: PowerPoint's
/// largest table is 75 by 75.
const MOST_PLACES: usize = 10_000;
/// Its cells, and a border line for each of their edges.
const MOST_SHAPES: usize = 4 * MOST_PLACES;

const LOST_AS_SHAPES: &str = "a table, kept as the shapes that draw it";
const LOST_CLICK: &str = "a click action on a table cell";

/// Whether a shape is a group that stands for a table.
pub(crate) fn is_table(shape: &Shape) -> bool {
    shape.is(flag::GROUP)
        && shape
            .properties
            .get(TABLE_FLAGS)
            .is_some_and(|flags| flags & IS_TABLE != 0)
}

/// The borders of a place, in the order `a:tcPr` holds them.
const SIDES: [&str; 6] = ["lnL", "lnR", "lnT", "lnB", "lnTlToBr", "lnBlToTr"];
const LEFT: usize = 0;
const RIGHT: usize = 1;
const TOP: usize = 2;
const BOTTOM: usize = 3;
const DOWN: usize = 4;
const UP: usize = 5;

/// The cell over a place of the grid, with the places it spans.
#[derive(Clone, Copy)]
struct Span {
    cell: usize,
    rows: (usize, usize),
    columns: (usize, usize),
}

/// The grid lines that the cells' edges make, and what lies on them.
struct Grid {
    xs: Vec<i32>,
    ys: Vec<i32>,
    places: Vec<Option<Span>>,
    /// Which line draws each border of each place.
    borders: Vec<[Option<usize>; SIDES.len()]>,
}

fn edges(mut values: Vec<i32>) -> Vec<i32> {
    values.sort_unstable();
    values.dedup_by(|next, kept| next.saturating_sub(*kept) <= EDGE_SLACK);
    values
}

fn edge(edges: &[i32], value: i32) -> Option<usize> {
    edges
        .iter()
        .position(|&e| value.saturating_sub(e).saturating_abs() <= EDGE_SLACK)
}

impl Grid {
    /// The grid of the cells, or none where they do not tile one.
    fn of(cells: &[(&Shape, Box4)]) -> Option<Grid> {
        let xs = edges(cells.iter().flat_map(|(_, a)| [a[0], a[2]]).collect());
        let ys = edges(cells.iter().flat_map(|(_, a)| [a[1], a[3]]).collect());
        let columns = xs.len().checked_sub(1).filter(|&n| n > 0)?;
        let rows = ys.len().checked_sub(1).filter(|&n| n > 0)?;
        let size = rows.checked_mul(columns).filter(|&n| n <= MOST_PLACES)?;
        // Tiling cells are no more than the places.
        if cells.len() > size {
            return None;
        }
        let mut grid = Grid {
            places: vec![None; size],
            borders: vec![[None; SIDES.len()]; size],
            xs,
            ys,
        };
        for (cell, (_, [left, top, right, bottom])) in cells.iter().enumerate() {
            let span = Span {
                cell,
                rows: (edge(&grid.ys, *top)?, edge(&grid.ys, *bottom)?),
                columns: (edge(&grid.xs, *left)?, edge(&grid.xs, *right)?),
            };
            if span.rows.0 >= span.rows.1 || span.columns.0 >= span.columns.1 {
                return None;
            }
            for row in span.rows.0..span.rows.1 {
                for column in span.columns.0..span.columns.1 {
                    let place = &mut grid.places[row * columns + column];
                    if place.replace(span).is_some() {
                        return None;
                    }
                }
            }
        }
        Some(grid)
    }

    fn columns(&self) -> usize {
        self.xs.len() - 1
    }

    fn rows(&self) -> usize {
        self.ys.len() - 1
    }

    fn set(&mut self, row: usize, column: usize, side: usize, line: usize) {
        let at = row * self.columns() + column;
        self.borders[at][side] = Some(line);
    }

    /// Gives a line to the places it borders; false where it lies on none.
    fn border(&mut self, line: usize, anchor: Box4, mirrored: bool) -> bool {
        let [left, top, right, bottom] = anchor;
        let flat = bottom.saturating_sub(top) <= EDGE_SLACK;
        let upright = right.saturating_sub(left) <= EDGE_SLACK;
        let within = |from: i32, to: i32, start: i32, end: i32| {
            from >= start.saturating_sub(EDGE_SLACK) && to <= end.saturating_add(EDGE_SLACK)
        };
        let mut used = false;
        if flat {
            let Some(at) = edge(&self.ys, top) else {
                return false;
            };
            for column in 0..self.columns() {
                if !within(self.xs[column], self.xs[column + 1], left, right) {
                    continue;
                }
                if at < self.rows() {
                    self.set(at, column, TOP, line);
                }
                if at > 0 {
                    self.set(at - 1, column, BOTTOM, line);
                }
                used = true;
            }
        } else if upright {
            let Some(at) = edge(&self.xs, left) else {
                return false;
            };
            for row in 0..self.rows() {
                if !within(self.ys[row], self.ys[row + 1], top, bottom) {
                    continue;
                }
                if at < self.columns() {
                    self.set(row, at, LEFT, line);
                }
                if at > 0 {
                    self.set(row, at - 1, RIGHT, line);
                }
                used = true;
            }
        } else {
            // A diagonal runs from one corner of a cell to the other.
            let corners = (
                edge(&self.ys, top),
                edge(&self.ys, bottom),
                edge(&self.xs, left),
                edge(&self.xs, right),
            );
            let (Some(first), Some(last), Some(start), Some(end)) = corners else {
                return false;
            };
            let side = if mirrored { UP } else { DOWN };
            let at = first * self.columns() + start;
            if let Some(Some(span)) = self.places.get(at) {
                if span.rows == (first, last) && span.columns == (start, end) {
                    self.set(first, start, side, line);
                    used = true;
                }
            }
        }
        used
    }
}

impl<'a> Writer<'a, '_, '_> {
    /// The group of a table as a graphic frame, or none where its shapes do
    /// not make a grid and the group is to be drawn as it is.
    pub(super) fn table(
        &mut self,
        shape: &Shape<'a>,
        place: Option<Box4>,
    ) -> Result<Option<String>, PptError> {
        // More shapes than a table this large has cells and borders would
        // take long to lay on the grid.
        if shape.children.len() > MOST_SHAPES {
            self.lost.push(LOST_AS_SHAPES.to_owned());
            return Ok(None);
        }
        let mut cells = Vec::new();
        let mut lines = Vec::new();
        for child in &shape.children {
            match child.child_anchor {
                Some(anchor) if !child.is(flag::GROUP) => {
                    if geometry::is_line(child.kind) {
                        lines.push((child, anchor));
                    } else {
                        cells.push((child, anchor));
                    }
                }
                _ => {
                    self.lost.push(LOST_AS_SHAPES.to_owned());
                    return Ok(None);
                }
            }
        }
        let grid = Grid::of(&cells).and_then(|mut grid| {
            lines
                .iter()
                .enumerate()
                .all(|(n, (line, anchor))| {
                    let mirrored = line.is(flag::FLIP_H) != line.is(flag::FLIP_V);
                    grid.border(n, *anchor, mirrored)
                })
                .then_some(grid)
        });
        let Some(grid) = grid else {
            self.lost.push(LOST_AS_SHAPES.to_owned());
            return Ok(None);
        };
        // The cells lie in the group's coordinates, which its place scales.
        let coordinates = shape.coordinates.unwrap_or_default();
        let (off, ext) = shapes::placed(shape, place.unwrap_or(coordinates));
        let scale = |value: i32, from: i32, to: i32, size: i64| {
            let span = emu(to) - emu(from);
            if span <= 0 {
                emu(value) - emu(from)
            } else {
                (emu(value) - emu(from)).saturating_mul(size) / span
            }
        };
        let [left, top, right, bottom] = coordinates;
        let xs: Vec<i64> = grid
            .xs
            .iter()
            .map(|&x| scale(x, left, right, ext.0))
            .collect();
        let ys: Vec<i64> = grid
            .ys
            .iter()
            .map(|&y| scale(y, top, bottom, ext.1))
            .collect();

        let borders: Vec<String> = lines
            .iter()
            .map(|(line, _)| look::line(&self.complete(line, false), false))
            .collect();
        let mut bodies = Vec::with_capacity(cells.len());
        for (cell, _) in &cells {
            if cell.click.is_some() || cell.hover.is_some() {
                self.lost.push(LOST_CLICK.to_owned());
            }
            bodies.push(self.cell(cell)?);
        }

        let columns: String = xs
            .windows(2)
            .map(|w| format!("<a:gridCol w=\"{}\"/>", (w[1] - w[0]).max(0)))
            .collect();
        let mut rows = String::new();
        for row in 0..grid.rows() {
            rows += &format!("<a:tr h=\"{}\">", (ys[row + 1] - ys[row]).max(0));
            for column in 0..grid.columns() {
                let at = row * grid.columns() + column;
                let mut sides = String::new();
                for (side, line) in SIDES.iter().zip(grid.borders[at]) {
                    if let Some(line) = line {
                        sides += &borders[line]
                            .replacen("<a:ln", &format!("<a:{side}"), 1)
                            .replace("</a:ln>", &format!("</a:{side}>"));
                    }
                }
                rows += &tc(grid.places[at], (row, column), &sides, &bodies);
            }
            rows += "</a:tr>";
        }

        let right_to_left = shape
            .properties
            .get(TABLE_FLAGS)
            .is_some_and(|flags| flags & IS_RIGHT_TO_LEFT != 0);
        let direction = if right_to_left { " rtl=\"1\"" } else { "" };
        let size = (
            xs.last().copied().unwrap_or(0),
            ys.last().copied().unwrap_or(0),
        );
        Ok(Some(format!(
            "<p:graphicFrame><p:nvGraphicFramePr>{}<p:cNvGraphicFramePr><a:graphicFrameLocks noGrp=\"1\"/></p:cNvGraphicFramePr><p:nvPr/></p:nvGraphicFramePr>\
             <p:xfrm><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></p:xfrm>\
             <a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/table\">\
             <a:tbl><a:tblPr{direction}/><a:tblGrid>{columns}</a:tblGrid>{rows}</a:tbl></a:graphicData></a:graphic></p:graphicFrame>",
            self.identity(shape),
            off.0 + xs.first().copied().unwrap_or(0),
            off.1 + ys.first().copied().unwrap_or(0),
            size.0,
            size.1
        )))
    }

    /// A cell's text, and its margins, anchoring and fill.
    fn cell(&mut self, cell: &Shape<'a>) -> Result<Cell, PptError> {
        let p = self.complete(cell, false);
        let text = match self.body(cell)? {
            Some(body) => {
                let (style, paragraphs) = self.text_content(None, body)?;
                format!(
                    "<a:txBody><a:bodyPr/><a:lstStyle>{style}</a:lstStyle>{paragraphs}</a:txBody>"
                )
            }
            None => EMPTY_BODY.to_owned(),
        };
        Ok(Cell {
            text,
            attributes: cell_attributes(&p),
            fill: self.fill(&p)?,
        })
    }
}

const EMPTY_BODY: &str = "<a:txBody><a:bodyPr/><a:lstStyle/><a:p/></a:txBody>";

/// The parts of a cell that its rectangle gives.
struct Cell {
    text: String,
    attributes: String,
    fill: String,
}

/// The margins and anchoring of `a:tcPr`, whose defaults are those of a
/// shape's text box (MS-ODRAW sections 2.3.21.2 to 2.3.21.5).
fn cell_attributes(p: &Properties) -> String {
    let mut out = String::new();
    for (name, id) in [
        ("marL", shapes::TEXT_LEFT),
        ("marR", shapes::TEXT_RIGHT),
        ("marT", shapes::TEXT_TOP),
        ("marB", shapes::TEXT_BOTTOM),
    ] {
        if let Some(value) = p.signed(id) {
            out += &format!(" {name}=\"{value}\"");
        }
    }
    if let Some(vertical) = shapes::vertical(p) {
        out += &format!(" vert=\"{vertical}\"");
    }
    let (anchor, centred) = shapes::anchoring(p);
    if anchor != "t" {
        out += &format!(" anchor=\"{anchor}\"");
    }
    if centred {
        out += " anchorCtr=\"1\"";
    }
    out
}

/// `a:tc` of the place at `row` and `column`.
fn tc(place: Option<Span>, (row, column): (usize, usize), borders: &str, cells: &[Cell]) -> String {
    let Some(span) = place else {
        return format!("<a:tc>{EMPTY_BODY}<a:tcPr>{borders}</a:tcPr></a:tc>");
    };
    let cell = &cells[span.cell];
    let mut attributes = String::new();
    let (first_row, first_column) = (span.rows.0, span.columns.0);
    // A merged cell's places each say how they continue it, and those on its
    // first row and column how far it goes.
    if row == first_row && span.rows.1 - first_row > 1 {
        attributes += &format!(" rowSpan=\"{}\"", span.rows.1 - first_row);
    }
    if column == first_column && span.columns.1 - first_column > 1 {
        attributes += &format!(" gridSpan=\"{}\"", span.columns.1 - first_column);
    }
    if column > first_column {
        attributes += " hMerge=\"1\"";
    }
    if row > first_row {
        attributes += " vMerge=\"1\"";
    }
    let text = if row == first_row && column == first_column {
        cell.text.as_str()
    } else {
        EMPTY_BODY
    };
    format!(
        "<a:tc{attributes}>{text}<a:tcPr{}>{borders}{}</a:tcPr></a:tc>",
        cell.attributes, cell.fill
    )
}
