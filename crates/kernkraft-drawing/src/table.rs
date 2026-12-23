// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Tables (ECMA-376 Part 1, 21.1.3) and table styles (20.1.4.2).

use std::collections::BTreeMap;

use kernkraft_opc::{NodeId, XmlDoc};
use kernkraft_scene::{FillRule, Path, Rect, Step};
use kernkraft_typeset::fonts::FontSet;
use kernkraft_typeset::frame::{Autofit, Overflow};
use kernkraft_typeset::line::TextLayout;

use crate::colour::{Colour, Palette};
use crate::fill::{fill_step, Fill};
use crate::frame::{Frame, Surroundings};
use crate::line::{line_step, Line};
use crate::style::StyleRef;
use crate::text::{
    read_text, set_text, text_steps, Inherited, StyleText, Text, TextContext, TextPlace, TextSource,
};
use crate::xml;
use crate::DrawingError;

/// A table and what it takes its looks from.
#[derive(Clone, Copy)]
pub struct TableSource<'a> {
    pub doc: &'a XmlDoc,
    /// The `tbl`.
    pub table: NodeId,
    /// The `tblStyle` its `tableStyleId` names, if the document has it.
    pub style: Option<(&'a XmlDoc, NodeId)>,
    /// What its text inherits from.
    pub inherited: &'a [Inherited<'a>],
}

/// A drawn table: its steps and the sizes its rows and columns took.
pub struct DrawnTable {
    pub steps: Vec<Step>,
    pub columns: Vec<f64>,
    pub rows: Vec<f64>,
    /// The box of each cell that is not covered by a merge, with its row and
    /// column.
    pub cells: Vec<(usize, usize, Rect)>,
    /// The text of each cell that has some, as set.
    pub texts: Vec<CellText>,
}

/// A cell's set text and the box it stands in.
pub struct CellText {
    pub row: usize,
    pub column: usize,
    pub rect: Rect,
    pub layout: TextLayout,
    /// What was set, with each run's look.
    pub text: Text,
}

/// The style of this id in a table style list, if it is there.
pub fn table_style(doc: &XmlDoc, id: &str) -> Option<NodeId> {
    xml::elements(doc, doc.root())
        .find(|&n| xml::local(doc, n) == "tblStyle" && xml::attr(doc, n, "styleId") == Some(id))
}

/// What of the table a part of a style covers.
#[derive(Debug, Clone, Copy)]
struct Flags {
    first_row: bool,
    last_row: bool,
    first_column: bool,
    last_column: bool,
    banded_rows: bool,
    banded_columns: bool,
}

/// A range of rows and columns a style part covers, the last not included.
#[derive(Debug, Clone, Copy)]
struct Region {
    rows: (usize, usize),
    columns: (usize, usize),
}

/// The parts of a style that cover the cell at `row` and `column`, each
/// over the ones before it (20.1.4.2.26).
fn regions(
    flags: Flags,
    (row, column): (usize, usize),
    (rows, columns): (usize, usize),
) -> Vec<(&'static str, Region)> {
    let whole = Region {
        rows: (0, rows),
        columns: (0, columns),
    };
    let top = usize::from(flags.first_row);
    let bottom = rows.saturating_sub(usize::from(flags.last_row));
    let left = usize::from(flags.first_column);
    let right = columns.saturating_sub(usize::from(flags.last_column));
    let is_first_row = flags.first_row && row == 0;
    let is_last_row = flags.last_row && row + 1 == rows;
    let is_first_column = flags.first_column && column == 0;
    let is_last_column = flags.last_column && column + 1 == columns;
    let mut found = vec![("wholeTbl", whole)];
    if flags.banded_columns && column >= left && column < right {
        let name = if (column - left) % 2 == 0 {
            "band1V"
        } else {
            "band2V"
        };
        let region = Region {
            rows: (top, bottom),
            columns: (column, column + 1),
        };
        found.push((name, region));
    }
    if flags.banded_rows && row >= top && row < bottom {
        let name = if (row - top) % 2 == 0 {
            "band1H"
        } else {
            "band2H"
        };
        let region = Region {
            rows: (row, row + 1),
            columns: (left, right),
        };
        found.push((name, region));
    }
    let column_region = |c: usize| Region {
        rows: (0, rows),
        columns: (c, c + 1),
    };
    let row_region = |r: usize| Region {
        rows: (r, r + 1),
        columns: (0, columns),
    };
    let one = Region {
        rows: (row, row + 1),
        columns: (column, column + 1),
    };
    for (covers, name, region) in [
        (is_last_column, "lastCol", column_region(column)),
        (is_first_column, "firstCol", column_region(column)),
        (is_last_row, "lastRow", row_region(row)),
        (is_first_row, "firstRow", row_region(row)),
        (is_last_row && is_last_column, "seCell", one),
        (is_last_row && is_first_column, "swCell", one),
        (is_first_row && is_last_column, "neCell", one),
        (is_first_row && is_first_column, "nwCell", one),
    ] {
        if covers {
            found.push((name, region));
        }
    }
    found
}

