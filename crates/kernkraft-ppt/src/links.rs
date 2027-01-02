// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! What a click or a hover does (MS-PPT sections 2.6.7 to 2.6.11), the
//! document's hyperlinks (section 2.10.16) and its sounds (section 2.4.16).

use std::collections::BTreeMap;

use crate::headers::string;
use crate::record::{kind, Record};
use crate::PptError;

/// The instances of the strings of a hyperlink (sections 2.10.19 and
/// 2.10.20).
const TARGET: u16 = 1;
const LOCATION: u16 = 3;

/// The instances of the strings of a sound (sections 2.4.16.4 to 2.4.16.6).
const SOUND_NAME: u16 = 0;
const SOUND_EXTENSION: u16 = 1;
const SOUND_ID: u16 = 2;

/// The instance of a macro, file or show name (section 2.6.11).
const MACRO_NAME: u16 = 2;

/// `fStopSound` of an InteractiveInfoAtom (section 2.6.10).
const STOP_SOUND: u8 = 1 << 1;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Interaction {
    pub sound: u32,
    pub link: u32,
    /// `InteractiveInfoActionEnum` (section 2.13.13).
    pub action: u8,
    /// `InteractiveInfoJumpEnum` (section 2.13.14).
    pub jump: u8,
    pub stop_sound: bool,
    /// `LinkToEnum` (section 2.13.15).
    pub link_to: u8,
    /// The macro, program or named show.
    pub name: String,
}

impl Interaction {
    /// An InteractiveInfo container; its instance says whether it is for a
    /// click or a hover.
    pub fn read(container: &Record) -> Result<Option<Interaction>, PptError> {
        let mut out = None;
        let mut name = String::new();
        for record in container.children() {
            let record = record?;
            match record.kind {
                kind::INTERACTIVE_INFO_ATOM => {
                    let [action, _verb, jump, flags, link_to] = record.bytes::<5>(8)?;
                    out = Some(Interaction {
                        sound: record.u32(0)?,
                        link: record.u32(4)?,
                        action,
                        jump,
                        stop_sound: flags & STOP_SOUND != 0,
                        link_to,
                        name: String::new(),
                    });
                }
                kind::CSTRING if record.instance == MACRO_NAME => name = string(&record),
                _ => {}
            }
        }
        Ok(out.map(|interaction| Interaction {
            name,
            ..interaction
        }))
    }
}

/// Where a hyperlink leads: a file or address, and a place within it.
#[derive(Debug, Clone, Default)]
pub(crate) struct Hyperlink {
    pub target: String,
    pub location: String,
}

/// The hyperlinks of the document's external object list, by id.
pub(crate) fn hyperlinks(list: &Record) -> Result<BTreeMap<u32, Hyperlink>, PptError> {
    let mut out = BTreeMap::new();
    for container in list.children() {
        let container = container?;
        if container.kind != kind::EXTERNAL_HYPERLINK {
            continue;
        }
        let mut link = Hyperlink::default();
        let mut id = None;
        for record in container.children() {
            let record = record?;
            match record.kind {
                kind::EXTERNAL_HYPERLINK_ATOM => id = Some(record.u32(0)?),
                kind::CSTRING if record.instance == TARGET => link.target = string(&record),
                kind::CSTRING if record.instance == LOCATION => link.location = string(&record),
                _ => {}
            }
        }
        if let Some(id) = id {
            out.insert(id, link);
        }
    }
    Ok(out)
}

/// A sound held in the document, its data WAVE or AIFF.
#[derive(Debug, Clone)]
pub(crate) struct Sound<'a> {
    pub name: String,
    /// The file extension, with its dot.
    pub extension: String,
    pub data: &'a [u8],
}

/// The sounds of the document's sound collection, by id.
pub(crate) fn sounds<'a>(collection: &Record<'a>) -> Result<BTreeMap<u32, Sound<'a>>, PptError> {
    let mut out = BTreeMap::new();
    for container in collection.children() {
        let container = container?;
        if container.kind != kind::SOUND {
            continue;
        }
        let (mut name, mut extension, mut id, mut data) =
            (String::new(), String::new(), None, None);
        for record in container.children() {
            let record = record?;
            match record.kind {
                kind::CSTRING => match record.instance {
                    SOUND_NAME => name = string(&record),
                    SOUND_EXTENSION => extension = string(&record),
                    SOUND_ID => id = string(&record).trim().parse().ok(),
                    _ => {}
                },
                kind::SOUND_DATA => data = Some(record.data),
                _ => {}
            }
        }
        if let (Some(id), Some(data)) = (id, data) {
            out.insert(
                id,
                Sound {
                    name,
                    extension,
                    data,
                },
            );
        }
    }
    Ok(out)
}
