// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The cells of a chart's embedded workbook (ECMA-376 Part 1, clause 18),
//! read where the chart keeps no copy of its own.

use std::sync::Arc;

use kernkraft_opc::{Archive, Limits, Name, NodeId, XmlDoc};

use crate::ChartError;

/// More cells than a chart can show as points.
const MOST_CELLS: usize = 100_000;
/// More text than a chart's names and categories can show.
const MOST_TEXT: usize = 16 << 20;
/// The elements of `CT_Workbook` that follow `calcPr` (ECMA-376-1 18.2.27).
const AFTER_CALCULATION: [&str; 9] = [
    "oleSize",
    "customWorkbookViews",
    "pivotCaches",
    "smartTagPr",
    "smartTagTypes",
    "webPublishing",
    "fileRecoveryPr",
    "webPublishObjects",
    "extLst",
];
/// The last column and row a sheet has (18.3.1.73).
const LAST_COLUMN: u32 = 16_383;
const LAST_ROW: u32 = 1_048_575;

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
pub enum Cell {
    Number(f64),
    Text(String),
}

/// A cell to write: its column, row and value.
type Write<'a> = (u32, u32, Option<&'a Cell>);

/// Cells by row.
pub type Rows = Vec<Vec<Option<Cell>>>;

pub struct Workbook {
    archive: Archive,
    limits: Limits,
    /// Sheet names and their parts.
    sheets: Vec<(String, String)>,
    strings: Vec<String>,
}

fn find<'a>(doc: &'a XmlDoc, node: NodeId, name: &'a str) -> impl Iterator<Item = NodeId> + 'a {
    doc.children(node)
        .filter(move |&c| doc.name(c).local == name)
}

/// The text of every `t` under `node`.
fn words(doc: &XmlDoc, node: NodeId, out: &mut String) {
    for child in doc.children(node) {
        match doc.name(child).local {
            "t" => out.push_str(&doc.text(child)),
            // Phonetic guides are not part of the value.
            "rPh" => {}
            _ => words(doc, child, out),
        }
    }
}

/// A sheet's name as a formula writes it, without its quotes.
pub(crate) fn unquoted(sheet: &str) -> String {
    sheet
        .strip_prefix('\'')
        .and_then(|s| s.strip_suffix('\''))
        .map_or_else(|| sheet.to_owned(), |s| s.replace("''", "'"))
}

/// The letters of a column counted from 0.
pub(crate) fn column_name(column: u32) -> String {
    let mut n = column + 1;
    let mut out = Vec::new();
    while n > 0 {
        // Below 26.
        out.push(char::from(b'A' + ((n - 1) % 26) as u8));
        n = (n - 1) / 26;
    }
    out.iter().rev().collect()
}

fn plain(local: &str) -> Name<'_> {
    Name {
        namespace: None,
        prefix: "",
        local,
    }
}

/// A new element in the namespace and prefix of `near`.
fn like(doc: &mut XmlDoc, near: NodeId, local: &str) -> Result<NodeId, ChartError> {
    let name = doc.name(near);
    let namespace = name.namespace.map(str::to_owned);
    let prefix = name.prefix.to_owned();
    Ok(doc.create_element(Name {
        namespace: namespace.as_deref(),
        prefix: &prefix,
        local,
    })?)
}

