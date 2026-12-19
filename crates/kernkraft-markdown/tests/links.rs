// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A relative link to a file that does not exist, and a link to a heading
//! the document does not have, are reported on the link's line; the link
//! itself is left as written. Links with a URL scheme are not checked.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;

use kernkraft_markdown::{render, Limits, ProblemKind, Rendered};
use tempfile::TempDir;

fn render_in(dir: &std::path::Path, source: &str) -> Rendered {
    render(source, Some(dir), &Limits::default()).unwrap()
}

fn kinds(rendered: &Rendered) -> Vec<(ProblemKind, (u32, u32))> {
    rendered
        .problems
        .iter()
        .map(|p| (p.kind, p.lines))
        .collect()
}

#[test]
fn link_missing_file() {
    let dir = TempDir::new().unwrap();
    let out = render_in(dir.path(), "Intro\n\nsee [a](nope.md)\n");
    assert_eq!(kinds(&out), [(ProblemKind::LinkMissingFile, (3, 3))]);
    assert!(
        out.problems[0].message.contains("nope.md"),
        "{:?}",
        out.problems
    );
    // The link is left as written.
    assert!(
        out.body.contains("<a href=\"nope.md\">a</a>"),
        "{}",
        out.body
    );
}

#[test]
fn link_to_existing_file() {
    let dir = TempDir::new().unwrap();
    fs::write(dir.path().join("other file.md"), "# Other\n").unwrap();
    fs::create_dir(dir.path().join("sub")).unwrap();
    let out = render_in(
        dir.path(),
        "[a](other%20file.md) [b](<other file.md#other>) [c](sub/) [d](/other%20file.md?x=1)\n",
    );
    assert_eq!(kinds(&out), []);
}

#[test]
fn link_missing_heading() {
    let dir = TempDir::new().unwrap();
    let out = render_in(dir.path(), "# Head\n\n[a](#nope) [b](#head)\n");
    assert_eq!(kinds(&out), [(ProblemKind::LinkMissingHeading, (3, 3))]);
    assert!(
        out.problems[0].message.contains("#nope"),
        "{:?}",
        out.problems
    );
}

/// A heading's id is GitHub's: lower case, hyphens for spaces, a number
/// for a repeat; an `id` or `name` in raw HTML is a target too.
#[test]
fn heading_ids_and_html_anchors() {
    let dir = TempDir::new().unwrap();
    let out = render_in(
        dir.path(),
        "# Getting Started\n## Getting Started\n<a id=\"top\"></a>\n\n\
         [a](#getting-started) [b](#getting-started-1) [c](#top) [d](#caf%C3%A9) [e](#getting-started-2)\n\n\
         # Café\n\nText <span name='inline'>x</span> [f](#inline)\n",
    );
    assert_eq!(kinds(&out), [(ProblemKind::LinkMissingHeading, (5, 5))]);
    assert!(
        out.problems[0].message.contains("#getting-started-2"),
        "{:?}",
        out.problems
    );
}

#[test]
fn other_links_are_not_checked() {
    let dir = TempDir::new().unwrap();
    let out = render_in(
        dir.path(),
        "[a](https://example.com/nope) [b](mailto:a@b.c) <https://x.y/z> www.example.com [c](//host/x) [d]()\n",
    );
    assert_eq!(kinds(&out), []);
}

/// Without a base folder no file can be looked for, so only headings are
/// checked.
#[test]
fn no_base_dir_checks_headings_only() {
    let out = common::rendered("[a](nope.md) [b](#nope)\n");
    assert_eq!(kinds(&out), [(ProblemKind::LinkMissingHeading, (1, 1))]);
}

/// Image and link problems come together in source order.
#[test]
fn with_images_in_source_order() {
    let dir = TempDir::new().unwrap();
    let out = render_in(dir.path(), "[a](x.md)\n\n![i](y.png)\n\n[b](#z)\n");
    assert_eq!(
        kinds(&out),
        [
            (ProblemKind::LinkMissingFile, (1, 1)),
            (ProblemKind::ImageMissing, (3, 3)),
            (ProblemKind::LinkMissingHeading, (5, 5)),
        ]
    );
}
