// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Tests over decks that cannot be published, taken from the folder that
//! `KERN_REFERENCE_DIR` names. They are ignored by default.

#![allow(clippy::unwrap_used, clippy::print_stdout)]

use std::fs;
use std::path::{Path, PathBuf};

use kernkraft_fs::NoProgress;
use kernkraft_opc::{Limits, OpcError, Package, PartName};
use kernkraft_pptx::{
    Deck, EditSession, Look, Op, OpenOptions, PptxError, Question, RunStyle, Saved, SlideId,
    SlideOp, TextPosition, TextRange, TextTarget,
};

fn walk(folder: &Path, found: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk(&path, found);
        } else if path
            .extension()
            .is_some_and(|e| ["pptx", "pptm", "ppsx", "potx"].iter().any(|x| e == *x))
        {
            found.push(path);
        }
    }
}

fn decks() -> Vec<PathBuf> {
    let Some(folder) = std::env::var_os("KERN_REFERENCE_DIR") else {
        println!("skipped: KERN_REFERENCE_DIR is not set");
        return Vec::new();
    };
    let mut found = Vec::new();
    walk(Path::new(&folder), &mut found);
    found.sort();
    found
}

#[test]
#[ignore = "needs KERN_REFERENCE_DIR"]
fn every_reference_deck_opens() {
    let mut failed = Vec::new();
    for path in decks() {
        let mut deck = match Deck::open(&path, &OpenOptions::default(), &NoProgress) {
            Ok(deck) => deck,
            Err(PptxError::Package(OpcError::Encrypted)) => continue,
            Err(error) => {
                failed.push(format!("{}: {error}", path.display()));
                continue;
            }
        };
        let ids: Vec<SlideId> = deck.slides().map(|s| s.id).collect();
        for id in &ids {
            if let Err(error) = deck.layers(*id) {
                failed.push(format!("{} slide {}: {error}", path.display(), id.0));
            }
        }
        let mut said: Vec<&str> = deck.problems().iter().map(|p| p.what.as_str()).collect();
        let count = said.len();
        said.sort_unstable();
        said.dedup();
        said.truncate(12);
        println!(
            "{}: {} slides, {count} problems {said:?}",
            path.display(),
            ids.len()
        );
    }
    assert!(failed.is_empty(), "{failed:#?}");
}

#[test]
#[ignore = "needs KERN_REFERENCE_DIR"]
fn google_slides_deck_round_trips() {
    let limits = Limits::default();
    let app = PartName::new("/docProps/app.xml").unwrap();
    let mut seen = 0;
    for path in decks() {
        let Ok(package) = Package::open(&path, &limits, &NoProgress) else {
            continue;
        };
        let by_google = package
            .part(&app)
            .is_ok_and(|b| String::from_utf8_lossy(&b).contains("Google"));
        if !by_google {
            continue;
        }
        seen += 1;
        let written = Package::from_bytes(package.to_bytes().unwrap(), &limits).unwrap();
        let names: Vec<&PartName> = package.parts().collect();
        assert_eq!(names, written.parts().collect::<Vec<_>>());
        for name in names {
            assert!(
                package.part(name).unwrap() == written.part(name).unwrap(),
                "{} differs in {}",
                name.as_str(),
                path.display()
            );
        }
    }
    println!("decks written by Google Slides: {seen}");
}

/// Types a letter into the first shape that takes one, and says on which slide.
fn edit_one_word(edit: &mut EditSession) -> Option<SlideId> {
    let ids: Vec<SlideId> = edit.deck().slides().map(|s| s.id).collect();
    for slide in ids {
        let Ok(drawing) = edit.deck_mut().layers(slide) else {
            continue;
        };
        for text in &drawing.texts {
            let range = TextRange::caret(
                TextTarget {
                    slide,
                    shape: text.shape,
                    cell: text.cell,
                },
                TextPosition {
                    paragraph: 0,
                    offset: 0,
                },
            );
            let typed = edit.apply(Op::InsertText {
                range,
                text: "x".to_owned(),
                style: RunStyle::default(),
            });
            if typed.is_ok() && edit.is_modified() {
                return Some(slide);
            }
        }
    }
    None
}

