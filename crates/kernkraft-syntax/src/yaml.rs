// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! YAML 1.2, read by saphyr: every document of the stream.

use saphyr::{LoadableYamlNode, Yaml};

use crate::offsets::char_offset;

/// The first error in `text`: its byte range and message.
pub(crate) fn check(text: &str) -> Option<(usize, usize, String)> {
    let err = Yaml::load_from_str(text).err()?;
    // saphyr counts its position in characters.
    let at = char_offset(text, err.marker().index());
    Some((at, at, err.info().to_owned()))
}
