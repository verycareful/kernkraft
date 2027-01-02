// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The records both streams of a presentation are made of: an eight-byte
//! header, then an atom's data or a container's records (MS-PPT section
//! 2.3.1; the drawing records of MS-ODRAW section 2.2.1 are alike).

use crate::PptError;

/// The header's length (MS-PPT section 2.3.1).
pub(crate) const HEADER_LEN: usize = 8;

/// `recVer` of a container.
const CONTAINER: u8 = 0xF;

/// What a record's header says of it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Header {
    pub ver: u8,
    pub instance: u16,
    pub kind: u16,
    /// The length of what follows.
    pub length: u32,
}

impl Header {
    pub fn read(bytes: [u8; HEADER_LEN]) -> Header {
        let first = u16::from_le_bytes([bytes[0], bytes[1]]);
        Header {
            ver: (first & 0xF) as u8,
            instance: first >> 4,
            kind: u16::from_le_bytes([bytes[2], bytes[3]]),
            length: u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Record<'a> {
    pub ver: u8,
    pub instance: u16,
    pub kind: u16,
    pub data: &'a [u8],
}

impl<'a> Record<'a> {
    /// The record at `offset`, whose data must lie within `stream`.
    pub fn at(stream: &'a [u8], offset: usize) -> Result<Record<'a>, PptError> {
        let header = stream
            .get(offset..)
            .and_then(<[u8]>::first_chunk)
            .map(|bytes| Header::read(*bytes))
            .ok_or(PptError::Malformed("a record lies outside its stream"))?;
        let start = offset + HEADER_LEN;
        let data = usize::try_from(header.length)
            .ok()
            .and_then(|n| start.checked_add(n))
            .and_then(|end| stream.get(start..end))
            .ok_or(PptError::Malformed("a record runs past its stream"))?;
        Ok(Record {
            ver: header.ver,
            instance: header.instance,
            kind: header.kind,
            data,
        })
    }

    pub fn is_container(&self) -> bool {
        self.ver == CONTAINER
    }

    /// The records inside a container. A record that does not fit ends the
    /// list with its error.
    pub fn children(&self) -> Records<'a> {
        Records::of(if self.is_container() { self.data } else { &[] })
    }

    /// The first child of a kind; a damaged record before it is an error.
    pub fn child(&self, kind: u16) -> Result<Option<Record<'a>>, PptError> {
        for record in self.children() {
            let record = record?;
            if record.kind == kind {
                return Ok(Some(record));
            }
        }
        Ok(None)
    }

    /// A fixed-size atom's bytes from `at`.
    pub fn bytes<const N: usize>(&self, at: usize) -> Result<[u8; N], PptError> {
        self.data
            .get(at..)
            .and_then(|rest| rest.get(..N))
            .and_then(|b| b.try_into().ok())
            .ok_or(PptError::Malformed("a record is too short for its fields"))
    }

    pub fn u16(&self, at: usize) -> Result<u16, PptError> {
        self.bytes(at).map(u16::from_le_bytes)
    }

    pub fn u32(&self, at: usize) -> Result<u32, PptError> {
        self.bytes(at).map(u32::from_le_bytes)
    }

    pub fn i32(&self, at: usize) -> Result<i32, PptError> {
        self.bytes(at).map(i32::from_le_bytes)
    }
}

/// The records laid end to end in some bytes.
pub(crate) struct Records<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Records<'a> {
    /// The records lying one after another in `data`.
    pub fn of(data: &'a [u8]) -> Records<'a> {
        Records { data, at: 0 }
    }
}

impl<'a> Iterator for Records<'a> {
    type Item = Result<Record<'a>, PptError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.at >= self.data.len() {
            return None;
        }
        match Record::at(self.data, self.at) {
            Ok(record) => {
                self.at += HEADER_LEN + record.data.len();
                Some(Ok(record))
            }
            Err(error) => {
                self.at = self.data.len();
                Some(Err(error))
            }
        }
    }
}

/// A sequential reader of an atom's fields, for the structures whose fields
/// are present or not as a mask says.
pub(crate) struct Fields<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Fields<'a> {
    pub fn new(data: &'a [u8]) -> Fields<'a> {
        Fields { data, at: 0 }
    }

    pub fn is_empty(&self) -> bool {
        self.at >= self.data.len()
    }

    /// What has not been read.
    pub fn rest(&self) -> &'a [u8] {
        self.data.get(self.at..).unwrap_or_default()
    }

    pub fn take(&mut self, n: usize) -> Result<&'a [u8], PptError> {
        let out = self
            .data
            .get(self.at..)
            .and_then(|rest| rest.get(..n))
            .ok_or(PptError::Malformed("a record is too short for its fields"))?;
        self.at += n;
        Ok(out)
    }

    pub fn u16(&mut self) -> Result<u16, PptError> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    pub fn i16(&mut self) -> Result<i16, PptError> {
        self.u16().map(|v| i16::from_le_bytes(v.to_le_bytes()))
    }

    pub fn u32(&mut self) -> Result<u32, PptError> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
}

