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

const MASTER_NAMESPACES: &str =
    "xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
    xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\" \
    xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"";
const MAP: &str = "<p:clrMap bg1=\"lt1\" tx1=\"dk1\" bg2=\"lt2\" tx2=\"dk2\" accent1=\"accent1\" accent2=\"accent2\" \
    accent3=\"accent3\" accent4=\"accent4\" accent5=\"accent5\" accent6=\"accent6\" hlink=\"hlink\" folHlink=\"folHlink\"/>";

/// A box at a place of the notes page, in points, holding one paragraph.
fn held(id: u32, ph: &str, place: [i64; 4], paragraph: &str) -> String {
    let [x, y, cx, cy] = place;
    format!(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"Shape {id}\"/><p:cNvSpPr/><p:nvPr>{ph}</p:nvPr></p:nvSpPr>\
         <p:spPr>{}</p:spPr><p:txBody><a:bodyPr/><a:p>{paragraph}</a:p></p:txBody></p:sp>",
        xfrm(x, y, cx, cy)
    )
}

fn words(text: &str) -> String {
    format!("<a:r><a:t>{text}</a:t></a:r>")
}

const NUMBER: &str =
    "<a:fld id=\"{8D2C4B1A-3F6E-4A90-B7D5-1C9E0F2A6B73}\" type=\"slidenum\"><a:t>0</a:t></a:fld>";

/// The shapes both masters have, as PowerPoint places them: a box of the
/// master's own, a header, a footer and the page number; `hf` keeps the footer
/// off.
fn master_part(kind: &str, masthead: &str, more: &str) -> Vec<u8> {
    let shapes = [
        held(2, "", [200, 4, 200, 30], &words(masthead)),
        held(
            3,
            "<p:ph type=\"hdr\"/>",
            [0, 0, 180, 36],
            &words("Running head"),
        ),
        // Its `idx` is the one a notes slide gives its notes.
        held(
            8,
            "<p:ph type=\"dt\" idx=\"1\"/>",
            [360, 0, 180, 36],
            &words("Today"),
        ),
        held(
            4,
            "<p:ph type=\"ftr\" idx=\"4\"/>",
            [0, 684, 180, 36],
            &words("Foot note"),
        ),
        held(
            5,
            "<p:ph type=\"sldNum\" idx=\"5\"/>",
            [360, 684, 180, 36],
            NUMBER,
        ),
    ]
    .concat();
    format!(
        "<p:{kind} {MASTER_NAMESPACES}><p:cSld>{}</p:cSld>{MAP}<p:hf ftr=\"0\" dt=\"0\"/></p:{kind}>",
        common::tree(&format!("{shapes}{more}"))
    )
    .into_bytes()
}

fn relationships(list: &[(&str, &str)]) -> Vec<u8> {
    let body: String = (1..)
        .zip(list)
        .map(|(n, (kind, target))| {
            format!(
                "<Relationship Id=\"rId{n}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/{kind}\" Target=\"{target}\"/>"
            )
        })
        .collect();
    format!("<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{body}</Relationships>").into_bytes()
}

