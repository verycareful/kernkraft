// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

#![allow(clippy::unwrap_used)]

mod common;

use common::{shape, Builder, Slide};
use kernkraft_fs::NoProgress;
use kernkraft_pptx::{Deck, OpenOptions, PptxError, SlideId};

fn titled(title: &str) -> String {
    shape(2, "<p:ph type=\"title\"/>", "", title)
}

#[test]
fn slides_are_listed_with_their_titles_and_which_are_hidden() {
    let mut hidden = Slide::with(&titled("Second"));
    hidden.attributes = "show=\"0\"".to_owned();
    let deck = Builder::new(vec![Slide::with(&titled("First")), hidden]).open();
    let slides: Vec<_> = deck
        .slides()
        .map(|s| (s.id, s.name.clone(), s.hidden))
        .collect();
    assert_eq!(
        slides,
        [
            (SlideId(256), "First".to_owned(), false),
            (SlideId(257), "Second".to_owned(), true)
        ]
    );
    assert_eq!(deck.size(), (720.0, 540.0));
    assert!(deck.problems().is_empty());
}

#[test]
fn sections_and_notes_are_read() {
    let mut slide = Slide::with("");
    slide.rels.push((
        "rId9".to_owned(),
        "notesSlide".to_owned(),
        "../notesSlides/notesSlide1.xml".to_owned(),
    ));
    let mut builder = Builder::new(vec![slide]);
    builder.presentation_extra = "<p:extLst><p:ext uri=\"{521415D9-36F7-43E2-AB2F-B90AF26B5E84}\">\
        <p14:sectionLst xmlns:p14=\"http://schemas.microsoft.com/office/powerpoint/2010/main\">\
        <p14:section name=\"Intro\"><p14:sldIdLst><p14:sldId id=\"256\"/></p14:sldIdLst></p14:section>\
        </p14:sectionLst></p:ext></p:extLst>"
        .to_owned();
    let body = shape(2, "<p:ph type=\"body\" idx=\"1\"/>", "", "Say this");
    builder.parts.push((
        "ppt/notesSlides/notesSlide1.xml".to_owned(),
        format!(
            "<p:notes xmlns:a=\"{}\" xmlns:p=\"{}\"><p:cSld>{}</p:cSld></p:notes>",
            common::A,
            common::P,
            common::tree(&body)
        )
        .into_bytes(),
    ));
    let deck = builder.open();
    assert_eq!(deck.sections().len(), 1);
    assert_eq!(deck.sections()[0].name, "Intro");
    assert_eq!(deck.sections()[0].slides, [SlideId(256)]);
    assert_eq!(deck.notes(SlideId(256)).unwrap(), "Say this");
    assert!(matches!(deck.notes(SlideId(9)), Err(PptxError::NoSlide(9))));
}

#[test]
fn a_package_that_is_no_presentation_is_refused() {
    let mut out = std::io::Cursor::new(Vec::new());
    {
        use std::io::Write;
        let mut zip = zip::ZipWriter::new(&mut out);
        zip.start_file(
            "[Content_Types].xml",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        zip.write_all(
            b"<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"/>",
        )
        .unwrap();
        zip.finish().unwrap();
    }
    let path = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("empty.pptx");
    std::fs::write(&path, out.into_inner()).unwrap();
    let opened = Deck::open(&path, &OpenOptions::default(), &NoProgress);
    assert!(matches!(opened, Err(PptxError::NotAPresentation)));
}