/// The four sides of a cell and its two diagonals.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    Left,
    Right,
    Top,
    Bottom,
    Down,
    Up,
}

/// A line along part of the grid, and whether the cell said it itself.
struct Edge<'a> {
    own: bool,
    line: Line,
    palette: Palette<'a>,
    from: (f64, f64),
    to: (f64, f64),
}

/// A cell that is not covered by a merge.
struct Cell {
    row: usize,
    column: usize,
    rows: usize,
    columns: usize,
    node: NodeId,
    text: Option<Text>,
}

struct Table<'a, 'b> {
    source: TableSource<'a>,
    theme: &'b crate::theme::Theme,
    palette: Palette<'b>,
    flags: Flags,
    size: (usize, usize),
}

impl<'a, 'b> Table<'a, 'b>
where
    'a: 'b,
{
    /// The elements `name` of the style parts over a cell, with the region
    /// of each, the nearest last.
    fn parts(&self, at: (usize, usize), name: &str) -> Vec<(&'a XmlDoc, NodeId, Region)> {
        let Some((doc, style)) = self.source.style else {
            return Vec::new();
        };
        regions(self.flags, at, self.size)
            .into_iter()
            .filter_map(|(part, region)| {
                let part = xml::child(doc, style, part)?;
                let node = xml::child(doc, part, name)?;
                Some((doc, node, region))
            })
            .collect()
    }

    /// What the style says of a cell's text (`tcTxStyle`).
    fn text_style(&self, at: (usize, usize)) -> Result<StyleText, DrawingError> {
        let mut style = StyleText::default();
        let toggle = |text: &str| match text {
            "on" => Some(Some(true)),
            "off" => Some(Some(false)),
            "def" => Some(None),
            _ => None,
        };
        for (doc, node, _) in self.parts(at, "tcTxStyle") {
            if let Some(v) = xml::optional(doc, node, "b", toggle)?.flatten() {
                style.bold = Some(v);
            }
            if let Some(v) = xml::optional(doc, node, "i", toggle)?.flatten() {
                style.italic = Some(v);
            }
            if let Some(colour) = Colour::inside(doc, node)? {
                style.colour = Some(colour);
            }
            if let Some(reference) = xml::child(doc, node, "fontRef") {
                style.typeface = match xml::required(doc, reference, "idx")? {
                    "major" => Some("+mj-lt".to_owned()),
                    "minor" => Some("+mn-lt".to_owned()),
                    _ => style.typeface,
                };
                if let Some(colour) = Colour::inside(doc, reference)? {
                    style.colour = Some(colour);
                }
            }
            if let Some(latin) =
                xml::child(doc, node, "font").and_then(|f| xml::child(doc, f, "latin"))
            {
                style.typeface = Some(xml::required(doc, latin, "typeface")?.to_owned());
            }
        }
        Ok(style)
    }

    /// The fill a `fill` or `fillRef` inside `node` gives.
    fn styled_fill(
        &self,
        doc: &XmlDoc,
        node: NodeId,
    ) -> Result<Option<(Fill, Palette<'b>)>, DrawingError> {
        if let Some(fill) = xml::child(doc, node, "fill") {
            return Ok(Fill::inside(doc, fill)?.map(|f| (f, self.palette)));
        }
        let Some(reference) = xml::child(doc, node, "fillRef") else {
            return Ok(None);
        };
        let reference = StyleRef::read(doc, reference)?;
        Ok(self
            .theme
            .styled_fill(&reference, self.palette)?
            .map(|(f, p)| (f.clone(), p)))
    }

    /// A cell's own fill, or the style's.
    fn cell_fill(&self, cell: &Cell) -> Result<Option<(Fill, Palette<'b>)>, DrawingError> {
        let doc = self.source.doc;
        if let Some(properties) = xml::child(doc, cell.node, "tcPr") {
            if let Some(fill) = Fill::inside(doc, properties)? {
                return Ok(Some((fill, self.palette)));
            }
        }
        let mut fill = None;
        for (doc, node, _) in self.parts((cell.row, cell.column), "tcStyle") {
            fill = self.styled_fill(doc, node)?.or(fill);
        }
        Ok(fill)
    }

    /// The line on one side of a cell for the grid segment at `row` and
    /// `column` of it: the cell's own, or the style's.
    fn side(
        &self,
        cell: &Cell,
        side: Side,
        (row, column): (usize, usize),
    ) -> Result<Option<(bool, Line, Palette<'b>)>, DrawingError> {
        let doc = self.source.doc;
        let own = match side {
            Side::Left => "lnL",
            Side::Right => "lnR",
            Side::Top => "lnT",
            Side::Bottom => "lnB",
            Side::Down => "lnTlToBr",
            Side::Up => "lnBlToTr",
        };
        if let Some(line) = xml::child(doc, cell.node, "tcPr").and_then(|p| xml::child(doc, p, own))
        {
            return Ok(Some((true, Line::read(doc, line)?, self.palette)));
        }
        let mut found = None;
        for (doc, node, region) in self.parts((cell.row, cell.column), "tcStyle") {
            let Some(borders) = xml::child(doc, node, "tcBdr") else {
                continue;
            };
            // A segment on the region's edge takes that side's line, one
            // within it the line between.
            let name = match side {
                Side::Left if column == region.columns.0 => "left",
                Side::Right if column + 1 == region.columns.1 => "right",
                Side::Left | Side::Right => "insideV",
                Side::Top if row == region.rows.0 => "top",
                Side::Bottom if row + 1 == region.rows.1 => "bottom",
                Side::Top | Side::Bottom => "insideH",
                Side::Down => "tl2br",
                Side::Up => "tr2bl",
            };
            let Some(border) = xml::child(doc, borders, name) else {
                continue;
            };
            if let Some(line) = xml::child(doc, border, "ln") {
                found = Some((false, Line::read(doc, line)?, self.palette));
            } else if let Some(reference) = xml::child(doc, border, "lnRef") {
                let reference = StyleRef::read(doc, reference)?;
                if let Some((line, palette)) = self.theme.styled_line(&reference, self.palette)? {
                    found = Some((false, line.clone(), palette));
                }
            }
        }
        Ok(found)
    }
}

