// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Local images are inlined as `data:` URIs with Kern Android's rules: the
//! extension decides the type, at most `max_image_bytes` each, nothing on the
//! network fetched. A rejected image is reported on its line and gets
//! `src="data:,"`, which the page replaces with its labelled placeholder.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::fs;
use std::path::Path;

use common::{attr, opening_tags};
use kernkraft_markdown::{render, Limits, ProblemKind, Rendered};
use tempfile::TempDir;

/// A 1x1 transparent PNG.
const PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE,
    0x42, 0x60, 0x82,
];

fn render_in(dir: &Path, source: &str) -> Rendered {
    render_with(dir, source, &Limits::default())
}

fn render_with(dir: &Path, source: &str, limits: &Limits) -> Rendered {
    match render(source, Some(dir), limits) {
        Ok(rendered) => rendered,
        Err(err) => panic!("render failed: {err}"),
    }
}

/// The `src` of the first image in `html`.
fn src(html: &str) -> String {
    let imgs = opening_tags(html, "img");
    assert_eq!(imgs.len(), 1, "{html}");
    attr(imgs[0], "src").unwrap_or_default().to_owned()
}

fn kinds(rendered: &Rendered) -> Vec<(ProblemKind, (u32, u32))> {
    rendered
        .problems
        .iter()
        .map(|p| (p.kind, p.lines))
        .collect()
}

#[test]
fn png_inlined() {
    let dir = TempDir::new().unwrap();
    fs::write(dir.path().join("pic.png"), PNG).unwrap();
    let out = render_in(dir.path(), "![i](pic.png)\n");
    assert!(
        src(&out.body).starts_with("data:image/png;base64,iVBORw0KGgo"),
        "{}",
        out.body
    );
    assert!(out.problems.is_empty(), "{:?}", out.problems);
}

#[test]
fn parent_path() {
    let dir = TempDir::new().unwrap();
    fs::create_dir(dir.path().join("docs")).unwrap();
    fs::write(dir.path().join("up.png"), PNG).unwrap();
    let out = render_in(&dir.path().join("docs"), "![i](../up.png)\n");
    assert!(
        src(&out.body).starts_with("data:image/png;base64,"),
        "{}",
        out.body
    );
}

#[test]
fn leading_slash_is_base_dir() {
    let dir = TempDir::new().unwrap();
    fs::write(dir.path().join("pic.png"), PNG).unwrap();
    let out = render_in(dir.path(), "![i](/pic.png)\n");
    assert!(
        src(&out.body).starts_with("data:image/png;base64,"),
        "{}",
        out.body
    );
}

#[test]
fn percent_encoded() {
    let dir = TempDir::new().unwrap();
    fs::write(dir.path().join("my pic.png"), PNG).unwrap();
    let out = render_in(dir.path(), "![i](my%20pic.png) ![j](<my pic.png>)\n");
    let imgs = opening_tags(&out.body, "img");
    assert_eq!(imgs.len(), 2, "{}", out.body);
    for img in imgs {
        assert!(
            attr(img, "src")
                .unwrap_or_default()
                .starts_with("data:image/png;"),
            "{img}"
        );
    }
}

#[test]
fn missing_image() {
    let dir = TempDir::new().unwrap();
    let out = render_in(dir.path(), "Text\n\nmore\n![i](nope.png)\n");
    assert_eq!(src(&out.body), "data:,");
    assert_eq!(kinds(&out), [(ProblemKind::ImageMissing, (4, 4))]);
    assert!(
        out.problems[0].message.contains("nope.png"),
        "{:?}",
        out.problems
    );
    // The alt text stays for the placeholder.
    assert_eq!(attr(opening_tags(&out.body, "img")[0], "alt"), Some("i"));
}

#[test]
fn too_large() {
    let dir = TempDir::new().unwrap();
    let file = fs::File::create(dir.path().join("big.png")).unwrap();
    file.set_len(1025).unwrap();
    let limits = Limits {
        max_image_bytes: 1024,
    };
    let out = render_with(dir.path(), "![i](big.png)\n", &limits);
    assert_eq!(src(&out.body), "data:,");
    assert_eq!(kinds(&out), [(ProblemKind::ImageTooLarge, (1, 1))]);
}

#[test]
fn unknown_type() {
    let dir = TempDir::new().unwrap();
    fs::write(dir.path().join("x.tiff"), PNG).unwrap();
    let out = render_in(dir.path(), "![i](x.tiff)\n");
    assert_eq!(src(&out.body), "data:,");
    assert_eq!(kinds(&out), [(ProblemKind::ImageType, (1, 1))]);
}

#[test]
fn remote_never_fetched() {
    let dir = TempDir::new().unwrap();
    let out = render_in(
        dir.path(),
        "# T\n\n![alt text](https://example.com/a.png)\n",
    );
    assert_eq!(src(&out.body), "data:,");
    assert_eq!(
        attr(opening_tags(&out.body, "img")[0], "alt"),
        Some("alt text")
    );
    assert_eq!(kinds(&out), [(ProblemKind::ImageRemote, (3, 3))]);
}

/// A `data:` image is the page's own kind and stays as written.
#[test]
fn data_uri_kept() {
    let dir = TempDir::new().unwrap();
    let out = render_in(dir.path(), "![i](data:image/png;base64,AAAA)\n");
    assert_eq!(src(&out.body), "data:image/png;base64,AAAA");
    assert!(out.problems.is_empty(), "{:?}", out.problems);
}

#[cfg(unix)]
#[test]
fn fifo_image_is_not_read() {
    let dir = TempDir::new().unwrap();
    let fifo = dir.path().join("x.png");
    let made = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .unwrap();
    assert!(made.success());
    let out = render_in(dir.path(), "![i](x.png)\n");
    assert_eq!(src(&out.body), "data:,");
    assert_eq!(kinds(&out), [(ProblemKind::ImageMissing, (1, 1))]);
}

#[test]
fn no_base_dir() {
    let out = common::rendered("![i](pic.png)\n");
    assert_eq!(src(&out.body), "pic.png");
    assert_eq!(kinds(&out), [(ProblemKind::ImageMissing, (1, 1))]);
}

/// A base folder that cannot be read fails the render.
#[test]
fn unreadable_base_dir() {
    let dir = TempDir::new().unwrap();
    assert!(render("x", Some(&dir.path().join("gone")), &Limits::default()).is_err());
}

/// Problems come in source order, each on the line its image is on.
#[test]
fn problems_in_source_order() {
    let dir = TempDir::new().unwrap();
    let out = render_in(
        dir.path(),
        "> ![a](a.png)\n\n- ![b](http://x/b.png)\n- ![c](c.tiff) and ![d](d.png)\n",
    );
    assert_eq!(
        kinds(&out),
        [
            (ProblemKind::ImageMissing, (1, 1)),
            (ProblemKind::ImageRemote, (3, 3)),
            (ProblemKind::ImageType, (4, 4)),
            (ProblemKind::ImageMissing, (4, 4)),
        ]
    );
}
