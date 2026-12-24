// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Blank pages: a new document of them, and blank pages put into any
//! document (ISO 32000-1:2008, 7.7.3, Tables 29 and 30).
//!
//! A new page is hung from the node its neighbour is in, and the `Count` of
//! every node above it grows. It states its own boxes, rotation and
//! resources, so that nothing above it changes how it looks.

use std::collections::HashMap;
use std::fmt::Write as _;

use super::labels;
use super::rewrite::{direct, integer, name_object, reference, reference_object, Rewriter};
use crate::doc::{Document, OpenOptions};
use crate::syntax::{Dictionary, Name, Object, ObjectId, Real, Value};
use crate::PdfError;

const PAGES_KEY: &[u8] = b"Pages";
const KIDS_KEY: &[u8] = b"Kids";
const COUNT_KEY: &[u8] = b"Count";
const USER_UNIT_KEY: &[u8] = b"UserUnit";

/// The least and most a side of a page is, in units of default user space
/// (ISO 32000-1:2008, Annex C.2).
const SIDE: (f64, f64) = (3.0, 14_400.0);
/// The most pages one call makes: far past any form or notebook, and a
/// bound on what a mistaken or hostile request can make the process hold.
const MOST: u32 = 10_000;

/// The width and height of a page, in points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageSize {
    width: f64,
    height: f64,
}

impl PageSize {
    /// ISO 216 A4, 210 by 297 mm, in points to three decimals.
    pub const A4: PageSize = PageSize {
        width: 595.276,
        height: 841.89,
    };
    /// US Letter, 8.5 by 11 inches.
    pub const LETTER: PageSize = PageSize {
        width: 612.0,
        height: 792.0,
    };

    pub fn new(width: f64, height: f64) -> Result<PageSize, PdfError> {
        let fits = |side: f64| side >= SIDE.0 && side <= SIDE.1;
        match fits(width) && fits(height) {
            true => Ok(PageSize { width, height }),
            false => Err(PdfError::Invalid(format!(
                "a page of {width} by {height} points"
            ))),
        }
    }

    pub fn width(self) -> f64 {
        self.width
    }

    pub fn height(self) -> f64 {
        self.height
    }
}

fn count_of(count: u32) -> Result<(), PdfError> {
    match (1..=MOST).contains(&count) {
        true => Ok(()),
        false => Err(PdfError::Invalid(format!("{count} new pages"))),
    }
}

/// A document of `count` blank pages of `size`, held in memory until it is
/// saved, opened with `options` as a file of the application's is.
pub fn new_document(
    size: PageSize,
    count: u32,
    options: &OpenOptions,
) -> Result<Document, PdfError> {
    count_of(count)?;
    // The catalog is object 1, the tree 2 and the pages follow.
    const FIRST_PAGE: u32 = 3;
    let kids: String = (FIRST_PAGE..FIRST_PAGE + count)
        .map(|n| format!("{n} 0 R "))
        .collect();
    let page = format!(
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] /Resources << >> >>",
        size.width, size.height
    );
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        format!("<< /Type /Pages /Kids [{kids}] /Count {count} >>"),
    ];
    objects.extend((0..count).map(|_| page.clone()));

    // The header's comment of bytes past 127 marks the file as binary
    // (7.5.2).
    let mut bytes = b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut table = format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
    for (number, object) in (1..).zip(&objects) {
        // Writing to a String cannot fail.
        let _ = writeln!(table, "{:010} 00000 n ", bytes.len());
        bytes.extend_from_slice(format!("{number} 0 obj\n{object}\nendobj\n").as_bytes());
    }
    let start = bytes.len();
    bytes.extend_from_slice(table.as_bytes());
    bytes.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    Document::from_bytes(bytes, options, "")
}

