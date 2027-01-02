// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Cut and altered books: an error or a book, never a panic or a hang.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::*;
use kernkraft_epub::{Book, BookOp, FindOptions, Limits, Style};
use kernkraft_fs::NoProgress;

/// A linear congruential generator, so that each run tries the same files.
struct Random(u64);

impl Random {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        (self.0 >> 33) as usize % n.max(1)
    }
}

/// Reads all of a book that opens, and edits what it finds.
fn exercise(path: &std::path::Path) {
    let Ok(mut book) = Book::open(path, &Limits::default(), &NoProgress) else {
        return;
    };
    let chapters: Vec<String> = book.chapters().iter().map(|c| c.id.clone()).collect();
    for chapter in &chapters {
        let Ok(blocks) = book.blocks(chapter) else {
            continue;
        };
        for (at, block) in blocks.iter().enumerate().take(12) {
            let text = format!("{}é<", block.text);
            let _ = book.apply(BookOp::SetText {
                chapter: chapter.clone(),
                block: at,
                text,
            });
            let _ = book.apply(BookOp::Format {
                chapter: chapter.clone(),
                block: at,
                from: 0,
                to: block.text.len(),
                style: Style::Bold,
                on: at % 2 == 0,
            });
            let _ = book.apply(BookOp::SetKind {
                chapter: chapter.clone(),
                block: at,
                heading: Some(2),
            });
        }
    }
    let _ = book.find("e", FindOptions::default());
    let _ = book.apply(BookOp::AddChapter {
        at: 0,
        title: "x".to_owned(),
    });
    if let Some(first) = book.chapters().first().map(|c| c.id.clone()) {
        let _ = book.apply(BookOp::RenameChapter {
            chapter: first.clone(),
            title: "y".to_owned(),
        });
        let _ = book.apply(BookOp::MoveChapter {
            chapter: first.clone(),
            to: 1,
        });
        let _ = book.apply(BookOp::DeleteChapter { chapter: first });
    }
    let _ = book.apply(BookOp::SetMetadata {
        title: Some("t".to_owned()),
        authors: Some(vec!["a".to_owned()]),
        language: Some("en".to_owned()),
    });
    let _ = book.save(&[]);
    while book.undo().is_some() {}
}

#[test]
fn cut_and_flipped_archives_never_panic() {
    let sample = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../testdata/kern-sample.epub"
    ))
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("h.epub");
    let mut random = Random(1);
    for round in 0..300 {
        let mut bytes = sample.clone();
        if round % 3 == 0 {
            bytes.truncate(random.below(bytes.len()));
        } else {
            for _ in 0..1 + random.below(4) {
                let at = random.below(bytes.len());
                bytes[at] ^= 1 << random.below(8);
            }
        }
        std::fs::write(&path, &bytes).unwrap();
        exercise(&path);
    }
}

#[test]
fn broken_markup_in_any_part_never_panics() {
    const BITS: [&str; 24] = [
        "<",
        ">",
        "&",
        "&amp",
        "&#x",
        "</",
        "<!",
        "<!--",
        "<![CDATA[",
        "]]>",
        "<?",
        "\"",
        "'",
        "=",
        "/",
        "<p",
        "</p>",
        "<br",
        "<a x=\"",
        "<li>",
        "<ol>",
        "<nav>",
        "é\u{1F600}",
        "\r\n",
    ];
    let body = "<h1>H</h1><p>a <em>b</em> c&amp;<br/><![CDATA[d]]></p><ul><li>e<ol><li>f</li></ol></li></ul>\
                <table><tr><td>g</td></tr></table><pre>h\ni</pre><p><img src=\"i.png\" alt=\"i\"/></p>";
    let base = entries(&[("a.xhtml", body), ("b.xhtml", "<p>z</p>")]);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("h.epub");
    let mut random = Random(2);
    for _ in 0..600 {
        let mut all = base.clone();
        // One of the package, contents or chapter entries is broken.
        let which = 1 + random.below(all.len() - 1);
        let text = String::from_utf8(all[which].1.clone()).unwrap();
        let mut chars: Vec<char> = text.chars().collect();
        for _ in 0..1 + random.below(3) {
            let at = random.below(chars.len() + 1);
            if random.below(3) == 0 {
                let end = (at + random.below(30)).min(chars.len());
                chars.drain(at.min(end)..end);
            } else {
                let bit = BITS[random.below(BITS.len())];
                chars.splice(at..at, bit.chars());
            }
        }
        all[which].1 = chars.into_iter().collect::<String>().into_bytes();
        std::fs::write(&path, archive_of(&all)).unwrap();
        exercise(&path);
    }
}

#[test]
fn a_chapter_of_ampersands_is_read_at_once() {
    let many = "&".repeat(2_000_000);
    let (_fixture, book) = one(&format!("<p>{many}</p>"));
    assert_eq!(blocks(&book, 0)[0].text.len(), many.len());
}

#[test]
fn a_chapter_nested_too_deep_is_an_error() {
    let deep = format!("{}x{}", "<div>".repeat(5000), "</div>".repeat(5000));
    let (_fixture, book) = one(&deep);
    assert!(book.blocks(&chapter_id(&book, 0)).is_err());
}