/// Puts `value` in the cell at column `x` and row `y`, in its row's and the
/// sheet's order, keeping the cell's style.
fn write_cell(
    doc: &mut XmlDoc,
    data: NodeId,
    (x, y): (u32, u32),
    value: Option<&Cell>,
) -> Result<(), ChartError> {
    let rows = numbered_rows(doc, data);
    let row = match rows.iter().find(|r| r.1 == y) {
        Some(&(row, _)) => row,
        None => {
            let at = rows.iter().filter(|r| r.1 < y).count();
            let row = like(doc, data, "row")?;
            doc.set_attr(row, plain("r"), &(y + 1).to_string())?;
            doc.insert(data, at, row)?;
            row
        }
    };
    // A row's spans are only a hint, and may now be wrong.
    doc.remove_attr(row, None, "spans");
    let cells = numbered_cells(doc, row);
    let cell = match cells.iter().find(|c| c.1 == x) {
        Some(&(cell, _)) => cell,
        None => {
            let at = cells.iter().filter(|c| c.1 < x).count();
            let cell = like(doc, data, "c")?;
            doc.set_attr(cell, plain("r"), &format!("{}{}", column_name(x), y + 1))?;
            doc.insert(row, at, cell)?;
            cell
        }
    };
    // Removing the formula other cells share would leave them with none.
    if find(doc, cell, "f").any(|f| doc.attr(f, None, "ref").is_some()) {
        return Err(ChartError::Unsupported(
            "a cell that holds the formula of other cells",
        ));
    }
    for child in doc.children(cell).collect::<Vec<_>>() {
        doc.remove(child)?;
    }
    doc.remove_attr(cell, None, "t");
    match value {
        None => {}
        Some(Cell::Number(number)) => {
            let v = like(doc, cell, "v")?;
            doc.insert(cell, 0, v)?;
            doc.set_text(v, &number.to_string())?;
        }
        // Held in the cell, so that the shared strings stay as they are.
        Some(Cell::Text(text)) => {
            doc.set_attr(cell, plain("t"), "inlineStr")?;
            let is = like(doc, cell, "is")?;
            doc.insert(cell, 0, is)?;
            let t = like(doc, cell, "t")?;
            doc.insert(is, 0, t)?;
            doc.set_text(t, text)?;
        }
    }
    Ok(())
}

/// The rows of a sheet with their index from 0. A row that does not say
/// its number (`r` is optional, 18.3.1.73) follows the one before it.
fn numbered_rows(doc: &XmlDoc, data: NodeId) -> Vec<(NodeId, u32)> {
    let mut next = 0u32;
    find(doc, data, "row")
        .map(|row| {
            let said = doc.attr(row, None, "r").and_then(|r| r.parse::<u32>().ok());
            let at = said.and_then(|r| r.checked_sub(1)).unwrap_or(next);
            next = at.saturating_add(1);
            (row, at)
        })
        .collect()
}

/// The cells of a row with their column from 0, placed as [`numbered_rows`]
/// places rows (18.3.1.4).
fn numbered_cells(doc: &XmlDoc, row: NodeId) -> Vec<(NodeId, u32)> {
    let mut next = 0u32;
    find(doc, row, "c")
        .map(|cell| {
            let said = doc.attr(cell, None, "r").and_then(cell_name);
            let at = said.map_or(next, |name| name.0);
            next = at.saturating_add(1);
            (cell, at)
        })
        .collect()
}

/// A cell name such as `$B$12` as its column and row, from 0.
pub(crate) fn cell_name(name: &str) -> Option<(u32, u32)> {
    let name = name.replace('$', "");
    let digits = name.find(|c: char| c.is_ascii_digit())?;
    let (letters, row) = name.split_at(digits);
    let mut column: u32 = 0;
    for c in letters.chars() {
        let value = c.to_ascii_uppercase() as u32;
        if !('A' as u32..='Z' as u32).contains(&value) {
            return None;
        }
        column = column
            .checked_mul(26)?
            .checked_add(value - 'A' as u32 + 1)?;
    }
    Some((
        column.checked_sub(1)?,
        row.parse::<u32>().ok()?.checked_sub(1)?,
    ))
}

impl Workbook {
    pub fn from_bytes(bytes: Vec<u8>, limits: &Limits) -> Result<Workbook, ChartError> {
        let archive = Archive::from_bytes(bytes, limits)?;
        let mut book = Workbook {
            archive,
            limits: *limits,
            sheets: Vec::new(),
            strings: Vec::new(),
        };
        let main = book.part("xl/workbook.xml")?;
        let rels = book.part("xl/_rels/workbook.xml.rels")?;
        let targets: Vec<(String, String)> = find(&rels, rels.root(), "Relationship")
            .filter_map(|r| {
                let id = rels.attr(r, None, "Id")?;
                let target = rels.attr(r, None, "Target")?;
                let path = match target.strip_prefix('/') {
                    Some(whole) => whole.to_owned(),
                    None => format!("xl/{target}"),
                };
                Some((id.to_owned(), path))
            })
            .collect();
        for list in find(&main, main.root(), "sheets") {
            for sheet in find(&main, list, "sheet") {
                let name = main.attr(sheet, None, "name");
                let id = [
                    "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
                    "http://purl.oclc.org/ooxml/officeDocument/relationships",
                ]
                .iter()
                .find_map(|ns| main.attr(sheet, Some(ns), "id"));
                let part = id.and_then(|id| targets.iter().find(|t| t.0 == id));
                if let (Some(name), Some(part)) = (name, part) {
                    book.sheets.push((name.to_owned(), part.1.clone()));
                }
            }
        }
        if let Ok(shared) = book.part("xl/sharedStrings.xml") {
            book.strings = find(&shared, shared.root(), "si")
                .map(|si| {
                    let mut text = String::new();
                    words(&shared, si, &mut text);
                    text
                })
                .collect();
        }
        Ok(book)
    }

