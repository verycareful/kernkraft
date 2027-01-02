// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The style of a table Kern inserts is written into the deck, drawn from
//! there, and goes again with an undo.

#![allow(clippy::unwrap_used)]

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::Path;

use common::{Builder, Slide};
use kernkraft_pptx::{Deck, EditSession, ObjectOp, Op, SlideId};
use kernkraft_scene::Rect;

const SLIDE: SlideId = SlideId(256);
const STYLES: &str = "ppt/tableStyles.xml";
/// The id `InsertTable` names, PowerPoint's Medium Style 2 - Accent 1.
const MEDIUM_2: &str = "{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}";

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

fn insert(edit: &mut EditSession) {
    edit.apply(Op::Object {
        slide: SLIDE,
        op: ObjectOp::InsertTable {
            rows: 3,
            columns: 2,
            at: Rect {
                x: 10.0,
                y: 10.0,
                width: 90.0,
                height: 60.0,
            },
        },
    })
    .unwrap();
}

fn not_drawn(deck: &mut Deck) -> Vec<String> {
    deck.layers(SLIDE).unwrap();
    deck.problems()
        .iter()
        .filter(|p| p.what.starts_with("table style"))
        .map(|p| p.what.clone())
        .collect()
}

fn styles(path: &Path) -> String {
    String::from_utf8(parts(path)[STYLES].clone()).unwrap()
}

#[test]
fn an_inserted_table_is_drawn_in_its_style_and_the_deck_keeps_it() {
    let path = Builder::new(vec![Slide::with("")]).file();
    let mut edit = EditSession::new(
        Deck::open(&path, &Default::default(), &kernkraft_fs::NoProgress).unwrap(),
    );
    insert(&mut edit);
    assert_eq!(not_drawn(edit.deck_mut()), [""; 0]);
    insert(&mut edit);
    edit.save(&[]).unwrap();
    let written = styles(&path);
    assert_eq!(written.matches(MEDIUM_2).count(), 2, "{written}");
    assert_eq!(written.matches("<a:tblStyle ").count(), 1);
    assert!(written.contains("styleName=\"Medium Style 2 - Accent 1\""));
    let rels = String::from_utf8(parts(&path)["ppt/_rels/presentation.xml.rels"].clone()).unwrap();
    assert!(
        rels.contains("/tableStyles\"") && rels.contains("tableStyles.xml"),
        "{rels}"
    );
    let types = String::from_utf8(parts(&path)["[Content_Types].xml"].clone()).unwrap();
    assert!(types.contains("presentationml.tableStyles+xml"));
    let mut again = Deck::open(&path, &Default::default(), &kernkraft_fs::NoProgress).unwrap();
    assert_eq!(not_drawn(&mut again), [""; 0]);
}

#[test]
fn undoing_the_table_leaves_the_deck_as_it_was() {
    let path = Builder::new(vec![Slide::with("")]).file();
    let before = parts(&path);
    let mut edit = EditSession::new(
        Deck::open(&path, &Default::default(), &kernkraft_fs::NoProgress).unwrap(),
    );
    insert(&mut edit);
    edit.undo().unwrap();
    edit.save(&[]).unwrap();
    assert_eq!(parts(&path), before);
}
