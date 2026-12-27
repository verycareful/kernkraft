// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The programmable tags later versions of PowerPoint keep their additions
//! in, each a name and a run of records (MS-PPT section 2.7.18).

use crate::record::{kind, Record, Records};
use crate::PptError;

/// The tag of what PowerPoint 2002 and later add (section 2.5.24).
pub(crate) const PP10: &str = "___PPT10";

/// The records of a container's binary tag named `name`, none where it has
/// no such tag.
pub(crate) fn records<'a>(container: &Record<'a>, name: &str) -> Result<Records<'a>, PptError> {
    if let Some(tags) = container.child(kind::PROG_TAGS)? {
        for tag in tags.children() {
            let tag = tag?;
            if tag.kind != kind::PROG_BINARY_TAG {
                continue;
            }
            let named = tag.child(kind::CSTRING)?.is_some_and(|held| {
                held.data
                    .iter()
                    .copied()
                    .eq(name.encode_utf16().flat_map(u16::to_le_bytes))
            });
            if let (true, Some(blob)) = (named, tag.child(kind::BINARY_TAG_DATA)?) {
                return Ok(Records::of(blob.data));
            }
        }
    }
    Ok(Records::of(&[]))
}