    fn part(&self, name: &str) -> Result<XmlDoc, ChartError> {
        let bytes: Arc<[u8]> = Arc::from(self.archive.read(name)?.into_owned());
        Ok(XmlDoc::parse(bytes, &self.limits)?)
    }

    /// The cells a formula names, as its columns from the left.
    pub fn columns(&self, formula: &str) -> Option<Vec<Vec<Option<Cell>>>> {
        let (_, range) = formula.trim().rsplit_once('!')?;
        let (first, last) = range.split_once(':').unwrap_or((range, range));
        let width = cell_name(first)?.0.abs_diff(cell_name(last)?.0) as usize + 1;
        let cells = self.range(formula)?;
        Some(
            (0..width)
                .map(|x| cells.iter().skip(x).step_by(width).cloned().collect())
                .collect(),
        )
    }

    /// The cells a formula such as `Sheet1!$B$2:$B$5` names, in rows and then
    /// columns. `None` where it names no range of a sheet here.
    pub fn range(&self, formula: &str) -> Option<Vec<Option<Cell>>> {
        let (sheet, range) = formula.trim().rsplit_once('!')?;
        let sheet = unquoted(sheet);
        let (first, last) = range.split_once(':').unwrap_or((range, range));
        let (first, last) = (cell_name(first)?, cell_name(last)?);
        let columns = first.0.min(last.0)..=first.0.max(last.0);
        let rows = first.1.min(last.1)..=first.1.max(last.1);
        let width = (columns.end() - columns.start()) as usize + 1;
        let height = (rows.end() - rows.start()) as usize + 1;
        let count = width.checked_mul(height).filter(|&n| n <= MOST_CELLS)?;
        let part = &self.sheets.iter().find(|s| s.0 == sheet)?.1;
        let doc = self.part(part).ok()?;
        let mut out = vec![None; count];
        // One shared string may stand in every cell, each a copy of it.
        let mut text = 0usize;
        for data in find(&doc, doc.root(), "sheetData") {
            for (row, y) in numbered_rows(&doc, data) {
                for (cell, x) in numbered_cells(&doc, row) {
                    if columns.contains(&x) && rows.contains(&y) {
                        let at =
                            (y - rows.start()) as usize * width + (x - columns.start()) as usize;
                        out[at] = self.value(&doc, cell);
                        if let Some(Cell::Text(value)) = &out[at] {
                            text = text.saturating_add(value.len());
                            if text > MOST_TEXT {
                                return None;
                            }
                        }
                    }
                }
            }
        }
        Some(out)
    }

    /// Whether the range `formula` names holds any of the cells `written`.
    pub(crate) fn covers(&self, formula: &str, written: &[(String, Option<Cell>)]) -> bool {
        let Some((sheet, range)) = formula.trim().rsplit_once('!') else {
            return false;
        };
        let sheet = unquoted(sheet);
        let (first, last) = range.split_once(':').unwrap_or((range, range));
        let (Some(first), Some(last)) = (cell_name(first), cell_name(last)) else {
            return false;
        };
        written.iter().any(|(reference, _)| {
            let (on, name) = match reference.rsplit_once('!') {
                Some((on, name)) => (unquoted(on), name),
                None => (
                    self.first_sheet().unwrap_or_default().to_owned(),
                    reference.as_str(),
                ),
            };
            on == sheet
                && cell_name(name).is_some_and(|(x, y)| {
                    (first.0.min(last.0)..=first.0.max(last.0)).contains(&x)
                        && (first.1.min(last.1)..=first.1.max(last.1)).contains(&y)
                })
        })
    }

    /// The first sheet's name.
    pub fn first_sheet(&self) -> Option<&str> {
        self.sheets.first().map(|s| s.0.as_str())
    }