fn covered(doc: &XmlDoc, cell: NodeId) -> Result<bool, DrawingError> {
    Ok(
        xml::optional(doc, cell, "hMerge", xml::boolean)?.unwrap_or_default()
            || xml::optional(doc, cell, "vMerge", xml::boolean)?.unwrap_or_default(),
    )
}

/// Where each of `sizes` starts from `start`, and where the last ends.
fn edges_of(start: f64, sizes: &[f64]) -> Vec<f64> {
    let mut at = start;
    let mut edges = vec![at];
    for size in sizes {
        at += size;
        edges.push(at);
    }
    edges
}

/// The margins, anchor and direction a cell's properties give its text
/// (21.1.3.17).
fn place_text(doc: &XmlDoc, cell: NodeId, text: &mut Text) -> Result<(), DrawingError> {
    let plain = crate::text::BodyProperties::default();
    let mut body = plain;
    if let Some(properties) = xml::child(doc, cell, "tcPr") {
        let length = |name, otherwise| -> Result<f64, DrawingError> {
            Ok(xml::optional(doc, properties, name, xml::points)?.unwrap_or(otherwise))
        };
        body.insets.left = length("marL", body.insets.left)?;
        body.insets.right = length("marR", body.insets.right)?;
        body.insets.top = length("marT", body.insets.top)?;
        body.insets.bottom = length("marB", body.insets.bottom)?;
        body.anchor =
            xml::optional(doc, properties, "anchor", crate::text::anchor)?.unwrap_or(body.anchor);
        body.anchor_centre =
            xml::optional(doc, properties, "anchorCtr", xml::boolean)?.unwrap_or_default();
        body.direction =
            xml::optional(doc, properties, "vert", crate::text::direction)?.unwrap_or_default();
    }
    body.autofit = Autofit::None;
    body.overflow = Overflow::Show;
    text.body = body;
    Ok(())
}

