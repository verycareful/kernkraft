// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Helpers shared by the rendering tests.

#![allow(dead_code)]

use kernkraft_markdown::{render, Limits, Rendered};

/// Renders `source` with no base folder and the default limits; a test fails
/// on an error, which a render without a base folder never returns.
pub fn rendered(source: &str) -> Rendered {
    match render(source, None, &Limits::default()) {
        Ok(rendered) => rendered,
        Err(err) => panic!("render failed: {err}"),
    }
}

/// The HTML body of `source`.
pub fn body(source: &str) -> String {
    rendered(source).body
}

/// `html` with every ` data-sourcepos="..."` attribute taken out, so a test can
/// compare markup with a specification example, which has no source lines.
pub fn without_sourcepos(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(at) = rest.find(" data-sourcepos=\"") {
        out.push_str(&rest[..at]);
        let after = &rest[at + " data-sourcepos=\"".len()..];
        match after.find('"') {
            Some(end) => rest = &after[end + 1..],
            None => {
                rest = after;
                break;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The opening tags named `tag` in `html`, each as written from `<` to `>`.
pub fn opening_tags<'h>(html: &'h str, tag: &str) -> Vec<&'h str> {
    let open = format!("<{tag}");
    let mut tags = Vec::new();
    let mut from = 0;
    while let Some(at) = html[from..].find(&open) {
        let start = from + at;
        let after = start + open.len();
        let next = html[after..].chars().next();
        if matches!(next, Some(' ' | '>' | '/')) {
            if let Some(end) = html[start..].find('>') {
                tags.push(&html[start..=start + end]);
            }
        }
        from = after;
    }
    tags
}

/// The value of `attr` in one opening `tag`, if it has one.
pub fn attr<'t>(tag: &'t str, attr: &str) -> Option<&'t str> {
    let key = format!(" {attr}=\"");
    let at = tag.find(&key)? + key.len();
    let end = tag[at..].find('"')?;
    Some(&tag[at..at + end])
}