/// `document` with `count` blank pages, the first of them page `at`. With no
/// `size`, each takes the size the page before it shows, or the first page's
/// where they stand before it.
pub fn insert_blank_pages(
    document: &Document,
    at: u32,
    count: u32,
    size: Option<PageSize>,
) -> Result<Document, PdfError> {
    let pages = document.page_count()?;
    count_of(count)?;
    if at == 0 || at > pages.saturating_add(1) {
        return Err(PdfError::PageOutOfRange {
            page: at,
            count: pages,
        });
    }
    let list = document.page_list()?;
    let catalog = document.catalog()?.id;
    let root = document
        .catalog()?
        .dictionary()
        .and_then(|catalog| catalog.get(PAGES_KEY))
        .and_then(reference)
        .ok_or(PdfError::InvalidEntry {
            object: Some(catalog),
            key: "Pages",
        })?;
    let mut rewriter = Rewriter::new(document);

    // The node each node and page hangs from, as the tree's walk finds it.
    let mut parents: HashMap<ObjectId, ObjectId> = HashMap::new();
    for &node in &list.nodes {
        for kid in kids_of(document, &rewriter, node)? {
            if let Some(kid) = reference(&kid) {
                parents.insert(kid, node);
            }
        }
    }

    // The page the new ones go beside, and whether after it.
    let after = at > 1;
    let neighbour = match pages {
        0 => None,
        _ => Some(document.page_id(if after { at - 1 } else { 1 })?),
    };
    let parent = match neighbour {
        Some(page) => *parents
            .get(&page)
            .ok_or(PdfError::PageTree { object: page })?,
        None => root,
    };

    let mut dictionary = Dictionary::new();
    dictionary.insert(Name::new(&b"Type"[..]), name_object(b"Page"));
    dictionary.insert(Name::new(&b"Parent"[..]), reference_object(parent));
    let (size, unit) = match (size, pages) {
        (Some(size), _) => (size, None),
        (None, 0) => return Err(PdfError::Invalid("no page to take a size from".to_owned())),
        (None, _) => {
            let number = if after { at - 1 } else { 1 };
            let view = document.page_geometry(number)?;
            let unit = document
                .page(number)?
                .dictionary
                .get(USER_UNIT_KEY)
                .cloned();
            (PageSize::new(view.width, view.height)?, unit)
        }
    };
    let media = [0.0, 0.0, size.width, size.height]
        .into_iter()
        .map(number_object)
        .collect::<Result<Vec<_>, _>>()?;
    for key in [&b"MediaBox"[..], b"CropBox"] {
        dictionary.insert(Name::new(key), direct(Value::Array(media.clone())));
    }
    dictionary.insert(Name::new(&b"Rotate"[..]), integer(0));
    dictionary.insert(
        Name::new(&b"Resources"[..]),
        direct(Value::Dictionary(Dictionary::new())),
    );
    if let Some(unit) = unit {
        dictionary.insert(Name::new(USER_UNIT_KEY), unit);
    }

    let new = (0..count)
        .map(|_| rewriter.add(direct(Value::Dictionary(dictionary.clone()))))
        .collect::<Result<Vec<_>, _>>()?;
    let mut kids = kids_of(document, &rewriter, parent)?;
    let place = match neighbour {
        Some(page) => {
            let found = kids
                .iter()
                .position(|kid| reference(kid) == Some(page))
                .ok_or(PdfError::PageTree { object: page })?;
            found + usize::from(after)
        }
        None => kids.len(),
    };
    kids.splice(place..place, new.iter().map(|&id| reference_object(id)));
    rewriter.edit(parent, |_, node| {
        node.insert(Name::new(KIDS_KEY), direct(Value::Array(kids)));
        Ok(())
    })?;

    let mut node = Some(parent);
    while let Some(id) = node {
        let held = match rewriter.read_dictionary(id)? {
            Some(dictionary) => match dictionary.get(COUNT_KEY) {
                Some(value) => match document.resolve(value)?.value() {
                    Value::Integer(held) => *held,
                    _ => 0,
                },
                None => 0,
            },
            None => return Err(PdfError::PageTree { object: id }),
        };
        rewriter.edit(id, |_, node| {
            node.insert(
                Name::new(COUNT_KEY),
                integer(held.saturating_add(i64::from(count))),
            );
            Ok(())
        })?;
        node = parents.get(&id).copied();
    }

    if pages > 0 && labels::has_labels(&rewriter, catalog)? {
        let mut order: Vec<Option<u32>> = (1..=pages).map(Some).collect();
        let before = usize::try_from(at - 1).unwrap_or(usize::MAX);
        let new = (0..count).map(|_| None);
        order.splice(before..before, new);
        labels::remap(&mut rewriter, catalog, &order)?;
    }
    document.apply(rewriter.finish())
}

/// The kids of a node of the page tree, the array itself or the one it
/// refers to.
fn kids_of(
    document: &Document,
    rewriter: &Rewriter<'_>,
    node: ObjectId,
) -> Result<Vec<Object>, PdfError> {
    let dictionary = rewriter
        .read_dictionary(node)?
        .ok_or(PdfError::PageTree { object: node })?;
    let kids = document.get(&dictionary, KIDS_KEY)?;
    Ok(kids.array().unwrap_or_default().to_vec())
}

fn number_object(value: f64) -> Result<Object, PdfError> {
    match value.fract() == 0.0 {
        // A side is at most `SIDE.1`, so it fits.
        true => Ok(integer(value as i64)),
        false => Real::new(value)
            .map(|real| direct(Value::Real(real)))
            .ok_or_else(|| PdfError::Invalid(format!("the number {value}"))),
    }
}
