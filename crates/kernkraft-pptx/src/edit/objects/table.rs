// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Tables (ECMA-376 Part 1, 21.1.3). Every row holds a cell for every column;
//! a merged block is worked on as one rectangle and written back as the spans
//! and continuations of its cells.

use kernkraft_opc::{NodeId, XmlDoc};

use super::paint;
use super::text_box::{length, TextAnchor, TextDirection};
use super::{emu, Found, NewFill, NewLine, Tree, MOST_COLUMNS, MOST_ROWS};
use crate::edit::typed;
use crate::{xml, PptxError};

/// A block of cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Cells {
    pub row: usize,
    pub column: usize,
    pub rows: usize,
    pub columns: usize,
}

/// The borders of a block: its own sides and those between its cells.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Sides {
    pub left: bool,
    pub right: bool,
    pub top: bool,
    pub bottom: bool,
    pub inside_across: bool,
    pub inside_down: bool,
}

/// Which parts of its style a table uses.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct StyleOptions {
    pub first_row: bool,
    pub last_row: bool,
    pub first_column: bool,
    pub last_column: bool,
    pub banded_rows: bool,
    pub banded_columns: bool,
}

#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum TableOp {
    /// Adds rows before the row numbered `at`, or after the last.
    InsertRows {
        at: usize,
        count: usize,
    },
    InsertColumns {
        at: usize,
        count: usize,
    },
    DeleteRows {
        at: usize,
        count: usize,
    },
    DeleteColumns {
        at: usize,
        count: usize,
    },
    MergeCells(Cells),
    /// Takes a merged block apart, or cuts a single cell into `rows` by
    /// `columns`.
    SplitCell {
        row: usize,
        column: usize,
        rows: usize,
        columns: usize,
    },
    SetBorders {
        cells: Cells,
        sides: Sides,
        line: NewLine,
    },
    SetCellFill {
        cells: Cells,
        fill: NewFill,
    },
    /// How the text of the cells stands in them. `None` leaves a setting as
    /// it is.
    SetCellText {
        cells: Cells,
        /// Left, top, right and bottom, in points.
        #[serde(default)]
        margins: Option<[f64; 4]>,
        #[serde(default)]
        anchor: Option<TextAnchor>,
        #[serde(default)]
        direction: Option<TextDirection>,
    },
    /// `id` is a style's GUID, or `None` for no style.
    SetStyle {
        id: Option<String>,
        options: StyleOptions,
    },
    /// Heights and widths in points.
    ResizeRow {
        row: usize,
        height: f64,
    },
    ResizeColumn {
        column: usize,
        width: f64,
    },
    /// Fills cells from text as a spreadsheet puts it on the clipboard, from
    /// the given cell on; the table grows to hold it.
    Paste {
        row: usize,
        column: usize,
        text: String,
    },
}

/// The children of `tcPr`, in their order (21.1.3.17).
const CELL_ORDER: &[&[&str]] = &[
    &["lnL"],
    &["lnR"],
    &["lnT"],
    &["lnB"],
    &["lnTlToBr"],
    &["lnBlToTr"],
    &["cell3D"],
    &[
        "noFill",
        "solidFill",
        "gradFill",
        "blipFill",
        "pattFill",
        "grpFill",
    ],
    &["headers"],
    &["extLst"],
];

const MERGE: [&str; 4] = ["gridSpan", "rowSpan", "hMerge", "vMerge"];

/// The elements of one table.
struct Grid {
    table: NodeId,
    columns: Vec<NodeId>,
    rows: Vec<NodeId>,
    cells: Vec<Vec<NodeId>>,
}

fn holds(block: &Cells, row: usize, column: usize) -> bool {
    (block.row..block.row + block.rows).contains(&row)
        && (block.column..block.column + block.columns).contains(&column)
}