/// The record kinds read (MS-PPT section 2.13.24).
pub(crate) mod kind {
    pub const DOCUMENT: u16 = 0x03E8;
    pub const DOCUMENT_ATOM: u16 = 0x03E9;
    pub const SLIDE: u16 = 0x03EE;
    pub const SLIDE_ATOM: u16 = 0x03EF;
    pub const NOTES: u16 = 0x03F0;
    pub const NOTES_ATOM: u16 = 0x03F1;
    pub const ENVIRONMENT: u16 = 0x03F2;
    pub const SLIDE_PERSIST_ATOM: u16 = 0x03F3;
    pub const MAIN_MASTER: u16 = 0x03F8;
    pub const SLIDE_SHOW_SLIDE_INFO: u16 = 0x03F9;
    pub const VBA_INFO: u16 = 0x03FF;
    pub const VBA_INFO_ATOM: u16 = 0x0400;
    pub const DOCUMENT_INFO_LIST: u16 = 0x07D0;
    pub const SLIDE_LIST_WITH_TEXT: u16 = 0x0FF0;
    pub const DRAWING_GROUP: u16 = 0x040B;
    pub const DRAWING: u16 = 0x040C;
    pub const FONT_COLLECTION: u16 = 0x07D5;
    pub const FONT_ENTITY: u16 = 0x0FB7;
    pub const FONT_EMBED_DATA: u16 = 0x0FB8;
    pub const NAMED_SHOWS: u16 = 0x0410;
    pub const COLOR_SCHEME: u16 = 0x07F0;
    pub const EX_OBJ_REF: u16 = 0x0BC1;
    pub const PLACEHOLDER: u16 = 0x0BC3;
    pub const OUTLINE_TEXT_REF: u16 = 0x0F9E;
    pub const TEXT_HEADER: u16 = 0x0F9F;
    pub const TEXT_CHARS: u16 = 0x0FA0;
    pub const STYLE_TEXT_PROP: u16 = 0x0FA1;
    pub const TEXT_MASTER_STYLE: u16 = 0x0FA3;
    pub const TEXT_CF_EXCEPTION: u16 = 0x0FA4;
    pub const TEXT_PF_EXCEPTION: u16 = 0x0FA5;
    pub const TEXT_RULER: u16 = 0x0FA6;
    pub const TEXT_BYTES: u16 = 0x0FA8;
    pub const INTERACTIVE_INFO: u16 = 0x0FF2;
    pub const INTERACTIVE_INFO_ATOM: u16 = 0x0FF3;
    pub const TEXT_INTERACTIVE_INFO_ATOM: u16 = 0x0FDF;
    pub const EXTERNAL_OBJECT_LIST: u16 = 0x0409;
    pub const EXTERNAL_HYPERLINK: u16 = 0x0FD7;
    pub const EXTERNAL_HYPERLINK_ATOM: u16 = 0x0FD3;
    pub const SOUND_COLLECTION: u16 = 0x07E4;
    pub const SOUND: u16 = 0x07E6;
    pub const SOUND_DATA: u16 = 0x07E7;
    pub const ANIMATION_INFO: u16 = 0x1014;
    pub const DEFAULT_RULER: u16 = 0x0FAB;
    pub const TEXT_SPECIAL_INFO: u16 = 0x0FAA;
    pub const CSTRING: u16 = 0x0FBA;
    pub const CRYPT_SESSION: u16 = 0x2F14;
    pub const COMMENT10: u16 = 0x2EE0;
    pub const COMMENT10_ATOM: u16 = 0x2EE1;
    pub const COMMENT_INDEX10: u16 = 0x2EE4;
    pub const COMMENT_INDEX10_ATOM: u16 = 0x2EE5;
    pub const HEADERS_FOOTERS: u16 = 0x0FD9;
    pub const HEADERS_FOOTERS_ATOM: u16 = 0x0FDA;
    pub const SLIDE_NUMBER_MC: u16 = 0x0FD8;
    pub const DATE_TIME_MC: u16 = 0x0FF7;
    pub const GENERIC_DATE_MC: u16 = 0x0FF8;
    pub const HEADER_MC: u16 = 0x0FF9;
    pub const FOOTER_MC: u16 = 0x0FFA;
    pub const RTF_DATE_TIME_MC: u16 = 0x1015;
    pub const PROG_TAGS: u16 = 0x1388;
    pub const PROG_BINARY_TAG: u16 = 0x138A;
    pub const BINARY_TAG_DATA: u16 = 0x138B;
    pub const OLE_STORAGE: u16 = 0x1011;
    pub const STYLE_TEXT_PROP_9: u16 = 0x0FAC;
    pub const TEXT_MASTER_STYLE_9: u16 = 0x0FAD;
    pub const OUTLINE_TEXT_PROPS_9: u16 = 0x0FAE;
    pub const OUTLINE_TEXT_HEADER_9: u16 = 0x0FAF;
    pub const USER_EDIT: u16 = 0x0FF5;
    pub const CURRENT_USER: u16 = 0x0FF6;
    pub const PERSIST_DIRECTORY: u16 = 0x1772;

