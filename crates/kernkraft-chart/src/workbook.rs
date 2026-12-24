// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The cells of a chart's embedded workbook (ECMA-376 Part 1, clause 18),
//! read where the chart keeps no copy of its own.

use std::sync::Arc;

use kernkraft_opc::{Archive, Limits, NodeId, XmlDoc};

use crate::ChartError;

/// More cells than a chart can show as points.
const MOST_CELLS: usize = 100_000;

#[derive(Debug, Clone, PartialEq)]
pub enum Cell {
    Number(f64),
    Text(String),
}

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

/// A cell name such as `$B$12` as its column and row, from 0.
fn cell_name(name: &str) -> Option<(u32, u32)> {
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
        let sheet = sheet
            .strip_prefix('\'')
            .and_then(|s| s.strip_suffix('\''))
            .map_or_else(|| sheet.to_owned(), |s| s.replace("''", "'"));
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
        for data in find(&doc, doc.root(), "sheetData") {
            for row in find(&doc, data, "row") {
                for cell in find(&doc, row, "c") {
                    let Some((x, y)) = doc.attr(cell, None, "r").and_then(cell_name) else {
                        continue;
                    };
                    if columns.contains(&x) && rows.contains(&y) {
                        let at =
                            (y - rows.start()) as usize * width + (x - columns.start()) as usize;
                        out[at] = self.value(&doc, cell);
                    }
                }
            }
        }
        Some(out)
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