#[test]
#[ignore = "needs KERN_REFERENCE_DIR"]
fn every_reference_deck_saves_one_changed_word() {
    let limits = Limits::default();
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    let mut seen = 0;
    for (at, path) in decks().into_iter().enumerate() {
        let copy = folder.join(format!(
            "saved-{at}.{}",
            path.extension().unwrap().to_string_lossy()
        ));
        fs::copy(&path, &copy).unwrap();
        let deck = match Deck::open(&copy, &OpenOptions::default(), &NoProgress) {
            Ok(deck) => deck,
            Err(_) => continue,
        };
        let count = deck.slides().len();
        let mut edit = EditSession::new(deck);
        if edit_one_word(&mut edit).is_none() {
            continue;
        }
        let agreed = [Question::RemovesSignature];
        assert_eq!(
            edit.save(&agreed).unwrap(),
            Saved::Written,
            "{}",
            path.display()
        );
        let before = Package::open(&path, &limits, &NoProgress).unwrap();
        let after = Package::open(&copy, &limits, &NoProgress).unwrap();
        let differ: Vec<&str> = before
            .parts()
            .filter(|name| before.part(name).unwrap() != after.part(name).unwrap_or_default())
            .map(PartName::as_str)
            .collect();
        assert!(
            differ.len() == 1 && differ[0].starts_with("/ppt/slides/"),
            "{}: {differ:?}",
            path.display()
        );
        let again = Deck::open(&copy, &OpenOptions::default(), &NoProgress).unwrap();
        assert_eq!(again.slides().len(), count);
        fs::remove_file(&copy).unwrap();
        seen += 1;
    }
    println!("decks edited and saved: {seen}");
}

#[test]
#[ignore = "needs KERN_REFERENCE_DIR"]
fn a_slide_of_every_reference_deck_pastes_into_the_next() {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    let open = |path: &Path| {
        Deck::open(path, &OpenOptions::default(), &NoProgress)
            .ok()
            .filter(|d| d.slides().len() > 0)
            .map(EditSession::new)
    };
    let all = decks();
    let mut seen = 0;
    let mut failed = Vec::new();
    for (at, pair) in all.windows(2).enumerate() {
        let (Some(mut from), Some(mut into)) = (open(&pair[0]), open(&pair[1])) else {
            continue;
        };
        let ids: Vec<SlideId> = from.deck().slides().map(|s| s.id).take(3).collect();
        let data = from.copy_slides(&ids).unwrap();
        for look in [Look::Source, Look::Target] {
            let pasted = into.apply(Op::Slides(SlideOp::Paste {
                at: 0,
                data: data.clone(),
                look,
            }));
            match pasted {
                Ok(changed) => {
                    for id in changed.slides {
                        if let Err(error) = into.deck_mut().layers(id) {
                            failed.push(format!("{}: {error}", pair[0].display()));
                        }
                    }
                }
                Err(error) => failed.push(format!("{}: {error}", pair[0].display())),
            }
        }
        let copy = folder.join(format!("pasted-{at}.pptx"));
        let agreed = [Question::RemovesSignature, Question::DropsMacros];
        match into.save_copy(&copy, true, &agreed) {
            Ok(_) => {
                if let Some(again) = open(&copy) {
                    assert_eq!(again.deck().slides().len(), into.deck().slides().len());
                } else {
                    failed.push(format!("{}: does not open again", pair[1].display()));
                }
                fs::remove_file(&copy).unwrap();
            }
            Err(error) => failed.push(format!("{}: {error}", pair[1].display())),
        }
        seen += 1;
    }
    println!("decks pasted into: {seen}");
    assert!(failed.is_empty(), "{failed:#?}");
}
