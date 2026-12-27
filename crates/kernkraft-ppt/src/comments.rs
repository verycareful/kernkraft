// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The comments of a slide, which PowerPoint 2002 and later keep in the
//! `___PPT10` tag (MS-PPT sections 2.5.24 to 2.5.29), and what the document
//! keeps of each author (section 2.4.19).

use std::collections::BTreeMap;

use crate::headers::string;
use crate::record::{kind, Record};
use crate::tags::{self, PP10};
use crate::PptError;

/// The instances of a comment's strings (sections 2.5.26 to 2.5.28).
const AUTHOR: u16 = 0;
const TEXT: u16 = 1;
const INITIALS: u16 = 2;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Comment {
    pub author: String,
    pub initials: String,
    pub text: String,
    /// The comment's number among its author's.
    pub index: i32,
    /// When it was made, as `xsd:dateTime`, where the file holds a date.
    pub created: Option<String>,
    /// Where its mark stands on the slide, in master units.
    pub anchor: (i32, i32),
}

impl Comment {
    /// A Comment10Container.
    pub fn read(container: &Record) -> Result<Comment, PptError> {
        let mut out = Comment::default();
        for record in container.children() {
            let record = record?;
            match record.kind {
                kind::CSTRING => match record.instance {
                    AUTHOR => out.author = string(&record),
                    TEXT => out.text = string(&record).replace("\r\n", "\n").replace('\r', "\n"),
                    INITIALS => out.initials = string(&record),
                    _ => {}
                },
                // Comment10Atom: the index, a date and time, and a point.
                kind::COMMENT10_ATOM => {
                    out.index = record.i32(0)?;
                    out.created = date_time(&record, 4)?;
                    out.anchor = (record.i32(20)?, record.i32(24)?);
                }
                _ => {}
            }
        }
        Ok(out)
    }
}

/// The `SYSTEMTIME` at `at` (section 2.12.4), none where a field of it is out
/// of range.
fn date_time(record: &Record, at: usize) -> Result<Option<String>, PptError> {
    let mut fields = [0u16; 8];
    for (n, field) in fields.iter_mut().enumerate() {
        *field = record.u16(at + 2 * n)?;
    }
    let [year, month, _, day, hour, minute, second, milliseconds] = fields;
    let real = (1..=9999).contains(&year)
        && (1..=12).contains(&month)
        && (1..=31).contains(&day)
        && hour < 24
        && minute < 60
        && second < 60
        && milliseconds < 1000;
    Ok(real.then(|| {
        format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{milliseconds:03}")
    }))
}

/// What the document keeps of an author.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct AuthorIndex {
    /// Which of the application's colours marks the author's comments.
    pub colour: i32,
    /// No comment of the author's has a greater number.
    pub seed: i32,
}

/// The CommentIndex10Containers of a DocInfoListContainer, by author name.
pub(crate) fn authors(list: &Record) -> Result<BTreeMap<String, AuthorIndex>, PptError> {
    let mut out = BTreeMap::new();
    for record in tags::records(list, PP10)? {
        let record = record?;
        if record.kind != kind::COMMENT_INDEX10 {
            continue;
        }
        let mut name = String::new();
        let mut index = AuthorIndex::default();
        for held in record.children() {
            let held = held?;
            match held.kind {
                kind::CSTRING => name = string(&held),
                kind::COMMENT_INDEX10_ATOM => {
                    index = AuthorIndex {
                        colour: held.i32(0)?,
                        seed: held.i32(4)?,
                    };
                }
                _ => {}
            }
        }
        out.insert(name, index);
    }
    Ok(out)
}
