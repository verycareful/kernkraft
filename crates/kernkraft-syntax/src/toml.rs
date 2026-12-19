// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! TOML, read by the toml crate into a table.

/// The first error in `text`: its byte range and message.
pub(crate) fn check(text: &str) -> Option<(usize, usize, String)> {
    let err = ::toml::from_str::<::toml::Table>(text).err()?;
    let span = err.span().unwrap_or(0..0);
    Some((span.start, span.end, err.message().trim().to_owned()))
}
