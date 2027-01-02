// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Headers, footers, dates and slide numbers.

#![allow(clippy::unwrap_used)]

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use common::{shape, xfrm, Builder, Slide};
use jiff::civil::datetime;
use kernkraft_fs::NoProgress;
use kernkraft_pptx::{
    new_deck, themes, DateText, Deck, EditSession, HeaderFooter, Op, OpenOptions, SlideId, SlideOp,
};

const FIRST: SlideId = SlideId(256);
const SECOND: SlideId = SlideId(257);

fn placeholder(id: u32, kind: &str, index: u32, y: i64) -> String {
    shape(
        id,
        &format!("<p:ph type=\"{kind}\" sz=\"quarter\" idx=\"{index}\"/>"),
        &xfrm(10, y, 200, 20),
        "",
    )
}

/// Two slides over a layout and a master with the three slide placeholders.
fn builder(layout_kind: &str) -> Builder {
    let furniture = placeholder(2, "dt", 10, 500)
        + &placeholder(3, "ftr", 11, 520)
        + &placeholder(4, "sldNum", 12, 540);
    let mut builder = Builder::new(vec![Slide::with(&shape(9, "", "", "")), Slide::with("")]);
    builder.layout = furniture.clone();
    builder.master = furniture;
    builder.layout_kind = layout_kind.to_owned();
    builder
}

fn options() -> OpenOptions {
    OpenOptions {
        now: Some(datetime(2026, 3, 4, 5, 6, 7, 0)),
        ..OpenOptions::default()
    }
}

fn session(builder: &Builder) -> EditSession {
    EditSession::new(builder.open_with(&options()))
}

fn everything() -> HeaderFooter {
    HeaderFooter {
        header: None,
        date: Some(DateText::Auto {
            format: "datetime1".to_owned(),
        }),
        number: true,
        footer: Some("Physics 101".to_owned()),
        hide_on_title: false,
    }
}

fn set(edit: &mut EditSession, slides: &[SlideId], settings: HeaderFooter) {
    edit.apply(Op::Slides(SlideOp::SetHeaderFooter {
        slides: slides.to_vec(),
        settings,
    }))
    .unwrap();
}

/// The words of each layer of a slide.
fn words(edit: &mut EditSession, slide: SlideId) -> Vec<String> {
    let drawing = edit.deck_mut().layers(slide).unwrap();
    drawing
        .texts
        .iter()
        .map(|t| {
            t.lines
                .iter()
                .map(|l| l.text.trim())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect()
}

fn parts(path: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut zip = zip::ZipArchive::new(fs::File::open(path).unwrap()).unwrap();
    (0..zip.len())
        .map(|at| {
            let mut entry = zip.by_index(at).unwrap();
            let mut data = Vec::new();
            entry.read_to_end(&mut data).unwrap();
            (entry.name().unwrap().into_owned(), data)
        })
        .collect()
}

fn saved(edit: &mut EditSession, name: &str) -> PathBuf {
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("furniture-{}-{name}.pptx", std::process::id()));
    edit.save_copy(&path, true, &[]).unwrap();
    path
}

fn text(parts: &BTreeMap<String, Vec<u8>>, name: &str) -> String {
    String::from_utf8(parts[name].clone()).unwrap()
}

#[test]
fn what_is_applied_to_all_shows_on_every_slide() {
    let mut edit = session(&builder("obj"));
    set(&mut edit, &[], everything());
    assert_eq!(words(&mut edit, FIRST), ["3/4/2026", "Physics 101", "1"]);
    assert_eq!(words(&mut edit, SECOND), ["3/4/2026", "Physics 101", "2"]);
    assert_eq!(edit.deck().header_footer(SECOND).unwrap(), everything());
    let written = parts(&saved(&mut edit, "all"));
    let slide = text(&written, "ppt/slides/slide2.xml");
    assert!(slide.contains("type=\"slidenum\""), "{slide}");
    assert!(slide.contains("type=\"datetime1\""), "{slide}");
    let master = text(&written, "ppt/slideMasters/slideMaster1.xml");
    assert!(master.contains("<p:hf hdr=\"0\"/>"), "{master}");
}

#[test]
fn a_new_slide_takes_what_was_applied_to_all() {
    let mut edit = session(&builder("obj"));
    set(&mut edit, &[], everything());
    let layout = edit.deck().layouts().unwrap()[0].id.clone();
    let changed = edit
        .apply(Op::Slides(SlideOp::Add { at: 2, layout }))
        .unwrap();
    let new = changed.slides[0];
    assert_eq!(words(&mut edit, new), ["3/4/2026", "Physics 101", "3"]);
}

#[test]
fn one_slide_is_changed_alone() {
    let mut edit = session(&builder("obj"));
    set(&mut edit, &[SECOND], everything());
    assert!(words(&mut edit, FIRST).is_empty());
    assert_eq!(words(&mut edit, SECOND).len(), 3);
    let fixed = HeaderFooter {
        date: Some(DateText::Fixed {
            text: "Spring".to_owned(),
        }),
        ..HeaderFooter::default()
    };
    set(&mut edit, &[SECOND], fixed.clone());
    assert_eq!(words(&mut edit, SECOND), ["Spring"]);
    assert_eq!(edit.deck().header_footer(SECOND).unwrap(), fixed);
}

#[test]
fn title_slides_can_show_none() {
    let mut edit = session(&builder("title"));
    set(
        &mut edit,
        &[],
        HeaderFooter {
            hide_on_title: true,
            ..everything()
        },
    );
    assert!(words(&mut edit, FIRST).is_empty());
    assert!(edit.deck().header_footer(FIRST).unwrap().hide_on_title);
    let written = parts(&saved(&mut edit, "titles"));
    let presentation = text(&written, "ppt/presentation.xml");
    assert!(
        presentation.contains("showSpecialPlsOnTitleSld=\"0\""),
        "{presentation}"
    );
}

#[test]
fn a_deck_kern_makes_takes_them_on_every_layout() {
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("furniture-{}-new.pptx", std::process::id()));
    let _ = fs::remove_file(&path);
    new_deck(themes()[0].name, 960.0, 540.0, &path).unwrap();
    let mut edit = EditSession::new(Deck::open(&path, &options(), &NoProgress).unwrap());
    let layouts: Vec<String> = edit
        .deck()
        .layouts()
        .unwrap()
        .into_iter()
        .map(|l| l.id)
        .collect();
    for (at, layout) in layouts.iter().enumerate() {
        edit.apply(Op::Slides(SlideOp::Add {
            at: at + 1,
            layout: layout.clone(),
        }))
        .unwrap();
    }
    set(&mut edit, &[], everything());
    let slides: Vec<SlideId> = edit.deck().slides().map(|s| s.id).collect();
    for slide in slides {
        assert_eq!(
            edit.deck().header_footer(slide).unwrap(),
            everything(),
            "{slide:?}"
        );
    }
}