/// The steps of a table whose top left corner is that of the frame.
pub fn table_steps(
    source: &TableSource<'_>,
    context: &TextContext<'_>,
    fonts: &FontSet,
    around: &Surroundings<'_>,
) -> Result<DrawnTable, DrawingError> {
    let doc = source.doc;
    let grid = xml::required_child(doc, source.table, "tblGrid")?;
    let mut columns = Vec::new();
    for column in xml::elements(doc, grid).filter(|&c| xml::local(doc, c) == "gridCol") {
        columns.push(xml::needed(doc, column, "w", xml::points)?);
    }
    let lines: Vec<NodeId> = xml::elements(doc, source.table)
        .filter(|&c| xml::local(doc, c) == "tr")
        .collect();
    let mut rows = Vec::new();
    for &row in &lines {
        rows.push(xml::needed(doc, row, "h", xml::points)?);
    }
    let properties = xml::child(doc, source.table, "tblPr");
    let flag = |name| -> Result<bool, DrawingError> {
        Ok(match properties {
            Some(p) => xml::optional(doc, p, name, xml::boolean)?.unwrap_or_default(),
            None => false,
        })
    };
    let table = Table {
        source: *source,
        theme: context.theme,
        palette: around.palette,
        flags: Flags {
            first_row: flag("firstRow")?,
            last_row: flag("lastRow")?,
            first_column: flag("firstCol")?,
            last_column: flag("lastCol")?,
            banded_rows: flag("bandRow")?,
            banded_columns: flag("bandCol")?,
        },
        size: (rows.len(), columns.len()),
    };
    let right_to_left = flag("rtl")?;
    let cells = read_cells(&table, context, &lines, columns.len())?;
    let widths = |cell: &Cell, columns: &[f64]| -> f64 {
        columns.iter().skip(cell.column).take(cell.columns).sum()
    };
    grow(&cells, &columns, &mut rows, fonts, widths)?;

    let origin = (around.frame.rect.x, around.frame.rect.y);
    let ys = edges_of(origin.1, &rows);
    // Columns are counted from the right of a right to left table.
    let mut ordered = columns.clone();
    if right_to_left {
        ordered.reverse();
    }
    let xs = edges_of(origin.0, &ordered);
    let count = columns.len();
    let across = |from: usize, to: usize| -> (f64, f64) {
        let (from, to) = if right_to_left {
            (count - to, count - from)
        } else {
            (from, to)
        };
        (xs[from], xs[to])
    };
    let boxed = |cell: &Cell| -> Rect {
        let (x0, x1) = across(cell.column, cell.column + cell.columns);
        let y0 = ys[cell.row];
        Rect {
            x: x0,
            y: y0,
            width: x1 - x0,
            height: ys[cell.row + cell.rows] - y0,
        }
    };

    let mut steps = background(&table, around, &xs, &ys)?;
    for cell in &cells {
        let rect = boxed(cell);
        if let Some((fill, palette)) = table.cell_fill(cell)? {
            let surroundings = Surroundings {
                palette,
                frame: Frame::upright(rect),
                ..*around
            };
            steps.extend(fill_step(
                &fill,
                Path::rect(rect),
                FillRule::NonZero,
                &surroundings,
            )?);
        }
    }
    steps.extend(borders(&table, &cells, around, &ys, across, right_to_left)?);
    let mut texts = Vec::new();
    for cell in &cells {
        let Some(text) = &cell.text else {
            continue;
        };
        let rect = boxed(cell);
        let layout = set_text(text, rect, fonts)?;
        steps.extend(text_steps(
            text,
            &layout,
            fonts,
            &TextPlace::upright(rect),
            around,
        )?);
        texts.push(CellText {
            row: cell.row,
            column: cell.column,
            rect,
            layout,
            text: text.clone(),
        });
    }
    let boxes = cells.iter().map(|c| (c.row, c.column, boxed(c))).collect();
    Ok(DrawnTable {
        steps,
        columns,
        rows,
        cells: boxes,
        texts,
    })
}

