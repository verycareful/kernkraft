// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The placeholders of the binary format (MS-PPT section 2.13.21) as
//! PresentationML's (ECMA-376 Part 1, 19.3.1.36).

use crate::text::text_type;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PlaceholderKind {
    /// `ST_PlaceholderType`, `obj` where empty.
    pub name: &'static str,
    /// The index where the type has one of its own.
    pub index: Option<u32>,
    /// Whether each on a page takes the next index, so that two bodies are
    /// told apart.
    pub counted: bool,
    pub vertical: bool,
}

/// The indexes PowerPoint gives the places of a notes master.
const NOTES_DATE_INDEX: u32 = 1;
const NOTES_IMAGE_INDEX: u32 = 2;
const NOTES_BODY_INDEX: u32 = 3;
const NOTES_FOOTER_INDEX: u32 = 4;
const NOTES_NUMBER_INDEX: u32 = 5;
/// The index of a notes page's body.
const PAGE_BODY_INDEX: u32 = 1;

impl PlaceholderKind {
    const fn new(name: &'static str, index: Option<u32>, counted: bool) -> PlaceholderKind {
        PlaceholderKind {
            name,
            index,
            counted,
            vertical: false,
        }
    }

    pub fn element(&self, index: u32) -> String {
        let kind = if self.name.is_empty() {
            String::new()
        } else {
            format!(" type=\"{}\"", self.name)
        };
        let orient = if self.vertical {
            " orient=\"vert\""
        } else {
            ""
        };
        let index = if index == 0 {
            String::new()
        } else {
            format!(" idx=\"{index}\"")
        };
        format!("<p:ph{kind}{orient}{index}/>")
    }

    /// Whether the placeholder's inherited style is that of a text type,
    /// given the layout's own style where the type is not the family's.
    pub fn gives(&self, kind: u32) -> bool {
        match self.name {
            "title" | "ctrTitle" => {
                matches!(kind, text_type::TITLE | text_type::CENTER_TITLE)
            }
            "dt" | "ftr" | "sldNum" | "hdr" => kind == text_type::OTHER,
            _ => matches!(
                kind,
                text_type::BODY
                    | text_type::CENTER_BODY
                    | text_type::HALF_BODY
                    | text_type::QUARTER_BODY
            ),
        }
    }
}

/// The placeholder a `PlaceholderEnum` value names, `None` for those of notes
/// and headers.
pub(crate) fn kind(placement: u8) -> Option<PlaceholderKind> {
    let body = PlaceholderKind::new("body", None, true);
    let object = |name| PlaceholderKind::new(name, None, true);
    let vertical = |mut p: PlaceholderKind| {
        p.vertical = true;
        p
    };
    let title = PlaceholderKind::new("title", Some(0), false);
    Some(match placement {
        1 | 13 => title,
        2 | 14 => body,
        3 | 15 => PlaceholderKind::new("ctrTitle", Some(0), false),
        4 | 16 => PlaceholderKind::new("subTitle", None, true),
        7 => PlaceholderKind::new("dt", Some(DATE_INDEX), false),
        8 => PlaceholderKind::new("sldNum", Some(NUMBER_INDEX), false),
        9 => PlaceholderKind::new("ftr", Some(FOOTER_INDEX), false),
        17 => vertical(title),
        18 => vertical(body),
        19 => object(""),
        20 => object("chart"),
        21 => object("tbl"),
        22 => object("clipArt"),
        23 => object("dgm"),
        24 => object("media"),
        25 => vertical(object("")),
        26 => object("pic"),
        _ => return None,
    })
}

/// The placeholder of a notes page or the notes master that a
/// `PlaceholderEnum` value names.
pub(crate) fn notes_kind(placement: u8) -> Option<PlaceholderKind> {
    let fixed = |name, index| PlaceholderKind::new(name, Some(index), false);
    Some(match placement {
        5 => fixed("sldImg", NOTES_IMAGE_INDEX),
        6 => fixed("body", NOTES_BODY_INDEX),
        7 => fixed("dt", NOTES_DATE_INDEX),
        8 => fixed("sldNum", NOTES_NUMBER_INDEX),
        9 => fixed("ftr", NOTES_FOOTER_INDEX),
        10 => fixed("hdr", 0),
        11 => fixed("sldImg", 0),
        12 => fixed("body", PAGE_BODY_INDEX),
        _ => return None,
    })
}

/// The indexes PowerPoint gives the date, footer and number.
pub(crate) const DATE_INDEX: u32 = 10;
pub(crate) const FOOTER_INDEX: u32 = 11;
pub(crate) const NUMBER_INDEX: u32 = 12;