#[test]
fn a_date_field_must_be_one_powerpoint_knows() {
    let mut edit = session(&builder("obj"));
    let bad = Op::Slides(SlideOp::SetHeaderFooter {
        slides: Vec::new(),
        settings: HeaderFooter {
            date: Some(DateText::Auto {
                format: "slidenum".to_owned(),
            }),
            ..HeaderFooter::default()
        },
    });
    assert!(edit.apply(bad).is_err());
    assert!(!edit.is_modified());
}

#[test]
fn notes_pages_take_a_header_and_the_rest() {
    let mut edit = session(&builder("obj"));
    edit.apply(Op::Slides(SlideOp::SetNotes {
        slide: FIRST,
        text: "Say hello.".to_owned(),
    }))
    .unwrap();
    let settings = HeaderFooter {
        header: Some("Handout".to_owned()),
        number: true,
        ..HeaderFooter::default()
    };
    edit.apply(Op::Slides(SlideOp::SetNotesHeaderFooter {
        settings: settings.clone(),
    }))
    .unwrap();
    assert_eq!(edit.deck().notes_header_footer().unwrap(), settings);
    // A page of notes made after takes the same.
    edit.apply(Op::Slides(SlideOp::SetNotes {
        slide: SECOND,
        text: "Say goodbye.".to_owned(),
    }))
    .unwrap();
    let written = parts(&saved(&mut edit, "notes"));
    for name in [
        "ppt/notesSlides/notesSlide1.xml",
        "ppt/notesSlides/notesSlide2.xml",
    ] {
        let page = text(&written, name);
        assert!(page.contains("type=\"hdr\""), "{page}");
        assert!(page.contains("Handout"), "{page}");
        assert!(page.contains("type=\"slidenum\""), "{page}");
        assert!(!page.contains("type=\"ftr\""), "{page}");
    }
    assert_eq!(edit.deck().notes(SECOND).unwrap(), "Say goodbye.");
}

#[test]
fn undoing_leaves_the_deck_as_read() {
    let builder = builder("obj");
    let mut edit = session(&builder);
    let original = parts(&builder.file());
    set(&mut edit, &[], everything());
    edit.apply(Op::Slides(SlideOp::SetNotesHeaderFooter {
        settings: everything(),
    }))
    .unwrap();
    while edit.undo().is_some() {}
    let written = parts(&saved(&mut edit, "undone"));
    assert_eq!(
        written.keys().collect::<Vec<_>>(),
        original.keys().collect::<Vec<_>>()
    );
    for (name, data) in &original {
        assert_eq!(&written[name], data, "{name}");
    }
    let _ = Deck::open(&saved(&mut edit, "again"), &options(), &NoProgress).unwrap();
}