fn read_cells(
    table: &Table<'_, '_>,
    context: &TextContext<'_>,
    lines: &[NodeId],
    columns: usize,
) -> Result<Vec<Cell>, DrawingError> {
    let doc = table.source.doc;
    let mut cells = Vec::new();
    for (row, &line) in lines.iter().enumerate() {
        let found = xml::elements(doc, line).filter(|&c| xml::local(doc, c) == "tc");
        for (column, node) in found.enumerate().take(columns) {
            if covered(doc, node)? {
                continue;
            }
            let span = |name, room: usize| -> Result<usize, DrawingError> {
                Ok(xml::optional(doc, node, name, |t| t.parse::<usize>().ok())?
                    .unwrap_or(1)
                    .clamp(1, room))
            };
            let text = match xml::child(doc, node, "txBody") {
                Some(body) => {
                    let style = table.text_style((row, column))?;
                    let source = TextSource {
                        doc,
                        body,
                        inherited: table.source.inherited,
                        style: &style,
                    };
                    let mut text = read_text(&source, context)?;
                    place_text(doc, node, &mut text)?;
                    Some(text)
                }
                None => None,
            };
            cells.push(Cell {
                row,
                column,
                rows: span("rowSpan", lines.len() - row)?,
                columns: span("gridSpan", columns - column)?,
                node,
                text,
            });
        }
    }
    Ok(cells)
}

/// Makes each row high enough for its text; a cell over several rows grows
/// the last of them.
fn grow(
    cells: &[Cell],
    columns: &[f64],
    rows: &mut [f64],
    fonts: &FontSet,
    widths: impl Fn(&Cell, &[f64]) -> f64,
) -> Result<(), DrawingError> {
    let mut ordered: Vec<&Cell> = cells.iter().collect();
    ordered.sort_by_key(|c| (c.rows > 1, c.row + c.rows));
    for cell in ordered {
        let Some(text) = &cell.text else {
            continue;
        };
        // Turned text runs along the row's height and does not grow it.
        if text.body.direction != kernkraft_typeset::frame::Direction::Horizontal {
            continue;
        }
        let rect = Rect {
            x: 0.0,
            y: 0.0,
            width: widths(cell, columns),
            height: 0.0,
        };
        let layout = set_text(text, rect, fonts)?;
        let needed = layout.height + text.body.insets.top + text.body.insets.bottom;
        let held: f64 = rows.iter().skip(cell.row).take(cell.rows).sum();
        if needed > held {
            rows[cell.row + cell.rows - 1] += needed - held;
        }
    }
    Ok(())
}

