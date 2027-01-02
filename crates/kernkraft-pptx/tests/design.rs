// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Masters, layouts and themes.

#![allow(clippy::unwrap_used)]

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use common::{shape, xfrm, Builder, Slide, RED};
use kernkraft_fs::NoProgress;
use kernkraft_pptx::{
    new_deck, themes, Deck, DesignOp, EditSession, InkPoint, ObjectOp, Op, OpenOptions, SlideId,
    SlideOp,
};

const FIRST: SlideId = SlideId(256);
const SECOND: SlideId = SlideId(257);
const MASTER: u32 = 2_147_483_648;
const LAYOUT: u32 = 2_147_483_649;
const SPARE: u32 = 2_147_483_650;

fn builder() -> Builder {
    let accent = "<a:solidFill><a:schemeClr val=\"accent1\"/></a:solidFill>";
    let square = |id| shape(id, "", &format!("{}{accent}", xfrm(10, 10, 40, 40)), "");
    let title = shape(
        2,
        "<p:ph type=\"title\"/>",
        &xfrm(20, 20, 400, 60),
        "Master title",
    );
    let mut builder = Builder::new(vec![Slide::with(&square(9)), Slide::with("")]);
    builder.master = title + &shape(3, "", &format!("{}{RED}", xfrm(500, 400, 30, 30)), "");
    builder.layout = shape(2, "<p:ph type=\"title\"/>", "", "Layout title");
    builder.more_layouts = vec![("Spare".to_owned(), String::new())];
    builder
}

fn session(builder: &Builder) -> EditSession {
    EditSession::new(builder.open_with(&OpenOptions::default()))
}

fn design(edit: &mut EditSession, op: DesignOp) -> kernkraft_pptx::Changed {
    edit.apply(Op::Design { op }).unwrap()
}

fn layouts(edit: &EditSession) -> Vec<String> {
    edit.deck().design().unwrap()[0]
        .layouts
        .iter()
        .map(|l| l.name.clone())
        .collect()
}

/// The words of each layer of a page.
fn words(edit: &mut EditSession, page: SlideId) -> Vec<String> {
    let drawing = edit.deck_mut().layers(page).unwrap();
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

fn temp(name: &str) -> PathBuf {
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("design-{}-{name}.pptx", std::process::id()));
    let _ = fs::remove_file(&path);
    path
}

fn saved(edit: &mut EditSession, name: &str) -> PathBuf {
    let path = temp(name);
    edit.save_copy(&path, true, &[]).unwrap();
    path
}

fn reopened(edit: &mut EditSession, name: &str) -> EditSession {
    let path = saved(edit, name);
    EditSession::new(Deck::open(&path, &OpenOptions::default(), &NoProgress).unwrap())
}

#[test]
fn a_master_and_a_layout_are_drawn_as_pages() {
    let mut edit = session(&builder());
    let pages = edit.deck().design().unwrap();
    assert_eq!(pages[0].page, MASTER);
    assert_eq!(pages[0].colours["accent1"], "00FF00");
    assert_eq!(pages[0].heading, "Carlito");
    assert_eq!(pages[0].layouts[0].page, LAYOUT);
    assert_eq!(pages[0].layouts[0].slides, [256, 257]);
    assert!(pages[0].layouts[1].slides.is_empty());
    // A layout shows the master's shapes and its own placeholders; the
    // master its own.
    assert_eq!(words(&mut edit, SlideId(LAYOUT)), ["Layout title"]);
    assert_eq!(words(&mut edit, SlideId(MASTER)), ["Master title"]);
    let drawn = edit.deck_mut().layers(SlideId(LAYOUT)).unwrap();
    assert_eq!(drawn.layers.len(), 3);
}

#[test]
fn a_layout_takes_the_operations_a_slide_does() {
    let mut edit = session(&builder());
    let before = edit.deck_mut().layers(FIRST).unwrap().layers.len();
    let changed = edit
        .apply(Op::Object {
            slide: SlideId(LAYOUT),
            op: ObjectOp::Delete { shapes: vec![2] },
        })
        .unwrap();
    assert!(words(&mut edit, SlideId(LAYOUT)).is_empty());
    assert!(changed.slides.contains(&FIRST) && changed.slides.contains(&SECOND));
    let changed = edit
        .apply(Op::Object {
            slide: SlideId(MASTER),
            op: ObjectOp::Delete { shapes: vec![3] },
        })
        .unwrap();
    assert!(changed.slides.contains(&FIRST));
    assert!(changed.slides.contains(&SlideId(SPARE)));
    assert_eq!(
        edit.deck_mut().layers(FIRST).unwrap().layers.len(),
        before - 1
    );
}

