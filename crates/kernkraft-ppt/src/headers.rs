// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Which of the date, slide number, header and footer a slide shows (MS-PPT
//! section 2.4.15).

use crate::record::{kind, Record};
use crate::PptError;

/// The instances of the strings (sections 2.4.15.3 to 2.4.15.5).
const USER_DATE: u16 = 0;
const HEADER: u16 = 1;
const FOOTER: u16 = 2;

/// `HeadersFootersAtom` flags (section 2.4.15.2).
const HAS_DATE: u16 = 1 << 0;
const HAS_TODAY: u16 = 1 << 1;
const HAS_USER_DATE: u16 = 1 << 2;
const HAS_NUMBER: u16 = 1 << 3;
const HAS_HEADER: u16 = 1 << 4;
const HAS_FOOTER: u16 = 1 << 5;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct HeadersFooters {
    /// Today's date in this format, the atom's `formatId`.
    pub today: Option<u8>,
    /// A date written by the user.
    pub date: Option<String>,
    pub number: bool,
    pub footer: Option<String>,
    /// The header, shown on notes pages and handouts only.
    pub header: Option<String>,
}

impl HeadersFooters {
    pub fn read(container: &Record) -> Result<HeadersFooters, PptError> {
        let mut flags = 0;
        let mut format = 0;
        let mut user_date = String::new();
        let mut footer = String::new();
        let mut header = String::new();
        for record in container.children() {
            let record = record?;
            match record.kind {
                kind::HEADERS_FOOTERS_ATOM => {
                    format = record.u16(0)?;
                    flags = record.u16(2)?;
                }
                kind::CSTRING => match record.instance {
                    USER_DATE => user_date = string(&record),
                    FOOTER => footer = string(&record),
                    HEADER => header = string(&record),
                    _ => {}
                },
                _ => {}
            }
        }
        let has = |bit| flags & bit != 0;
        Ok(HeadersFooters {
            today: (has(HAS_DATE) && has(HAS_TODAY))
                .then(|| u8::try_from(format).unwrap_or_default()),
            date: (has(HAS_DATE) && has(HAS_USER_DATE)).then_some(user_date),
            number: has(HAS_NUMBER),
            footer: has(HAS_FOOTER).then_some(footer),
            header: has(HAS_HEADER).then_some(header),
        })
    }
}

/// The UTF-16 text of a `CString` atom.
pub(crate) fn string(record: &Record) -> String {
    let units: Vec<u16> = record
        .data
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .collect();
    String::from_utf16_lossy(&units)
}