/// The table's own background (`tblBg`), behind every cell.
fn background(
    table: &Table<'_, '_>,
    around: &Surroundings<'_>,
    xs: &[f64],
    ys: &[f64],
) -> Result<Vec<Step>, DrawingError> {
    let Some((doc, style)) = table.source.style else {
        return Ok(Vec::new());
    };
    let Some(node) = xml::child(doc, style, "tblBg") else {
        return Ok(Vec::new());
    };
    let Some((fill, palette)) = table.styled_fill(doc, node)? else {
        return Ok(Vec::new());
    };
    let rect = Rect {
        x: xs[0],
        y: ys[0],
        width: xs.last().copied().unwrap_or(xs[0]) - xs[0],
        height: ys.last().copied().unwrap_or(ys[0]) - ys[0],
    };
    let surroundings = Surroundings {
        palette,
        frame: Frame::upright(rect),
        ..*around
    };
    Ok(
        fill_step(&fill, Path::rect(rect), FillRule::NonZero, &surroundings)?
            .into_iter()
            .collect(),
    )
}

/// The lines of every cell, each segment of the grid drawn once: a cell's own
/// line stands over a style's, and else the later cell's over the earlier.
fn borders<'a: 'b, 'b>(
    table: &Table<'a, 'b>,
    cells: &[Cell],
    around: &Surroundings<'_>,
    ys: &[f64],
    across: impl Fn(usize, usize) -> (f64, f64),
    right_to_left: bool,
) -> Result<Vec<Step>, DrawingError> {
    // Keyed by whether the segment is level, its grid line and its place.
    let mut segments: BTreeMap<(bool, usize, usize), Edge<'b>> = BTreeMap::new();
    let mut diagonals = Vec::new();
    for cell in cells {
        let last_row = cell.row + cell.rows;
        let last_column = cell.column + cell.columns;
        let mut wanted = Vec::new();
        for column in cell.column..last_column {
            let (x0, x1) = across(column, column + 1);
            for (side, row, line) in [
                (Side::Top, cell.row, cell.row),
                (Side::Bottom, last_row - 1, last_row),
            ] {
                let key = (true, line, column);
                wanted.push((key, side, (row, column), (x0, ys[line]), (x1, ys[line])));
            }
        }
        let (left, right) = across(cell.column, last_column);
        for row in cell.row..last_row {
            // The first column of a right to left table is its rightmost.
            let ends = if right_to_left {
                (right, left)
            } else {
                (left, right)
            };
            for (side, column, line, x) in [
                (Side::Left, cell.column, cell.column, ends.0),
                (Side::Right, last_column - 1, last_column, ends.1),
            ] {
                let key = (false, line, row);
                wanted.push((key, side, (row, column), (x, ys[row]), (x, ys[row + 1])));
            }
        }
        for (key, side, at, from, to) in wanted {
            let Some((own, line, palette)) = table.side(cell, side, at)? else {
                continue;
            };
            if segments.get(&key).is_some_and(|held| held.own && !own) {
                continue;
            }
            segments.insert(
                key,
                Edge {
                    own,
                    line,
                    palette,
                    from,
                    to,
                },
            );
        }
        let (top, bottom) = (ys[cell.row], ys[last_row]);
        for (side, from, to) in [
            (Side::Down, (left, top), (right, bottom)),
            (Side::Up, (left, bottom), (right, top)),
        ] {
            if let Some((own, line, palette)) = table.side(cell, side, (cell.row, cell.column))? {
                diagonals.push(Edge {
                    own,
                    line,
                    palette,
                    from,
                    to,
                });
            }
        }
    }
    let mut steps = Vec::new();
    for edge in segments.into_values().chain(diagonals) {
        let mut path = Path::new();
        path.move_to(edge.from);
        path.line_to(edge.to);
        let surroundings = Surroundings {
            palette: edge.palette,
            ..*around
        };
        steps.extend(line_step(&edge.line, path, &surroundings)?);
    }
    Ok(steps)
}