#[test]
fn changing_a_theme_colour_marks_every_slide_using_it() {
    let mut edit = session(&builder());
    let changed = design(
        &mut edit,
        DesignOp::SetColours {
            master: MASTER,
            colours: BTreeMap::from([("accent1".to_owned(), "123456".to_owned())]),
        },
    );
    assert!(changed.design);
    for page in [FIRST, SECOND, SlideId(MASTER), SlideId(LAYOUT)] {
        assert!(changed.slides.contains(&page), "{page:?}");
    }
    assert_eq!(
        edit.deck().design().unwrap()[0].colours["accent1"],
        "123456"
    );
    let again = reopened(&mut edit, "colour");
    assert_eq!(
        again.deck().design().unwrap()[0].colours["accent1"],
        "123456"
    );
    assert!(edit
        .apply(Op::Design {
            op: DesignOp::SetColours {
                master: MASTER,
                colours: BTreeMap::from([("accent9".to_owned(), "123456".to_owned())]),
            },
        })
        .is_err());
}

#[test]
fn theme_fonts_change() {
    let mut edit = session(&builder());
    design(
        &mut edit,
        DesignOp::SetFonts {
            master: MASTER,
            heading: Some("Caladea".to_owned()),
            body: None,
        },
    );
    let pages = edit.deck().design().unwrap();
    assert_eq!(
        (pages[0].heading.as_str(), pages[0].body.as_str()),
        ("Caladea", "Carlito")
    );
}

#[test]
fn a_layout_in_use_is_not_deleted() {
    let mut edit = session(&builder());
    let delete = |page| Op::Design {
        op: DesignOp::Delete { page },
    };
    assert!(edit.apply(delete(LAYOUT)).is_err());
    assert!(edit.apply(delete(MASTER)).is_err());
    assert!(!edit.is_modified());
    edit.apply(delete(SPARE)).unwrap();
    assert_eq!(layouts(&edit), [""]);
    assert!(edit.deck_mut().layers(SlideId(SPARE)).is_err());
    let written = parts(&saved(&mut edit, "deleted"));
    assert!(!written.contains_key("ppt/slideLayouts/slideLayout2.xml"));
}

#[test]
fn layouts_are_added_copied_and_renamed() {
    let mut edit = session(&builder());
    design(
        &mut edit,
        DesignOp::AddLayout {
            master: MASTER,
            name: "Blank & new".to_owned(),
            like: None,
        },
    );
    design(
        &mut edit,
        DesignOp::AddLayout {
            master: MASTER,
            name: "Copy".to_owned(),
            like: Some(LAYOUT),
        },
    );
    assert_eq!(layouts(&edit), ["", "Spare", "Blank & new", "Copy"]);
    let pages = edit.deck().design().unwrap();
    let new = pages[0].layouts[2].page;
    design(
        &mut edit,
        DesignOp::Rename {
            page: new,
            name: "Mine".to_owned(),
        },
    );
    design(
        &mut edit,
        DesignOp::Rename {
            page: MASTER,
            name: "Lecture".to_owned(),
        },
    );
    design(
        &mut edit,
        DesignOp::AddPlaceholder {
            page: new,
            kind: "body".to_owned(),
            x: 40.0,
            y: 100.0,
            width: 300.0,
            height: 200.0,
        },
    );
    assert!(words(&mut edit, SlideId(new))
        .iter()
        .any(|w| w == "Click to edit text styles"));
    let layout = edit.deck().design().unwrap()[0].layouts[2].layout.clone();
    let added = edit
        .apply(Op::Slides(SlideOp::Add { at: 2, layout }))
        .unwrap()
        .slides[0];
    assert_eq!(edit.deck().objects(added).unwrap().len(), 2);
    let again = reopened(&mut edit, "added");
    assert_eq!(layouts(&again), ["", "Spare", "Mine", "Copy"]);
    assert_eq!(again.deck().design().unwrap()[0].name, "Lecture");
}

