// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Decks written as PDF and as pictures, and laid out for paper.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::{shape, xfrm, Builder, Slide, RED};
use kernkraft_fs::NoProgress;
use kernkraft_pdf::doc::{Document, OpenOptions};
use kernkraft_pdf::file::ReadLimits;
use kernkraft_pptx::{
    EditSession, ExportOptions, Op, Paper, PerPage, PictureFormat, PptxError, PrintLayout, SlideId,
    SlideOp,
};

fn read(bytes: Vec<u8>) -> Document {
    let options = OpenOptions {
        limits: ReadLimits {
            max_object_elements: 1 << 20,
            max_xref_entries: 1 << 20,
            max_object_stream_bytes: 1 << 26,
        },
        cached_objects: 64,
        cached_object_streams: 4,
        max_diagnostics: 100,
        memory_open_limit: 0,
    };
    Document::from_bytes(bytes, &options, "").unwrap()
}

/// The text of each page, its spaces taken as they read.
fn pages(document: &Document) -> Vec<String> {
    (1..=document.page_count().unwrap())
        .map(|n| document.text_page(n, &NoProgress).unwrap().text())
        .map(|t| t.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect()
}

/// A slide with one titled box of red.
fn titled(title: &str) -> Slide {
    let properties = format!("{}{RED}", xfrm(40, 40, 400, 80));
    Slide::with(&shape(2, "<p:ph type=\"title\"/>", &properties, title))
}

const NAMES: [&str; 7] = [
    "Alpha", "Bravo", "Charlie", "Delta", "Echo", "Foxtrot", "Golf",
];

fn deck() -> Builder {
    let mut slides: Vec<Slide> = NAMES.iter().map(|n| titled(n)).collect();
    // Bravo is hidden.
    slides[1].attributes = " show=\"0\"".to_owned();
    Builder::new(slides)
}

fn options(layout: PrintLayout) -> ExportOptions {
    ExportOptions {
        layout,
        ..ExportOptions::default()
    }
}

#[test]
fn a_slide_is_a_page_of_its_size_with_its_text_and_name() {
    let mut deck = deck().open();
    let (width, height) = deck.size();
    let bytes = deck
        .export_pdf(&options(PrintLayout::Slides), &NoProgress)
        .unwrap();
    let document = read(bytes);
    let found = pages(&document);
    let shown = ["Alpha", "Charlie", "Delta", "Echo", "Foxtrot", "Golf"];
    assert_eq!(found, shown);
    let geometry = document.page(1).unwrap().media_box.unwrap();
    assert_eq!(
        (geometry.urx.round(), geometry.ury.round()),
        (width.round(), height.round())
    );
    let titles: Vec<String> = document
        .outline()
        .unwrap()
        .iter()
        .map(|i| i.title.text.clone())
        .collect();
    assert_eq!(titles, shown);
}

#[test]
fn hidden_slides_and_a_range_are_taken_as_asked() {
    let mut deck = deck().open();
    let ids: Vec<SlideId> = deck.slides().map(|s| s.id).collect();
    let asked = ExportOptions {
        slides: Some(vec![ids[2], ids[1], ids[0]]),
        hidden: true,
        ..ExportOptions::default()
    };
    let found = pages(&read(deck.export_pdf(&asked, &NoProgress).unwrap()));
    assert_eq!(found, ["Alpha", "Bravo", "Charlie"]);
    let none = ExportOptions {
        slides: Some(vec![ids[1]]),
        ..ExportOptions::default()
    };
    assert!(matches!(
        deck.export_pdf(&none, &NoProgress),
        Err(PptxError::NothingToExport)
    ));
}

#[test]
fn handout_pages_and_order() {
    let mut deck = deck().open();
    for (per_page, count) in [
        (PerPage::One, 1),
        (PerPage::Two, 2),
        (PerPage::Three, 3),
        (PerPage::Four, 4),
        (PerPage::Six, 6),
        (PerPage::Nine, 9),
    ] {
        let asked = ExportOptions {
            layout: PrintLayout::Handouts(per_page),
            hidden: true,
            frames: true,
            paper: Paper::Letter,
            ..ExportOptions::default()
        };
        let document = read(deck.export_pdf(&asked, &NoProgress).unwrap());
        // Across, then down.
        let expected: Vec<String> = NAMES.chunks(count).map(|c| c.join(" ")).collect();
        assert_eq!(pages(&document), expected, "{per_page:?}");
        let geometry = document.page(1).unwrap().media_box.unwrap();
        assert_eq!((geometry.urx, geometry.ury), (612.0, 792.0));
    }
}

#[test]
fn notes_stand_under_their_slide_and_run_on_when_long() {
    let deck = deck().open();
    let first = deck.slides().next().unwrap().id;
    let long = (1..=90)
        .map(|n| format!("point {n}"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut edit = EditSession::new(deck);
    edit.apply(Op::Slides(SlideOp::SetNotes {
        slide: first,
        text: long,
    }))
    .unwrap();
    let asked = ExportOptions {
        layout: PrintLayout::Notes,
        slides: Some(vec![first]),
        ..ExportOptions::default()
    };
    let written = edit.deck_mut().export_pdf(&asked, &NoProgress).unwrap();
    let found = pages(&read(written));
    assert!(found.len() > 1, "{found:?}");
    assert!(
        found[0].starts_with("Alpha point 1 point 2"),
        "{}",
        found[0]
    );
    assert!(found.last().unwrap().ends_with("point 90"), "{found:?}");
}

#[test]
fn an_outline_lists_titles_with_their_numbers_and_body_text() {
    let mut slides = vec![titled("Alpha"), titled("Bravo")];
    slides[1].shapes.push_str(&shape(
        3,
        "<p:ph type=\"body\" idx=\"1\"/>",
        &xfrm(40, 140, 400, 200),
        "a detail",
    ));
    // A text box is not part of an outline.
    slides[1]
        .shapes
        .push_str(&shape(4, "", &xfrm(40, 360, 400, 60), "aside"));
    let mut deck = Builder::new(slides).open();
    let found = pages(&read(
        deck.export_pdf(&options(PrintLayout::Outline), &NoProgress)
            .unwrap(),
    ));
    assert_eq!(found, ["1 Alpha 2 Bravo a detail"]);
}

#[test]
fn a_slide_becomes_a_picture_of_the_width_asked() {
    let mut deck = deck().open();
    let first = deck.slides().next().unwrap().id;
    let png = deck
        .export_picture(first, 480, PictureFormat::Png, &NoProgress)
        .unwrap();
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    assert_eq!(u32::from_be_bytes(png[16..20].try_into().unwrap()), 480);
    let jpeg = deck
        .export_picture(first, 480, PictureFormat::Jpeg(90), &NoProgress)
        .unwrap();
    assert_eq!(&jpeg[..3], [0xFF, 0xD8, 0xFF]);
    // Greys and frames change the file.
    let grey = ExportOptions {
        grey: true,
        ..ExportOptions::default()
    };
    let plain = deck
        .export_pdf(&ExportOptions::default(), &NoProgress)
        .unwrap();
    let greyed = deck.export_pdf(&grey, &NoProgress).unwrap();
    assert_ne!(plain.len(), greyed.len());
}