/// Two slides, the first with `notes` as its notes' paragraphs, a notes master
/// and a handout master.
fn mastered(notes: &str) -> Builder {
    let mut slides = vec![titled("Alpha"), titled("Bravo")];
    slides[0].rels.push((
        "rId2".to_owned(),
        "notesSlide".to_owned(),
        "../notesSlides/notesSlide1.xml".to_owned(),
    ));
    let mut builder = Builder::new(slides);
    for (id, kind, target) in [
        ("rId90", "notesMaster", "notesMasters/notesMaster1.xml"),
        (
            "rId91",
            "handoutMaster",
            "handoutMasters/handoutMaster1.xml",
        ),
    ] {
        builder
            .presentation_rels
            .push((id.to_owned(), kind.to_owned(), target.to_owned()));
    }
    builder.presentation_extra = "<p:notesSz cx=\"6858000\" cy=\"9144000\"/>".to_owned();
    let boxes = format!(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"6\" name=\"Image\"/><p:cNvSpPr/><p:nvPr><p:ph type=\"sldImg\" idx=\"2\"/></p:nvPr></p:nvSpPr>\
         <p:spPr>{}</p:spPr></p:sp>{}",
        xfrm(54, 90, 432, 243),
        held(7, "<p:ph type=\"body\" idx=\"3\"/>", [54, 346, 432, 283], "")
    );
    let page = format!(
        "<p:notes {MASTER_NAMESPACES}><p:cSld>{}</p:cSld></p:notes>",
        common::tree(&format!(
            "<p:sp><p:nvSpPr><p:cNvPr id=\"2\" name=\"Image\"/><p:cNvSpPr/><p:nvPr><p:ph type=\"sldImg\"/></p:nvPr></p:nvSpPr><p:spPr/></p:sp>\
             <p:sp><p:nvSpPr><p:cNvPr id=\"3\" name=\"Notes\"/><p:cNvSpPr/><p:nvPr><p:ph type=\"body\" idx=\"1\"/></p:nvPr></p:nvSpPr><p:spPr/>\
             <p:txBody><a:bodyPr/>{notes}</p:txBody></p:sp>\
             <p:sp><p:nvSpPr><p:cNvPr id=\"4\" name=\"Number\"/><p:cNvSpPr/><p:nvPr><p:ph type=\"sldNum\" idx=\"5\"/></p:nvPr></p:nvSpPr><p:spPr/>\
             <p:txBody><a:bodyPr/><a:p>{NUMBER}</a:p></p:txBody></p:sp>"
        ))
    );
    let theme = [("theme", "../theme/theme1.xml")];
    builder.parts = vec![
        (
            "ppt/notesMasters/notesMaster1.xml".to_owned(),
            master_part("notesMaster", "Masthead", &boxes),
        ),
        (
            "ppt/notesMasters/_rels/notesMaster1.xml.rels".to_owned(),
            relationships(&theme),
        ),
        (
            "ppt/handoutMasters/handoutMaster1.xml".to_owned(),
            master_part("handoutMaster", "Sheet head", ""),
        ),
        (
            "ppt/handoutMasters/_rels/handoutMaster1.xml.rels".to_owned(),
            relationships(&theme),
        ),
        (
            "ppt/notesSlides/notesSlide1.xml".to_owned(),
            page.into_bytes(),
        ),
        (
            "ppt/notesSlides/_rels/notesSlide1.xml.rels".to_owned(),
            relationships(&[
                ("notesMaster", "../notesMasters/notesMaster1.xml"),
                ("slide", "../slides/slide1.xml"),
            ]),
        ),
    ];
    builder
}

fn numbered(count: u32, size: u32) -> String {
    (1..=count)
        .map(|n| format!("<a:p><a:r><a:rPr sz=\"{size}\"/><a:t>point {n}.</a:t></a:r></a:p>"))
        .collect()
}

fn printed(builder: &Builder, layout: PrintLayout) -> Vec<String> {
    let mut deck = builder.open();
    let bytes = deck.export_pdf(&options(layout), &NoProgress).unwrap();
    assert!(deck.problems().is_empty(), "{:?}", deck.problems());
    pages(&read(bytes))
}

#[test]
fn a_notes_page_is_laid_out_by_the_notes_master() {
    let found = printed(&mastered(&numbered(2, 1200)), PrintLayout::Notes);
    assert_eq!(found.len(), 2, "{found:?}");
    // The page of a slide with notes shows what its notes slide holds, over
    // the master's own shapes.
    for part in ["Masthead", "Alpha", "point 1.", "point 2.", "1"] {
        assert!(found[0].contains(part), "{part}: {}", found[0]);
    }
    assert!(!found[0].contains("Running head"), "{}", found[0]);
    assert!(!found[0].contains("Foot note"), "{}", found[0]);
    // A slide with none shows what the master's `hf` asks for.
    for part in ["Masthead", "Running head", "Bravo", "2"] {
        assert!(found[1].contains(part), "{part}: {}", found[1]);
    }
    assert!(!found[1].contains("Foot note"), "{}", found[1]);
    assert!(!found[1].contains("point"), "{}", found[1]);
}

#[test]
fn notes_keep_their_size_and_run_on_without_losing_a_line() {
    // Fifteen lines of 12 points stand in the master's box; of 40 they do
    // not.
    let small = printed(&mastered(&numbered(15, 1200)), PrintLayout::Notes);
    assert_eq!(small.len(), 2, "{small:?}");
    let large = printed(&mastered(&numbered(15, 4000)), PrintLayout::Notes);
    assert!(large.len() > 2, "{large:?}");
    let all = large[..large.len() - 1].join(" ");
    for n in 1..=15 {
        let line = format!("point {n}.");
        assert_eq!(all.matches(&line).count(), 1, "{line} in {large:?}");
    }
}

#[test]
fn a_handout_sheet_takes_the_handout_masters_furniture() {
    let found = printed(
        &mastered(&numbered(1, 1200)),
        PrintLayout::Handouts(PerPage::One),
    );
    assert_eq!(found.len(), 2, "{found:?}");
    for (page, (title, number)) in found.iter().zip([("Alpha", "1"), ("Bravo", "2")]) {
        for part in ["Sheet head", "Running head", title, number] {
            assert!(page.contains(part), "{part}: {page}");
        }
        assert!(!page.contains("Foot note"), "{page}");
    }
}
