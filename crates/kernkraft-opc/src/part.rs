// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Part names (ECMA-376 Part 2 section 6.2.2). Two names are the same part
//! when they differ only in the case of ASCII letters (section 6.2.2.3) or in
//! percent-encoding, which a name should not use for a character that needs
//! none.

use std::cmp::Ordering;

use percent_encoding::percent_decode_str;

use crate::OpcError;

/// The name of a part, such as `/ppt/slides/slide1.xml`.
#[derive(Clone, Debug)]
pub struct PartName {
    name: String,
    /// What names are compared by.
    key: Vec<u8>,
}

impl PartName {
    /// A name starts with `/` and has no empty, `.` or `..` segment and no
    /// percent-encoded slash or backslash. It is kept as written.
    pub fn new(name: &str) -> Result<Self, OpcError> {
        let refused = |why: &str| OpcError::Malformed {
            part: name.to_owned(),
            why: why.to_owned(),
        };
        let Some(segments) = name.strip_prefix('/') else {
            return Err(refused("a part name starts with /"));
        };
        if segments.split('/').any(|s| matches!(s, "" | "." | "..")) {
            return Err(refused("a part name has no empty, . or .. segment"));
        }
        let mut key: Vec<u8> = percent_decode_str(name).collect();
        let written = |byte| name.bytes().filter(|b| *b == byte).count();
        let decoded = |byte| key.iter().filter(|b| **b == byte).count();
        if written(b'/') != decoded(b'/') || written(b'\\') != decoded(b'\\') {
            return Err(refused("a part name has no encoded slash or backslash"));
        }
        key.make_ascii_lowercase();
        Ok(Self {
            name: name.to_owned(),
            key,
        })
    }

    pub fn as_str(&self) -> &str {
        &self.name
    }

    /// The part a ZIP entry holds, or `None` for an entry that is not a part:
    /// a folder, or a name a part cannot have, such as the `[trash]` items
    /// Office leaves. A name that reaches outside the package is refused.
    pub(crate) fn of_entry(entry: &str) -> Result<Option<Self>, OpcError> {
        if entry.ends_with('/') || entry.contains(['[', ']', '\\']) {
            return Ok(None);
        }
        Self::new(&format!("/{entry}")).map(Some)
    }

    /// The last segment's extension, in lower case.
    pub(crate) fn extension(&self) -> Option<String> {
        let last = self.name.rsplit('/').next()?;
        Some(last.rsplit_once('.')?.1.to_ascii_lowercase())
    }
}

impl PartialEq for PartName {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}

impl Eq for PartName {}

impl PartialOrd for PartName {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for PartName {
    fn cmp(&self, other: &Self) -> Ordering {
        self.key.cmp(&other.key)
    }
}