    /// The first sheet's name and its cells from A1 to the last one held,
    /// by row.
    pub fn used(&self) -> Result<(String, Rows), ChartError> {
        let (name, part) = self
            .sheets
            .first()
            .ok_or_else(|| ChartError::NoCell("a workbook with no sheet".to_owned()))?;
        let doc = self.part(part)?;
        let mut last = None;
        for data in find(&doc, doc.root(), "sheetData") {
            for row in find(&doc, data, "row") {
                for cell in find(&doc, row, "c") {
                    let at = doc.attr(cell, None, "r").and_then(cell_name);
                    if let (Some((x, y)), Some(_)) = (at, self.value(&doc, cell)) {
                        let (w, h) = last.unwrap_or((0, 0));
                        last = Some((x.max(w), y.max(h)));
                    }
                }
            }
        }
        let Some((x, y)) = last else {
            return Ok((name.clone(), Vec::new()));
        };
        let too_many = || ChartError::Unsupported("that many cells");
        let range = format!("{name}!A1:{}{}", column_name(x), y + 1);
        let cells = self.range(&range).ok_or_else(too_many)?;
        let rows = cells.chunks(x as usize + 1).map(<[_]>::to_vec).collect();
        Ok((name.clone(), rows))
    }

    /// The workbook as it now is.
    pub fn to_bytes(&self) -> Result<Vec<u8>, ChartError> {
        Ok(self.archive.to_bytes(None)?)
    }

    /// Writes `cells`, each a reference such as `Sheet1!B2` (the first
    /// sheet's where it names none) and its value or nothing, keeps all else,
    /// and marks the formulas to be worked out again when a spreadsheet
    /// opens it.
    pub fn write(&mut self, cells: &[(String, Option<Cell>)]) -> Result<(), ChartError> {
        let mut by_part: Vec<(String, Vec<Write<'_>>)> = Vec::new();
        for (reference, value) in cells {
            let (sheet, name) = match reference.rsplit_once('!') {
                Some((sheet, name)) => (Some(unquoted(sheet)), name),
                None => (None, reference.as_str()),
            };
            let found = match &sheet {
                Some(sheet) => self.sheets.iter().find(|s| &s.0 == sheet),
                None => self.sheets.first(),
            };
            let (Some(found), Some((x, y))) = (found, cell_name(name)) else {
                return Err(ChartError::NoCell(reference.clone()));
            };
            if x > LAST_COLUMN || y > LAST_ROW {
                return Err(ChartError::NoCell(reference.clone()));
            }
            let part = found.1.clone();
            let entry = (x, y, value.as_ref());
            match by_part.iter_mut().find(|p| p.0 == part) {
                Some(group) => group.1.push(entry),
                None => by_part.push((part, vec![entry])),
            }
        }
        if by_part.is_empty() {
            return Ok(());
        }
        for (part, cells) in by_part {
            let mut doc = self.part(&part)?;
            let data = find(&doc, doc.root(), "sheetData")
                .next()
                .ok_or_else(|| ChartError::NoCell(part.clone()))?;
            for (x, y, value) in cells {
                write_cell(&mut doc, data, (x, y), value)?;
            }
            self.archive.set(&part, doc.to_bytes());
        }
        self.recalculate()
    }

    fn recalculate(&mut self) -> Result<(), ChartError> {
        let mut doc = self.part("xl/workbook.xml")?;
        let root = doc.root();
        let found = find(&doc, root, "calcPr").next();
        let node = match found {
            Some(node) => node,
            None => {
                let at = doc
                    .children(root)
                    .position(|c| AFTER_CALCULATION.contains(&doc.name(c).local))
                    .unwrap_or_else(|| doc.children(root).count());
                let node = like(&mut doc, root, "calcPr")?;
                doc.insert(root, at, node)?;
                node
            }
        };
        doc.set_attr(node, plain("fullCalcOnLoad"), "1")?;
        self.archive.set("xl/workbook.xml", doc.to_bytes());
        Ok(())
    }

    fn value(&self, doc: &XmlDoc, cell: NodeId) -> Option<Cell> {
        let kind = doc.attr(cell, None, "t").unwrap_or("n");
        if kind == "inlineStr" {
            let mut text = String::new();
            words(doc, cell, &mut text);
            return Some(Cell::Text(text));
        }
        let value = doc.text(find(doc, cell, "v").next()?);
        match kind {
            "s" => Some(Cell::Text(
                self.strings.get(value.parse::<usize>().ok()?)?.clone(),
            )),
            "str" | "d" => Some(Cell::Text(value)),
            "e" => None,
            _ => value.parse::<f64>().ok().map(Cell::Number),
        }
    }
}
