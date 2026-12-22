// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! YAML 1.2, read by saphyr's parser: every document of the stream. The
//! check reads events only and builds no tree, so an alias is never
//! expanded: a small file whose aliases name aliases cannot grow into a
//! huge one in memory.

use saphyr_parser::Parser;

use crate::offsets::char_offset;

/// The first error in `text`: its byte range and message.
pub(crate) fn check(text: &str) -> Option<(usize, usize, String)> {
    let err = Parser::new_from_str(text).find_map(Result::err)?;
    // saphyr counts its position in characters.
    let at = char_offset(text, err.marker().index());
    Some((at, at, err.info().to_owned()))
}
