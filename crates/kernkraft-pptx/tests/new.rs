// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! New decks from Kern's own themes.

#![allow(clippy::unwrap_used)]

use std::collections::BTreeSet;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

use kernkraft_fs::NoProgress;
use kernkraft_pptx::{new_deck, themes, Deck, EditSession, ObjectOp, Op, OpenOptions};

fn path(name: &str) -> PathBuf {
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("new-{name}.pptx"));
    let _ = fs::remove_file(&path);
    path
}

#[test]
fn there_are_eight_themes_of_different_names_and_looks() {
    let names: BTreeSet<&str> = themes().iter().map(|t| t.name).collect();
    let looks: BTreeSet<_> = themes().iter().map(|t| (t.colours, t.fonts)).collect();
    assert_eq!((names.len(), looks.len()), (8, 8));
}

#[test]
fn every_theme_makes_a_deck_of_one_title_slide_and_the_eleven_layouts() {
    // ECMA-376 Part 1, `ST_SlideLayoutType`, for PowerPoint's usual eleven.
    let kinds = [
        "title",
        "obj",
        "secHead",
        "twoObj",
        "twoTxTwoObj",
        "titleOnly",
        "blank",
        "objTx",
        "picTx",
        "vertTx",
        "vertTitleAndTx",
    ];
    for theme in themes() {
        let path = path(theme.name);
        new_deck(theme.name, 960.0, 540.0, &path).unwrap();
        let mut deck = Deck::open(&path, &OpenOptions::default(), &NoProgress).unwrap();
        assert_eq!(deck.size(), (960.0, 540.0));
        let held: Vec<String> = deck
            .layouts()
            .unwrap()
            .into_iter()
            .map(|l| l.kind)
            .collect();
        assert_eq!(held, kinds);
        let slides: Vec<_> = deck.slides().map(|s| s.id).collect();
        assert_eq!(slides.len(), 1);
        deck.layers(slides[0]).unwrap();
        assert_eq!(deck.problems(), [], "{}", theme.name);
    }
}

#[test]
fn a_new_deck_never_replaces_a_file_and_refuses_what_it_cannot_make() {
    let path = path("refused");
    let theme = themes()[0].name;
    assert!(new_deck("no such theme", 960.0, 540.0, &path).is_err());
    assert!(new_deck(theme, 1.0, 540.0, &path).is_err());
    assert!(!path.exists());
    fs::write(&path, b"mine").unwrap();
    assert!(new_deck(theme, 960.0, 540.0, &path).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"mine");
}

/// The folder holding ECMA-376 Part 4's transitional XML schemas
/// (`OfficeOpenXML-XMLSchema-Transitional.zip`, unpacked). The repository does
/// not hold them.
const SCHEMAS: &str = "KERN_ECMA376_SCHEMA_DIR";
/// The namespaces checked, and the schema that declares each one's roots.
const CHECKED: [(&str, &str); 2] = [
    (
        "http://schemas.openxmlformats.org/presentationml/2006/main",
        "pml.xsd",
    ),
    (
        "http://schemas.openxmlformats.org/drawingml/2006/main",
        "dml-main.xsd",
    ),
];

/// The schema for a part, by the namespace its root element is declared in.
fn schema_for(xml: &str) -> Option<&'static str> {
    let start = xml.find("?>").map_or(0, |at| at + 2);
    let root = &xml[start..];
    let root = &root[root.find('<')? + 1..];
    let tag = &root[..root.find('>')?];
    let prefix = tag.split([' ', ':']).next()?;
    CHECKED
        .iter()
        .find(|(namespace, _)| tag.contains(&format!("xmlns:{prefix}=\"{namespace}\"")))
        .map(|(_, schema)| *schema)
}

/// Validates every presentation and drawing part of the deck at `path` with
/// xmllint, and gives how many it checked.
fn validate(path: &Path, schemas: &Path) -> usize {
    let mut zip = zip::ZipArchive::new(fs::File::open(path).unwrap()).unwrap();
    let mut checked = 0;
    for at in 0..zip.len() {
        let mut entry = zip.by_index(at).unwrap();
        let name = entry.name().unwrap().into_owned();
        let mut text = String::new();
        if !name.ends_with(".xml") || entry.read_to_string(&mut text).is_err() {
            continue;
        }
        let Some(schema) = schema_for(&text) else {
            continue;
        };
        let part = path.with_extension("part.xml");
        fs::write(&part, &text).unwrap();
        let out = Command::new("xmllint")
            .args(["--noout", "--nonet", "--schema"])
            .arg(schemas.join(schema))
            .arg(&part)
            .output()
            .unwrap_or_else(|e| panic!("xmllint (libxml2) does not run: {e}"));
        assert!(
            out.status.success(),
            "{name}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        checked += 1;
    }
    checked
}

#[test]
#[ignore = "needs ECMA-376's schemas, named by KERN_ECMA376_SCHEMA_DIR, and xmllint"]
fn each_theme_validates_against_the_transitional_schema() {
    let Some(schemas) = std::env::var_os(SCHEMAS).map(PathBuf::from) else {
        eprintln!("skipped: {SCHEMAS} is not set");
        return;
    };
    for theme in themes() {
        let path = path(&format!("schema-{}", theme.name));
        new_deck(theme.name, 960.0, 540.0, &path).unwrap();
        // A table makes the deck write its style list, checked too.
        let deck = Deck::open(&path, &OpenOptions::default(), &NoProgress).unwrap();
        let slide = deck.slides().next().unwrap().id;
        let mut edit = EditSession::new(deck);
        edit.apply(Op::Object {
            slide,
            op: ObjectOp::InsertTable {
                rows: 2,
                columns: 2,
                at: kernkraft_scene::Rect {
                    x: 100.0,
                    y: 100.0,
                    width: 200.0,
                    height: 100.0,
                },
            },
        })
        .unwrap();
        edit.save(&[]).unwrap();
        // The presentation, its master, layouts, slide and theme, and the
        // style list.
        assert!(validate(&path, &schemas) >= 16, "{}", theme.name);
    }
}