    /// The records of animations (section 2.8).
    pub const BUILD_LIST: u16 = 0x2B02;
    pub const PARA_BUILD: u16 = 0x2B08;
    pub const BUILD_ATOM: u16 = 0x2B03;
    pub const PARA_BUILD_ATOM: u16 = 0x2B09;
    pub const SHAPE_TARGET_ATOM: u16 = 0x2AFB;
    pub const PAGE_TARGET_ATOM: u16 = 0x2B01;
    pub const TIME_CONDITION: u16 = 0xF125;
    pub const TIME_NODE_ATOM: u16 = 0xF127;
    pub const TIME_CONDITION_ATOM: u16 = 0xF128;
    pub const TIME_MODIFIER: u16 = 0xF129;
    pub const TIME_BEHAVIOR: u16 = 0xF12A;
    pub const TIME_ANIMATE: u16 = 0xF12B;
    pub const TIME_COLOR: u16 = 0xF12C;
    pub const TIME_EFFECT: u16 = 0xF12D;
    pub const TIME_MOTION: u16 = 0xF12E;
    pub const TIME_ROTATION: u16 = 0xF12F;
    pub const TIME_SCALE: u16 = 0xF130;
    pub const TIME_SET: u16 = 0xF131;
    pub const TIME_COMMAND: u16 = 0xF132;
    pub const TIME_BEHAVIOR_ATOM: u16 = 0xF133;
    pub const TIME_ANIMATE_ATOM: u16 = 0xF134;
    pub const TIME_COLOR_ATOM: u16 = 0xF135;
    pub const TIME_EFFECT_ATOM: u16 = 0xF136;
    pub const TIME_MOTION_ATOM: u16 = 0xF137;
    pub const TIME_ROTATION_ATOM: u16 = 0xF138;
    pub const TIME_SCALE_ATOM: u16 = 0xF139;
    pub const TIME_TARGET: u16 = 0xF13C;
    pub const TIME_PROPERTIES: u16 = 0xF13D;
    pub const TIME_STRINGS: u16 = 0xF13E;
    pub const TIME_VALUES: u16 = 0xF13F;
    pub const TIME_ITERATE: u16 = 0xF140;
    pub const TIME_SEQUENCE: u16 = 0xF141;
    pub const TIME_VARIANT: u16 = 0xF142;
    pub const TIME_VALUE_ATOM: u16 = 0xF143;
    pub const TIME_NODE: u16 = 0xF144;
    pub const TIME_SUB_EFFECT: u16 = 0xF145;

    /// The drawing records (MS-ODRAW section 2.2).
    pub const DGG_CONTAINER: u16 = 0xF000;
    pub const BSTORE_CONTAINER: u16 = 0xF001;
    pub const DG_CONTAINER: u16 = 0xF002;
    pub const SPGR_CONTAINER: u16 = 0xF003;
    pub const SP_CONTAINER: u16 = 0xF004;
    pub const SOLVER_CONTAINER: u16 = 0xF005;
    pub const CONNECTOR_RULE: u16 = 0xF012;
    pub const FBSE: u16 = 0xF007;
    pub const FSPGR: u16 = 0xF009;
    pub const FSP: u16 = 0xF00A;
    pub const FOPT: u16 = 0xF00B;
    pub const CLIENT_TEXTBOX: u16 = 0xF00D;
    pub const CHILD_ANCHOR: u16 = 0xF00F;
    pub const CLIENT_ANCHOR: u16 = 0xF010;
    pub const CLIENT_DATA: u16 = 0xF011;
    pub const SECONDARY_FOPT: u16 = 0xF121;
    pub const TERTIARY_FOPT: u16 = 0xF122;
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_header_is_read_and_its_data_bounded() {
        let bytes = [0x2F, 0x01, 0xF4, 0x03, 2, 0, 0, 0, 9, 8, 7];
        let record = Record::at(&bytes, 0).unwrap();
        assert_eq!(
            (record.ver, record.instance, record.kind),
            (15, 0x12, 0x3F4)
        );
        assert_eq!(record.data, [9, 8]);
        assert!(record.is_container());
        assert!(Record::at(&bytes, 9).is_err());
    }

    #[test]
    fn a_record_that_runs_past_the_end_is_an_error_once() {
        let bytes = [0, 0, 1, 0, 100, 0, 0, 0, 1];
        let mut records = Records {
            data: &bytes,
            at: 0,
        };
        assert!(records.next().unwrap().is_err());
        assert!(records.next().is_none());
    }
}
