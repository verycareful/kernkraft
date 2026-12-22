// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The preview bundle (the page's script and stylesheet, KaTeX, Mermaid,
//! highlight.js, the fonts and their licences), built into the crate so an
//! app serves the page from memory.

include!(concat!(env!("OUT_DIR"), "/bundle_files.rs"));

/// The bytes and MIME type of the bundle file `name`, a path relative to
/// the bundle's folder such as `katex/katex.min.js`; `None` for any name
/// that is not a bundle file.
#[must_use]
pub fn bundle_file(name: &str) -> Option<(&'static [u8], &'static str)> {
    let at = FILES.binary_search_by(|(n, _)| (*n).cmp(name)).ok()?;
    let (name, bytes) = FILES[at];
    Some((bytes, mime(name)))
}

/// The names of every bundle file, sorted.
pub fn bundle_files() -> impl Iterator<Item = &'static str> {
    FILES.iter().map(|(name, _)| *name)
}

fn mime(name: &str) -> &'static str {
    match name.rsplit_once('.').map(|(_, ext)| ext) {
        Some("html") => "text/html",
        Some("js" | "mjs") => "text/javascript",
        Some("css") => "text/css",
        Some("woff2") => "font/woff2",
        Some("woff") => "font/woff",
        Some("ttf") => "font/ttf",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("json") => "application/json",
        Some("txt") => "text/plain",
        _ => "application/octet-stream",
    }
}