#[test]
fn a_master_is_copied_and_deleted() {
    let mut edit = session(&builder());
    design(&mut edit, DesignOp::AddMaster { like: MASTER });
    let pages = edit.deck().design().unwrap();
    assert_eq!(pages.len(), 2);
    assert_eq!(pages[1].layouts.len(), 2);
    let second = pages[1].page;
    let mut ids: Vec<u32> = pages
        .iter()
        .flat_map(|m| std::iter::once(m.page).chain(m.layouts.iter().map(|l| l.page)))
        .collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), 6);
    // Its theme is its own.
    design(
        &mut edit,
        DesignOp::SetColours {
            master: second,
            colours: BTreeMap::from([("accent1".to_owned(), "654321".to_owned())]),
        },
    );
    let mut again = reopened(&mut edit, "masters");
    let pages = again.deck().design().unwrap();
    assert_eq!(pages[0].colours["accent1"], "00FF00");
    assert_eq!(pages[1].colours["accent1"], "654321");
    design(
        &mut again,
        DesignOp::Delete {
            page: pages[1].page,
        },
    );
    assert_eq!(again.deck().design().unwrap().len(), 1);
    assert_eq!(
        reopened(&mut again, "one").deck().design().unwrap().len(),
        1
    );
}

#[test]
fn another_theme_is_applied() {
    let mut edit = session(&builder());
    let dark = themes().iter().find(|t| t.dark).unwrap();
    design(
        &mut edit,
        DesignOp::ApplyTheme {
            master: MASTER,
            name: dark.name.to_owned(),
        },
    );
    let pages = edit.deck().design().unwrap();
    assert_eq!(pages[0].name, dark.name);
    assert_eq!(pages[0].heading, dark.fonts[0]);

    let file = temp("theme-source");
    let light = themes().iter().find(|t| !t.dark).unwrap();
    new_deck(light.name, 960.0, 540.0, &file).unwrap();
    design(
        &mut edit,
        DesignOp::ApplyThemeFile {
            master: MASTER,
            path: file,
        },
    );
    let pages = edit.deck().design().unwrap();
    assert_eq!(pages[0].name, light.name);
    assert_eq!(
        pages[0].colours["accent1"],
        format!("{:06X}", light.colours[4])
    );
    let written = parts(&saved(&mut edit, "applied"));
    let master = String::from_utf8(written["ppt/slideMasters/slideMaster1.xml"].clone()).unwrap();
    assert!(master.contains("bg1=\"lt1\""), "{master}");
}

#[test]
fn ink_drawn_on_a_layout_is_saved_with_its_picture() {
    let mut edit = session(&builder());
    edit.apply(Op::Object {
        slide: SlideId(LAYOUT),
        op: ObjectOp::AddStroke {
            points: [(10.0, 10.0), (80.0, 60.0)]
                .map(|(x, y)| InkPoint {
                    x,
                    y,
                    pressure: None,
                })
                .to_vec(),
            colour: "000000".to_owned(),
            width: 3.0,
            highlighter: false,
        },
    })
    .unwrap();
    let written = parts(&saved(&mut edit, "ink"));
    let layout = String::from_utf8(written["ppt/slideLayouts/slideLayout1.xml"].clone()).unwrap();
    assert!(!layout.contains("r:embed=\"\""), "{layout}");
}

#[test]
fn a_layout_is_no_slide() {
    let mut edit = session(&builder());
    let page = SlideId(LAYOUT);
    for op in [
        SlideOp::Delete { slides: vec![page] },
        SlideOp::SetNotes {
            slide: page,
            text: "no".to_owned(),
        },
    ] {
        assert!(edit.apply(Op::Slides(op)).is_err());
    }
}

#[test]
fn undoing_design_changes_leaves_the_deck_as_read() {
    let builder = builder();
    let mut edit = session(&builder);
    let original = parts(&builder.file());
    for op in [
        DesignOp::AddLayout {
            master: MASTER,
            name: "New".to_owned(),
            like: None,
        },
        DesignOp::AddMaster { like: MASTER },
        DesignOp::SetColours {
            master: MASTER,
            colours: BTreeMap::from([("dk1".to_owned(), "111111".to_owned())]),
        },
        DesignOp::Delete { page: SPARE },
    ] {
        design(&mut edit, op);
    }
    while edit.undo().is_some() {}
    let written = parts(&saved(&mut edit, "undone"));
    assert_eq!(
        written.keys().collect::<Vec<_>>(),
        original.keys().collect::<Vec<_>>()
    );
    for (name, data) in &original {
        assert_eq!(&written[name], data, "{name}");
    }
}
