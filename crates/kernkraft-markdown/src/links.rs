// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Links checked against the document and its folder: a link to a heading
//! the document does not have, and a relative link to a file that does not
//! exist, are reported on the link's line. The link stays as written. A
//! link with a URL scheme is not checked, and without a base folder only
//! headings are.

use std::collections::HashSet;
use std::path::Path;

use crate::anchor::heading_anchors;
use crate::images::{decode_path, percent_decode, scheme};
use crate::parse::{Kind, Tree, ROOT};
use crate::{Problem, ProblemKind};

/// The problems with the links of `tree`, in document order.
pub(crate) fn check_links(tree: &Tree, base_dir: Option<&Path>) -> Vec<Problem> {
    let mut targets: HashSet<String> = heading_anchors(tree).into_values().map(|a| a.id).collect();
    let mut problems = Vec::new();
    let mut links = Vec::new();
    let mut stack = vec![ROOT];
    while let Some(id) = stack.pop() {
        match &tree.nodes[id].kind {
            Kind::Link { url, .. } => links.push((id, url)),
            Kind::HtmlBlock { literal } | Kind::HtmlInline(literal) => {
                html_anchors(literal, &mut targets)
            }
            _ => {}
        }
        let from = stack.len();
        stack.extend(tree.children(id));
        stack[from..].reverse();
    }
    for (id, url) in links {
        let line = u32::try_from(tree.nodes[id].start.line).unwrap_or(u32::MAX);
        let problem = |kind, message| Problem {
            lines: (line, line),
            kind,
            message,
        };
        if url.is_empty() || url.starts_with("//") || scheme(url).is_some() {
            continue;
        }
        if let Some(fragment) = url.strip_prefix('#') {
            let target = percent_decode(fragment).unwrap_or_else(|| fragment.to_owned());
            if !targets.contains(&target) {
                problems.push(problem(
                    ProblemKind::LinkMissingHeading,
                    format!("Link to a heading the document does not have: {url}"),
                ));
            }
            continue;
        }
        let Some(dir) = base_dir else {
            continue;
        };
        let Some(path) = decode_path(url).filter(|p| !p.is_empty()) else {
            continue;
        };
        if std::fs::metadata(dir.join(path.trim_start_matches('/'))).is_err() {
            problems.push(problem(
                ProblemKind::LinkMissingFile,
                format!("Link to a file that does not exist: {url}"),
            ));
        }
    }
    problems
}

/// Adds the values of the `id` and `name` attributes in raw HTML, which a
/// link can point at as well as at a heading.
fn html_anchors(html: &str, targets: &mut HashSet<String>) {
    let bytes = html.as_bytes();
    for key in ["id=", "name="] {
        let mut from = 0;
        while let Some(at) = html[from..].find(key) {
            let start = from + at;
            from = start + key.len();
            let before = start.checked_sub(1).map(|i| bytes[i]);
            if !before.is_some_and(|b| b.is_ascii_whitespace()) {
                continue;
            }
            let Some(&quote) = bytes.get(from).filter(|&&b| b == b'"' || b == b'\'') else {
                continue;
            };
            if let Some(len) = html[from + 1..].find(char::from(quote)) {
                targets.insert(html[from + 1..from + 1 + len].to_owned());
            }
        }
    }
}