impl Tree<'_> {
    fn named(&self, parent: NodeId, name: &str) -> Vec<NodeId> {
        self.doc
            .children(parent)
            .filter(|&c| xml::local(self.doc, c) == name)
            .collect()
    }

    fn grid(&self, found: &Found) -> Result<Grid, PptxError> {
        let table = xml::a_child(self.doc, found.shape.node, "graphic")
            .and_then(|g| xml::a_child(self.doc, g, "graphicData"))
            .and_then(|d| xml::a_child(self.doc, d, "tbl"))
            .ok_or_else(|| PptxError::BadValue("not a table".to_owned()))?;
        let columns = xml::a_child(self.doc, table, "tblGrid")
            .map(|g| self.named(g, "gridCol"))
            .unwrap_or_default();
        let rows = self.named(table, "tr");
        let cells: Vec<Vec<NodeId>> = rows.iter().map(|&r| self.named(r, "tc")).collect();
        if columns.is_empty() || rows.is_empty() || cells.iter().any(|r| r.len() != columns.len()) {
            return Err(PptxError::Unsupported(
                "a table with uneven rows".to_owned(),
            ));
        }
        Ok(Grid {
            table,
            columns,
            rows,
            cells,
        })
    }

    /// The merged blocks, by their first cells.
    fn merges(&self, grid: &Grid) -> Vec<Cells> {
        let mut out = Vec::new();
        for (row, cells) in grid.cells.iter().enumerate() {
            for (column, &cell) in cells.iter().enumerate() {
                let continued = ["hMerge", "vMerge"]
                    .iter()
                    .any(|name| xml::flag(self.doc, cell, name) == Some(true));
                let span = |name| xml::number(self.doc, cell, name).unwrap_or(1usize).max(1);
                let (rows, columns) = (span("rowSpan"), span("gridSpan"));
                if !continued && (rows > 1 || columns > 1) {
                    out.push(Cells {
                        row,
                        column,
                        rows,
                        columns,
                    });
                }
            }
        }
        out
    }

    fn write_merges(&mut self, grid: &Grid, merges: &[Cells]) -> Result<(), PptxError> {
        for (row, cells) in grid.cells.iter().enumerate() {
            for (column, &cell) in cells.iter().enumerate() {
                for name in MERGE {
                    self.doc.remove_attr(cell, None, name);
                }
                let Some(block) = merges.iter().find(|b| holds(b, row, column)) else {
                    continue;
                };
                if column == block.column && block.columns > 1 {
                    self.set(cell, "gridSpan", block.columns)?;
                }
                if column > block.column {
                    self.set(cell, "hMerge", 1)?;
                }
                if row == block.row && block.rows > 1 {
                    self.set(cell, "rowSpan", block.rows)?;
                }
                if row > block.row {
                    self.set(cell, "vMerge", 1)?;
                }
            }
        }
        Ok(())
    }

    /// A copy of a cell, column or row without what gives it its own identity.
    fn twin(&mut self, like: NodeId) -> NodeId {
        let from = self.doc.clone();
        self.doc.import(&from, like)
    }

    fn drop_named(&mut self, parent: NodeId, name: &str) -> Result<(), PptxError> {
        for one in self.named(parent, name) {
            self.doc.remove(one)?;
        }
        Ok(())
    }

    /// A cell that looks like `like` and says nothing.
    fn empty_cell(&mut self, like: NodeId) -> Result<NodeId, PptxError> {
        let cell = self.twin(like);
        for name in MERGE {
            self.doc.remove_attr(cell, None, name);
        }
        if let Some(body) = xml::a_child(self.doc, cell, "txBody") {
            let paragraphs = self.named(body, "p");
            for &one in paragraphs.iter().skip(1) {
                self.doc.remove(one)?;
            }
            if let Some(&first) = paragraphs.first() {
                for name in ["r", "br", "fld"] {
                    self.drop_named(first, name)?;
                }
            }
        }
        Ok(cell)
    }

    fn insert_columns(&mut self, grid: &Grid, at: usize, count: usize) -> Result<(), PptxError> {
        let like = at.saturating_sub(1);
        let element = grid.columns[like];
        let parent = xml::a_child(self.doc, grid.table, "tblGrid").ok_or(PptxError::BadPosition)?;
        for i in 0..count {
            let column = self.twin(element);
            self.drop_named(column, "extLst")?;
            self.doc.insert(parent, at + i, column)?;
        }
        for (row, cells) in grid.rows.iter().zip(&grid.cells) {
            let start = self
                .doc
                .children(*row)
                .position(|c| c == cells[0])
                .unwrap_or(0);
            for i in 0..count {
                let cell = self.empty_cell(cells[like])?;
                self.doc.insert(*row, start + at + i, cell)?;
            }
        }
        Ok(())
    }

    fn insert_rows(&mut self, grid: &Grid, at: usize, count: usize) -> Result<(), PptxError> {
        let like = at.saturating_sub(1);
        let start = self
            .doc
            .children(grid.table)
            .position(|c| c == grid.rows[0])
            .ok_or(PptxError::BadPosition)?;
        for i in 0..count {
            let row = self.twin(grid.rows[like]);
            self.drop_named(row, "extLst")?;
            for old in self.named(row, "tc") {
                let cell = self.empty_cell(old)?;
                let place = self.doc.children(row).position(|c| c == old).unwrap_or(0);
                self.doc.remove(old)?;
                self.doc.insert(row, place, cell)?;
            }
            self.doc.insert(grid.table, start + at + i, row)?;
        }
        Ok(())
    }

    /// Takes the paragraphs with text of every cell of `block` into its first.
    fn gather(&mut self, grid: &Grid, block: Cells) -> Result<(), PptxError> {
        let says = |tree: &Self, p: NodeId| {
            tree.doc
                .children(p)
                .any(|c| matches!(xml::local(tree.doc, c), "r" | "fld"))
        };
        let first = grid.cells[block.row][block.column];
        let Some(into) = xml::a_child(self.doc, first, "txBody") else {
            return Ok(());
        };
        for row in &grid.cells[block.row..block.row + block.rows] {
            for &cell in &row[block.column..block.column + block.columns] {
                let Some(body) = xml::a_child(self.doc, cell, "txBody") else {
                    continue;
                };
                let full: Vec<NodeId> = self
                    .named(body, "p")
                    .into_iter()
                    .filter(|&p| says(self, p))
                    .collect();
                if cell == first || full.is_empty() {
                    continue;
                }
                for empty in self.named(into, "p") {
                    if !says(self, empty) {
                        self.doc.remove(empty)?;
                    }
                }
                for paragraph in full {
                    let end = self.doc.children(into).count();
                    self.doc.move_to(paragraph, into, end)?;
                }
                if self.named(body, "p").is_empty() {
                    let empty = self.build_one("<a:p/>")?;
                    self.append(body, empty)?;
                }
            }
        }
        Ok(())
    }

    /// Replaces the text of a cell, keeping how its first paragraph and run
    /// looked.
    fn write_cell(&mut self, cell: NodeId, text: &str) -> Result<(), PptxError> {
        let body = match xml::a_child(self.doc, cell, "txBody") {
            Some(body) => body,
            None => {
                let body = self.build_one("<a:txBody><a:bodyPr/><a:lstStyle/></a:txBody>")?;
                self.doc.insert(cell, 0, body)?;
                body
            }
        };
        let old = self.named(body, "p");
        let properties = old.first().and_then(|&p| xml::a_child(self.doc, p, "pPr"));
        let look = old
            .iter()
            .flat_map(|&p| self.named(p, "r"))
            .find_map(|r| xml::a_child(self.doc, r, "rPr"));
        for line in typed(text)?.split('\n') {
            let paragraph = self.build_one("<a:p/>")?;
            self.append(body, paragraph)?;
            if let Some(properties) = properties {
                let copy = self.twin(properties);
                self.append(paragraph, copy)?;
            }
            if line.is_empty() {
                continue;
            }
            let run = self.build_one("<a:r><a:t/></a:r>")?;
            self.append(paragraph, run)?;
            if let Some(look) = look {
                let copy = self.twin(look);
                self.doc.insert(run, 0, copy)?;
            }
            let t = xml::a_child(self.doc, run, "t").ok_or(PptxError::BadPosition)?;
            self.doc.set_text(t, line)?;
        }
        for one in old {
            self.doc.remove(one)?;
        }
        Ok(())
    }

    fn cell_properties(&mut self, cell: NodeId) -> Result<NodeId, PptxError> {
        if let Some(properties) = xml::a_child(self.doc, cell, "tcPr") {
            return Ok(properties);
        }
        let properties = self.build_one("<a:tcPr/>")?;
        let at = self
            .doc
            .children(cell)
            .take_while(|&c| xml::local(self.doc, c) != "extLst")
            .count();
        self.doc.insert(cell, at, properties)?;
        Ok(properties)
    }

    fn border(&mut self, cell: NodeId, side: &str, line: &NewLine) -> Result<(), PptxError> {
        let properties = self.cell_properties(cell)?;
        let element = match xml::a_child(self.doc, properties, side) {
            Some(element) => element,
            None => {
                let element = self.build_one(&format!("<a:{side}/>"))?;
                self.put(properties, CELL_ORDER, side, Some(element))?;
                element
            }
        };
        self.stroke(element, line)
    }

    fn borders(
        &mut self,
        grid: &Grid,
        block: Cells,
        sides: Sides,
        line: &NewLine,
    ) -> Result<(), PptxError> {
        let (bottom, right) = (block.row + block.rows, block.column + block.columns);
        // Every line across, then every line down; an edge is of the cells on
        // both its sides.
        for edge in block.row..=bottom {
            let wanted = if edge == block.row {
                sides.top
            } else if edge == bottom {
                sides.bottom
            } else {
                sides.inside_across
            };
            for column in block.column..right {
                if !wanted {
                    break;
                }
                if edge > 0 {
                    self.border(grid.cells[edge - 1][column], "lnB", line)?;
                }
                if edge < grid.rows.len() {
                    self.border(grid.cells[edge][column], "lnT", line)?;
                }
            }
        }
        for edge in block.column..=right {
            let wanted = if edge == block.column {
                sides.left
            } else if edge == right {
                sides.right
            } else {
                sides.inside_down
            };
            for row in block.row..bottom {
                if !wanted {
                    break;
                }
                if edge > 0 {
                    self.border(grid.cells[row][edge - 1], "lnR", line)?;
                }
                if edge < grid.columns.len() {
                    self.border(grid.cells[row][edge], "lnL", line)?;
                }
            }
        }
        Ok(())
    }

    fn set_style(
        &mut self,
        table: NodeId,
        id: Option<&str>,
        options: StyleOptions,
    ) -> Result<(), PptxError> {
        let properties = match xml::a_child(self.doc, table, "tblPr") {
            Some(properties) => properties,
            None => {
                let properties = self.build_one("<a:tblPr/>")?;
                self.doc.insert(table, 0, properties)?;
                properties
            }
        };
        for (name, on) in [
            ("firstRow", options.first_row),
            ("lastRow", options.last_row),
            ("firstCol", options.first_column),
            ("lastCol", options.last_column),
            ("bandRow", options.banded_rows),
            ("bandCol", options.banded_columns),
        ] {
            if on {
                self.set(properties, name, 1)?;
            } else {
                self.doc.remove_attr(properties, None, name);
            }
        }
        self.drop_named(properties, "tableStyleId")?;
        if let Some(id) = id {
            let guid = |c: char| c.is_ascii_hexdigit() || matches!(c, '{' | '}' | '-');
            if id.is_empty() || !id.chars().all(guid) {
                return Err(PptxError::BadValue(format!("table style {id}")));
            }
            let element = self.build_one(&format!("<a:tableStyleId>{id}</a:tableStyleId>"))?;
            let at = self
                .doc
                .children(properties)
                .take_while(|&c| xml::local(self.doc, c) != "extLst")
                .count();
            self.doc.insert(properties, at, element)?;
        }
        Ok(())
    }

    /// Makes the frame as wide as the columns and as high as the rows.
    fn size_table(&mut self, found: &Found) -> Result<(), PptxError> {
        let grid = self.grid(found)?;
        let sum = |elements: &[NodeId], name: &str| -> i64 {
            elements
                .iter()
                .filter_map(|&e| xml::number::<i64>(self.doc, e, name))
                .sum()
        };
        let (width, height) = (sum(&grid.columns, "w"), sum(&grid.rows, "h"));
        if let Some(extent) = xml::child(self.doc, found.shape.node, "xfrm")
            .and_then(|x| xml::a_child(self.doc, x, "ext"))
        {
            self.set(extent, "cx", width)?;
            self.set(extent, "cy", height)?;
        }
        Ok(())
    }

    fn split(
        &mut self,
        found: &Found,
        row: usize,
        column: usize,
        rows: usize,
        columns: usize,
    ) -> Result<(), PptxError> {
        let grid = self.grid(found)?;
        if row >= grid.rows.len() || column >= grid.columns.len() {
            return Err(PptxError::BadPosition);
        }
        let mut merges = self.merges(&grid);
        if let Some(at) = merges.iter().position(|b| holds(b, row, column)) {
            merges.remove(at);
            return self.write_merges(&grid, &merges);
        }
        let too_many = grid.rows.len().saturating_add(rows) > MOST_ROWS + 1
            || grid.columns.len().saturating_add(columns) > MOST_COLUMNS + 1;
        if rows == 0 || columns == 0 || too_many {
            return Err(PptxError::BadValue(format!(
                "a split into {rows} by {columns}"
            )));
        }
        let halve = |tree: &mut Self, elements: &[NodeId], name: &str, whole: NodeId, parts| {
            let size = xml::number::<i64>(tree.doc, whole, name).unwrap_or(0) / parts as i64;
            elements.iter().try_for_each(|&e| tree.set(e, name, size))
        };
        if columns > 1 {
            let grid = self.grid(found)?;
            self.insert_columns(&grid, column + 1, columns - 1)?;
            let grid = self.grid(found)?;
            let whole = grid.columns[column];
            halve(
                self,
                &grid.columns[column + 1..column + columns],
                "w",
                whole,
                columns,
            )?;
            halve(self, &[whole], "w", whole, columns)?;
            for block in &mut merges {
                if (block.column..block.column + block.columns).contains(&column) {
                    block.columns += columns - 1;
                } else if block.column > column {
                    block.column += columns - 1;
                }
            }
            for other in (0..grid.rows.len()).filter(|&r| r != row) {
                if !merges.iter().any(|b| holds(b, other, column)) {
                    merges.push(Cells {
                        row: other,
                        column,
                        rows: 1,
                        columns,
                    });
                }
            }
        }
        if rows > 1 {
            let grid = self.grid(found)?;
            self.insert_rows(&grid, row + 1, rows - 1)?;
            let grid = self.grid(found)?;
            let whole = grid.rows[row];
            halve(self, &grid.rows[row + 1..row + rows], "h", whole, rows)?;
            halve(self, &[whole], "h", whole, rows)?;
            for block in &mut merges {
                if (block.row..block.row + block.rows).contains(&row) {
                    block.rows += rows - 1;
                } else if block.row > row {
                    block.row += rows - 1;
                }
            }
            for other in (0..grid.columns.len()).filter(|c| !(column..column + columns).contains(c))
            {
                if !merges.iter().any(|b| holds(b, row, other)) {
                    merges.push(Cells {
                        row,
                        column: other,
                        rows,
                        columns: 1,
                    });
                }
            }
        }
        let grid = self.grid(found)?;
        self.write_merges(&grid, &merges)?;
        self.size_table(found)
    }

    pub(super) fn table(&mut self, found: &Found, op: &TableOp) -> Result<(), PptxError> {
        let grid = self.grid(found)?;
        let (rows, columns) = (grid.rows.len(), grid.columns.len());
        let mut merges = self.merges(&grid);
        let inside = |block: Cells| {
            let fits = block.rows > 0
                && block.columns > 0
                && block.row + block.rows <= rows
                && block.column + block.columns <= columns;
            fits.then_some(block).ok_or(PptxError::BadPosition)
        };
        match op {
            TableOp::InsertRows { at, count } => {
                if *at > rows || rows.saturating_add(*count) > MOST_ROWS {
                    return Err(PptxError::BadPosition);
                }
                self.insert_rows(&grid, *at, *count)?;
                for block in &mut merges {
                    if block.row >= *at {
                        block.row += count;
                    } else if block.row + block.rows > *at {
                        block.rows += count;
                    }
                }
                let grid = self.grid(found)?;
                self.write_merges(&grid, &merges)?;
                self.size_table(found)?;
            }
            TableOp::InsertColumns { at, count } => {
                if *at > columns || columns.saturating_add(*count) > MOST_COLUMNS {
                    return Err(PptxError::BadPosition);
                }
                self.insert_columns(&grid, *at, *count)?;
                for block in &mut merges {
                    if block.column >= *at {
                        block.column += count;
                    } else if block.column + block.columns > *at {
                        block.columns += count;
                    }
                }
                let grid = self.grid(found)?;
                self.write_merges(&grid, &merges)?;
                self.size_table(found)?;
            }
            TableOp::DeleteRows { at, count } | TableOp::DeleteColumns { at, count } => {
                let down = matches!(op, TableOp::DeleteRows { .. });
                let whole = if down { rows } else { columns };
                let end = at.saturating_add(*count);
                if *at >= whole || end > whole || *count == whole {
                    return Err(PptxError::BadPosition);
                }
                // A merged block's text is in its first cell. Where that cell
                // goes and the block stays, the text moves to the next one.
                let before = self.doc.clone();
                for block in &merges {
                    let (start, length) = if down {
                        (block.row, block.rows)
                    } else {
                        (block.column, block.columns)
                    };
                    if start < *at || start >= end || start + length <= end {
                        continue;
                    }
                    let next = if down {
                        grid.cells[end][block.column]
                    } else {
                        grid.cells[block.row][end]
                    };
                    let own = |doc: &XmlDoc, cell| {
                        doc.children(cell)
                            .filter(|&c| matches!(xml::local(doc, c), "txBody" | "tcPr"))
                            .collect::<Vec<_>>()
                    };
                    for child in own(self.doc, next) {
                        self.doc.remove(child)?;
                    }
                    for (index, child) in own(&before, grid.cells[block.row][block.column])
                        .into_iter()
                        .enumerate()
                    {
                        let copy = self.doc.import(&before, child);
                        self.doc.insert(next, index, copy)?;
                    }
                }
                if down {
                    for &row in &grid.rows[*at..end] {
                        self.doc.remove(row)?;
                    }
                } else {
                    for &column in &grid.columns[*at..end] {
                        self.doc.remove(column)?;
                    }
                    for cells in &grid.cells {
                        for &cell in &cells[*at..end] {
                            self.doc.remove(cell)?;
                        }
                    }
                }
                for block in &mut merges {
                    let (start, length) = if down {
                        (&mut block.row, &mut block.rows)
                    } else {
                        (&mut block.column, &mut block.columns)
                    };
                    let lost = end.min(*start + *length).saturating_sub((*at).max(*start));
                    *length -= lost;
                    if *start >= end {
                        *start -= end - at;
                    } else if *start > *at {
                        *start = *at;
                    }
                }
                merges.retain(|b| b.rows > 0 && b.columns > 0 && (b.rows > 1 || b.columns > 1));
                let grid = self.grid(found)?;
                self.write_merges(&grid, &merges)?;
                self.size_table(found)?;
            }
            TableOp::MergeCells(block) => {
                let mut block = inside(*block)?;
                // Grown until no other merged block is cut.
                while let Some(at) = merges.iter().position(|b| {
                    b.row < block.row + block.rows
                        && block.row < b.row + b.rows
                        && b.column < block.column + block.columns
                        && block.column < b.column + b.columns
                }) {
                    let other = merges.remove(at);
                    let (row, column) = (block.row.min(other.row), block.column.min(other.column));
                    block = Cells {
                        row,
                        column,
                        rows: (block.row + block.rows).max(other.row + other.rows) - row,
                        columns: (block.column + block.columns).max(other.column + other.columns)
                            - column,
                    };
                }
                if block.rows > 1 || block.columns > 1 {
                    self.gather(&grid, block)?;
                    merges.push(block);
                }
                self.write_merges(&grid, &merges)?;
            }
            TableOp::SplitCell {
                row,
                column,
                rows,
                columns,
            } => self.split(found, *row, *column, *rows, *columns)?,
            TableOp::SetBorders { cells, sides, line } => {
                self.borders(&grid, inside(*cells)?, *sides, line)?;
            }
            TableOp::SetCellFill { cells, fill } => {
                let block = inside(*cells)?;
                let element = paint::fill(fill)?;
                for row in &grid.cells[block.row..block.row + block.rows] {
                    for &cell in &row[block.column..block.column + block.columns] {
                        let properties = self.cell_properties(cell)?;
                        let node = match &element {
                            Some(element) => Some(self.build_one(element)?),
                            None => None,
                        };
                        self.put(properties, CELL_ORDER, "noFill", node)?;
                    }
                }
            }
            TableOp::SetCellText {
                cells,
                margins,
                anchor,
                direction,
            } => {
                let mut attributes = Vec::new();
                if let Some(margins) = margins {
                    for (name, points) in ["marL", "marT", "marR", "marB"].into_iter().zip(margins)
                    {
                        attributes.push((name, length(*points)?));
                    }
                }
                if let Some(anchor) = anchor {
                    attributes.push(("anchor", anchor.written().to_owned()));
                }
                if let Some(direction) = direction {
                    attributes.push(("vert", direction.written().to_owned()));
                }
                let block = inside(*cells)?;
                for row in &grid.cells[block.row..block.row + block.rows] {
                    for &cell in &row[block.column..block.column + block.columns] {
                        let properties = self.cell_properties(cell)?;
                        for (name, value) in &attributes {
                            self.set(properties, name, value.clone())?;
                        }
                    }
                }
            }
            TableOp::SetStyle { id, options } => {
                self.set_style(grid.table, id.as_deref(), *options)?;
            }
            TableOp::ResizeRow { row, height } => {
                let element = *grid.rows.get(*row).ok_or(PptxError::BadPosition)?;
                if !height.is_finite() || *height < 0.0 {
                    return Err(PptxError::BadValue("a height below nothing".to_owned()));
                }
                self.set(element, "h", emu(*height))?;
                self.size_table(found)?;
            }
            TableOp::ResizeColumn { column, width } => {
                let element = *grid.columns.get(*column).ok_or(PptxError::BadPosition)?;
                if !width.is_finite() || *width < 0.0 {
                    return Err(PptxError::BadValue("a width below nothing".to_owned()));
                }
                self.set(element, "w", emu(*width))?;
                self.size_table(found)?;
            }
            TableOp::Paste { row, column, text } => {
                let values = fields(text);
                let width = values.iter().map(Vec::len).max().unwrap_or(0);
                let (tall, wide) = (
                    row.saturating_add(values.len()),
                    column.saturating_add(width),
                );
                if *row >= rows || *column >= columns || tall > MOST_ROWS || wide > MOST_COLUMNS {
                    return Err(PptxError::BadPosition);
                }
                // A value in a cell a merge covers would be saved and never
                // shown.
                let hidden = values.iter().enumerate().any(|(down, line)| {
                    line.iter().enumerate().any(|(across, value)| {
                        let (at_row, at_column) = (row + down, column + across);
                        !value.is_empty()
                            && merges.iter().any(|block| {
                                holds(block, at_row, at_column)
                                    && (at_row, at_column) != (block.row, block.column)
                            })
                    })
                });
                if hidden {
                    return Err(PptxError::Unsupported(
                        "pasting into cells a merge covers".to_owned(),
                    ));
                }
                if tall > rows {
                    self.insert_rows(&grid, rows, tall - rows)?;
                    let grid = self.grid(found)?;
                    self.write_merges(&grid, &merges)?;
                }
                if wide > columns {
                    let grid = self.grid(found)?;
                    self.insert_columns(&grid, columns, wide - columns)?;
                    let grid = self.grid(found)?;
                    self.write_merges(&grid, &merges)?;
                }
                let grid = self.grid(found)?;
                for (down, line) in values.iter().enumerate() {
                    for (across, value) in line.iter().enumerate() {
                        self.write_cell(grid.cells[row + down][column + across], value)?;
                    }
                }
                self.size_table(found)?;
            }
        }
        Ok(())
    }
}

/// The rows and fields of tab separated text, where a field in quotes may hold
/// tabs, line ends and doubled quotes (RFC 4180's quoting).
fn fields(text: &str) -> Vec<Vec<String>> {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut letters = text.chars().peekable();
    while let Some(letter) = letters.next() {
        match letter {
            '"' if quoted && letters.peek() == Some(&'"') => {
                letters.next();
                field.push('"');
            }
            '"' if quoted => quoted = false,
            '"' if field.is_empty() => quoted = true,
            '\t' if !quoted => row.push(std::mem::take(&mut field)),
            '\n' if !quoted => {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
            }
            other => field.push(other),
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows
}
