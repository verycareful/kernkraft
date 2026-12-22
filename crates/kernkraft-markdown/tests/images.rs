// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Local images, in Markdown or in a raw HTML `<img>`, are inlined as
//! `data:` URIs with Kern Android's rules: the extension decides the type, at
//! most `max_image_bytes` each, nothing on the network fetched. A rejected
//! image is reported on its line and gets `src="data:,"`, which the page
//! replaces with its labelled placeholder.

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
        ..Limits::default()
    };
    let out = render_with(dir.path(), "![i](big.png)\n", &limits);
    assert_eq!(src(&out.body), "data:,");
    assert_eq!(kinds(&out), [(ProblemKind::ImageTooLarge, (1, 1))]);
}

#[test]
fn the_largest_limits_are_no_limit() {
    let dir = TempDir::new().unwrap();
    fs::write(dir.path().join("pic.png"), PNG).unwrap();
    let limits = Limits {
        max_image_bytes: u64::MAX,
        max_total_bytes: u64::MAX,
    };
    let out = render_with(dir.path(), "![i](pic.png)\n", &limits);
    assert!(
        src(&out.body).starts_with("data:image/png;base64,iVBORw0KGgo"),
        "{}",
        out.body
    );
    assert!(out.problems.is_empty(), "{:?}", out.problems);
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

/// inotify(7) reports every open of a file but one with `O_PATH`, which does
/// not reach the driver behind a device.
#[test]
fn a_special_file_is_refused_without_being_opened() {
    use rustix::fs::inotify::{add_watch, init, CreateFlags, WatchFlags};

    let dir = TempDir::new().unwrap();
    let fifo = dir.path().join("pipe");
    let made = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .unwrap();
    assert!(made.success());
    std::os::unix::fs::symlink(&fifo, dir.path().join("x.png")).unwrap();
    let watcher = init(CreateFlags::NONBLOCK | CreateFlags::CLOEXEC).unwrap();
    add_watch(&watcher, &fifo, WatchFlags::OPEN).unwrap();
    let mut events = [0u8; 256];

    let out = render_in(dir.path(), "![i](x.png)\n");

    assert_eq!(kinds(&out), [(ProblemKind::ImageMissing, (1, 1))]);
    assert_eq!(
        rustix::io::read(&watcher, &mut events),
        Err(rustix::io::Errno::AGAIN),
        "the FIFO was opened"
    );
    // The watch does see an ordinary open. Opened for both, a FIFO does not
    // wait for its other end.
    drop(
        fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&fifo)
            .unwrap(),
    );
    assert!(rustix::io::read(&watcher, &mut events).unwrap() > 0);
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

#[test]
fn html_img_inlined() {
    let dir = TempDir::new().unwrap();
    fs::create_dir(dir.path().join("pics")).unwrap();
    fs::write(dir.path().join("pics/a.png"), PNG).unwrap();
    let out = render_in(
        dir.path(),
        "<p align=\"center\">\n<img src=\"pics/a.png\" width=\"200\" alt=\"A\">\n</p>\n\nText <IMG SRC=pics/a.png> here.\n",
    );
    let imgs = opening_tags(&out.body, "img");
    assert_eq!(imgs.len(), 1, "{}", out.body);
    assert!(
        src(&out.body).starts_with("data:image/png;base64,iVBORw0KGgo"),
        "{}",
        out.body
    );
    // Raw HTML keeps its case; the value goes in quotes.
    assert!(
        out.body
            .contains("<IMG SRC=\"data:image/png;base64,iVBORw0KGgo"),
        "{}",
        out.body
    );
    assert_eq!(attr(imgs[0], "width"), Some("200"));
    assert_eq!(attr(imgs[0], "alt"), Some("A"));
    assert!(out.problems.is_empty(), "{:?}", out.problems);
}

#[test]
fn html_img_problems_on_their_lines() {
    let dir = TempDir::new().unwrap();
    let out = render_in(
        dir.path(),
        "# T\n\n<div>\n<img src=\"https://x/a.png\">\n\n<img src=\"gone.png\">\n</div>\n\nSee\n<img src=\"b.tiff\">\n",
    );
    assert_eq!(
        kinds(&out),
        [
            (ProblemKind::ImageRemote, (4, 4)),
            (ProblemKind::ImageMissing, (6, 6)),
            (ProblemKind::ImageType, (10, 10)),
        ]
    );
    for img in opening_tags(&out.body, "img") {
        assert_eq!(attr(img, "src"), Some("data:,"), "{img}");
    }
}

#[test]
fn html_img_left_alone() {
    let dir = TempDir::new().unwrap();
    let source = "<!-- <img src=\"a.png\"> -->\n\n<img src=\"data:image/gif;base64,R0\"> <img src=\"\"> <img data-src=\"b.png\">\n\n`<img src=\"c.png\">`\n";
    let out = render_in(dir.path(), source);
    assert!(out.problems.is_empty(), "{:?}", out.problems);
    assert!(
        out.body.contains("<!-- <img src=\"a.png\"> -->"),
        "{}",
        out.body
    );
    assert!(
        out.body.contains("<img src=\"data:image/gif;base64,R0\">"),
        "{}",
        out.body
    );
    assert!(out.body.contains("<img src=\"\">"), "{}", out.body);
    assert!(
        out.body.contains("<img data-src=\"b.png\">"),
        "{}",
        out.body
    );
    assert!(
        out.body.contains("&lt;img src=&quot;c.png&quot;&gt;"),
        "{}",
        out.body
    );
}

#[test]
fn protocol_relative_is_remote() {
    let dir = TempDir::new().unwrap();
    let out = render_in(dir.path(), "![i](//cdn.example.com/a.png)\n");
    assert_eq!(src(&out.body), "data:,");
    assert_eq!(kinds(&out), [(ProblemKind::ImageRemote, (1, 1))]);
}

#[test]
fn empty_src_left_alone() {
    let dir = TempDir::new().unwrap();
    let out = render_in(dir.path(), "![i]()\n");
    assert_eq!(src(&out.body), "");
    assert!(out.problems.is_empty(), "{:?}", out.problems);
}

#[test]
fn svg_and_webp() {
    let dir = TempDir::new().unwrap();
    fs::write(
        dir.path().join("d.SVG"),
        "<svg xmlns=\"http://www.w3.org/2000/svg\"/>",
    )
    .unwrap();
    fs::write(dir.path().join("p.webp"), PNG).unwrap();
    let out = render_in(dir.path(), "![d](d.SVG) ![p](p.webp)\n");
    let imgs = opening_tags(&out.body, "img");
    assert!(
        attr(imgs[0], "src")
            .unwrap_or_default()
            .starts_with("data:image/svg+xml;base64,"),
        "{}",
        out.body
    );
    assert!(
        attr(imgs[1], "src")
            .unwrap_or_default()
            .starts_with("data:image/webp;base64,"),
        "{}",
        out.body
    );
    assert!(out.problems.is_empty(), "{:?}", out.problems);
}

/// In one HTML block, each problem is on its tag's own line, also after tags
/// with no problem.
#[test]
fn html_img_lines_after_tags_without_problems() {
    let dir = TempDir::new().unwrap();
    let out = render_in(
        dir.path(),
        "<div>\n<img src=\"data:,x\">\n<img src=\"a.png\">\n<img src=\"data:,y\">\n\n",
    );
    assert_eq!(kinds(&out), [(ProblemKind::ImageMissing, (3, 3))]);
    let out = render_in(
        dir.path(),
        "<div>\n<img src=\"data:,x\">\n<img src=\"a.png\"><img src=\"b.png\">\n<img src=\"data:,y\">\n<img src=\"c.png\">\n",
    );
    assert_eq!(
        kinds(&out),
        [
            (ProblemKind::ImageMissing, (3, 3)),
            (ProblemKind::ImageMissing, (3, 3)),
            (ProblemKind::ImageMissing, (5, 5)),
        ]
    );
}

/// The seconds `render` takes on `source`.
fn seconds(dir: &Path, source: &str) -> f64 {
    let started = std::time::Instant::now();
    let _ = render_in(dir, source);
    started.elapsed().as_secs_f64()
}

/// Many image tags in one HTML block, each with a problem, take time in
/// proportion to their number: four times the tags, not sixteen times the
/// time.
#[test]
fn many_html_img_tags_in_linear_time() {
    let dir = TempDir::new().unwrap();
    let doc = |n: usize| {
        format!(
            "<div>\n{}",
            "<img src=\"\">\n<img src=\"gone.png\">\n".repeat(n)
        )
    };
    let small = seconds(dir.path(), &doc(2_000)).max(0.005);
    let large = seconds(dir.path(), &doc(8_000));
    assert!(large / small < 8.0, "{small} s, then {large} s");
}

/// All images together stay within `max_total_bytes`: one written three
/// times counts three times, and those past the budget are rejected on their
/// lines while those before it are inlined.
#[test]
fn total_budget_counts_each_image_written() {
    let dir = TempDir::new().unwrap();
    fs::write(dir.path().join("p.png"), PNG).unwrap();
    let size = PNG.len() as u64;
    let limits = Limits {
        max_total_bytes: 2 * size,
        ..Limits::default()
    };
    let out = render_with(
        dir.path(),
        "![a](p.png)\n\n![b](p.png)\n\n<img src=\"p.png\">\n",
        &limits,
    );
    let srcs: Vec<String> = opening_tags(&out.body, "img")
        .iter()
        .map(|tag| attr(tag, "src").unwrap().to_owned())
        .collect();
    assert_eq!(srcs.len(), 3);
    assert!(srcs[0].starts_with("data:image/png;base64,"), "{srcs:?}");
    assert_eq!(srcs[0], srcs[1]);
    assert_eq!(srcs[2], "data:,");
    assert_eq!(kinds(&out), [(ProblemKind::ImageTooLarge, (5, 5))]);
    assert!(
        out.problems[0].message.contains("in all"),
        "{:?}",
        out.problems
    );
}

/// A smaller image after one that did not fit is still inlined.
#[test]
fn total_budget_leaves_room_for_smaller_images() {
    let dir = TempDir::new().unwrap();
    let big = fs::File::create(dir.path().join("big.png")).unwrap();
    big.set_len(4096).unwrap();
    fs::write(dir.path().join("p.png"), PNG).unwrap();
    let limits = Limits {
        max_total_bytes: 1024,
        ..Limits::default()
    };
    let out = render_with(dir.path(), "![a](big.png) ![b](p.png)\n", &limits);
    assert_eq!(kinds(&out), [(ProblemKind::ImageTooLarge, (1, 1))]);
    let srcs: Vec<String> = opening_tags(&out.body, "img")
        .iter()
        .map(|tag| attr(tag, "src").unwrap().to_owned())
        .collect();
    assert_eq!(srcs[0], "data:,");
    assert!(srcs[1].starts_with("data:image/png;base64,"), "{srcs:?}");
}

/// A gallery that would make a huge body is cut off at the default budget.
#[test]
fn default_budget_bounds_the_body() {
    let dir = TempDir::new().unwrap();
    let file = fs::File::create(dir.path().join("photo.png")).unwrap();
    file.set_len(1024 * 1024).unwrap();
    let out = render_in(dir.path(), &"![](photo.png)\n\n".repeat(200));
    // 32 of the 200 fit in 32 MiB; base64 makes each a third larger.
    assert!(out.body.len() < 45 * 1024 * 1024, "{}", out.body.len());
    assert_eq!(out.problems.len(), 168);
}
