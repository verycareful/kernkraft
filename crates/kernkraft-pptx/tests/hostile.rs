// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Damaged presentations are refused or read, never a panic. The package stays
//! a good one, so that the damage reaches the readers of its parts.

#![allow(clippy::unwrap_used)]

mod common;

use std::io::{Cursor, Read, Write};
use std::path::Path;

use common::{shape, xfrm, Builder, Slide, RED};
use kernkraft_fs::NoProgress;
use kernkraft_pptx::{
    CommentOp, Deck, DeckKind, EditSession, EffectClass, EffectStart, InkPoint, NewKind, ObjectOp,
    Op, OpenOptions, PictureFormat, SlideId, SlideOp, Stacking, TextPosition, TextTarget, TimingOp,
    TransitionChange,
};
use kernkraft_scene::Rect;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

const SLIDE: SlideId = SlideId(256);
/// Numbers past what a field holds, below what it allows, and no number.
const NUMBERS: [&str; 4] = ["99999999999999999999", "2147483647", "-2147483648", ""];
/// Narrow, so that each damaged deck is drawn quickly.
const WIDTH: u32 = 64;

fn at() -> Rect {
    Rect {
        x: 40.0,
        y: 40.0,
        width: 300.0,
        height: 200.0,
    }
}

/// The parts of a deck that reaches most of the reader: text, a table, a
/// chart, a diagram, an equation, ink, a comment, a transition and an effect.
fn rich() -> Vec<(String, Vec<u8>)> {
    let words = shape(2, "", &format!("{}{RED}", xfrm(10, 10, 300, 60)), "words");
    let deck = Builder::new(vec![Slide::with(&words)]).open();
    let mut edit = EditSession::new(deck);
    let start = TextPosition {
        paragraph: 0,
        offset: 0,
    };
    let ops = [
        Op::Object {
            slide: SLIDE,
            op: ObjectOp::InsertTable {
                rows: 2,
                columns: 2,
                at: at(),
            },
        },
        Op::Object {
            slide: SLIDE,
            op: ObjectOp::InsertChart {
                kind: NewKind::Column,
                stacking: Stacking::default(),
                at: at(),
            },
        },
        Op::Object {
            slide: SLIDE,
            op: ObjectOp::InsertDiagram {
                layout: "tiles".to_owned(),
                at: at(),
            },
        },
        Op::InsertEquation {
            target: TextTarget {
                slide: SLIDE,
                shape: 2,
                cell: None,
            },
            at: start,
            linear: "x^2/2".to_owned(),
            display: false,
        },
        Op::Object {
            slide: SLIDE,
            op: ObjectOp::AddStroke {
                points: [(10.0, 10.0), (60.0, 40.0)]
                    .map(|(x, y)| InkPoint {
                        x,
                        y,
                        pressure: None,
                    })
                    .to_vec(),
                colour: "000000".to_owned(),
                width: 2.0,
                highlighter: false,
            },
        },
        Op::Comment {
            slide: SLIDE,
            op: CommentOp::Add {
                author: "Ana".to_owned(),
                initials: None,
                text: "Look".to_owned(),
                at: Some((72.0, 36.0)),
            },
        },
        Op::Timing {
            slide: SLIDE,
            op: TimingOp::SetTransition {
                change: TransitionChange {
                    kind: Some("push".to_owned()),
                    ..TransitionChange::default()
                },
            },
        },
        Op::Timing {
            slide: SLIDE,
            op: TimingOp::AddEffect {
                shape: 2,
                class: EffectClass::Entrance,
                effect: "flyIn".to_owned(),
                option: None,
                start: EffectStart::OnClick,
                by_paragraph: false,
            },
        },
    ];
    for op in ops {
        edit.apply(op).unwrap();
    }
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("rich.pptx");
    edit.save_as(&path, DeckKind::Pptx, false, &[]).unwrap();
    let mut archive = ZipArchive::new(std::fs::File::open(&path).unwrap()).unwrap();
    (0..archive.len())
        .map(|i| {
            let mut entry = archive.by_index(i).unwrap();
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes).unwrap();
            (entry.name().unwrap().into_owned(), bytes)
        })
        .collect()
}

fn packed(parts: &[(String, Vec<u8>)]) -> Vec<u8> {
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    let mut out = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in parts {
        out.start_file(name.as_str(), options).unwrap();
        out.write_all(bytes).unwrap();
    }
    out.finish().unwrap().into_inner()
}

/// Reads everything a deck shows. What it answers does not matter here.
fn read_whole(path: &Path) {
    let Ok(mut deck) = Deck::open(path, &OpenOptions::default(), &NoProgress) else {
        return;
    };
    let slides: Vec<SlideId> = deck.slides().map(|s| s.id).collect();
    for &id in &slides {
        let _ = deck.layers(id);
        let _ = deck.timeline(id);
        let _ = deck.transition(id);
        let _ = deck.effects(id);
        let _ = deck.notes(id);
        for object in deck.objects(id).unwrap_or_default() {
            let _ = deck.object_details(id, object.shape);
        }
        let _ = deck.comments(id);
        let _ = deck.export_picture(id, WIDTH, PictureFormat::Png, &NoProgress);
    }
    edit_whole(deck, &slides, path);
}

/// Changes a damaged deck and saves it beside itself: a change may be refused,
/// and must not stop the program.
fn edit_whole(deck: Deck, slides: &[SlideId], path: &Path) {
    let Some(&slide) = slides.first() else {
        return;
    };
    let mut edit = EditSession::new(deck);
    let start = TextPosition {
        paragraph: 0,
        offset: 0,
    };
    let target = TextTarget {
        slide,
        shape: 2,
        cell: None,
    };
    let ops = [
        Op::InsertEquation {
            target,
            at: start,
            linear: "a_1".to_owned(),
            display: false,
        },
        Op::Comment {
            slide,
            op: CommentOp::Add {
                author: "Ana".to_owned(),
                initials: None,
                text: "Again".to_owned(),
                at: None,
            },
        },
        Op::Timing {
            slide,
            op: TimingOp::AddEffect {
                shape: 2,
                class: EffectClass::Exit,
                effect: "flyOut".to_owned(),
                option: None,
                start: EffectStart::AfterPrevious,
                by_paragraph: true,
            },
        },
        Op::Timing {
            slide,
            op: TimingOp::RemoveEffect { effect: 0 },
        },
        Op::Timing {
            slide,
            op: TimingOp::SetTransition {
                change: TransitionChange {
                    kind: Some("fade".to_owned()),
                    ..TransitionChange::default()
                },
            },
        },
        Op::Slides(SlideOp::Duplicate {
            slides: vec![slide],
        }),
        Op::Slides(SlideOp::Delete {
            slides: vec![slide],
        }),
    ];
    for op in ops {
        let _ = edit.apply(op);
        let _ = edit.undo();
        let _ = edit.redo();
    }
    let saved = path.with_file_name("edited.pptx");
    let _ = edit.save_as(&saved, DeckKind::Pptx, true, &[]);
}

/// Each way the XML of one part is damaged: cut short, a byte changed, and a
/// number put out of its range.
fn damaged(xml: &[u8]) -> Vec<Vec<u8>> {
    let mut all = Vec::new();
    let step = (xml.len() / 16).max(1);
    for cut in (0..xml.len()).step_by(step) {
        all.push(xml[..cut].to_vec());
        let mut changed = xml.to_vec();
        changed[cut] ^= 0x1f;
        all.push(changed);
    }
    let mut at = 0;
    while at < xml.len() {
        if xml[at] != b'"' {
            at += 1;
            continue;
        }
        let end = at
            + 1
            + xml[at + 1..]
                .iter()
                .take_while(|b| b.is_ascii_digit())
                .count();
        if end > at + 1 && xml.get(end) == Some(&b'"') {
            for number in NUMBERS {
                all.push([&xml[..=at], number.as_bytes(), &xml[end..]].concat());
            }
        }
        at = end.max(at + 1);
    }
    all
}

#[test]
fn damaged_parts_never_panic() {
    let parts = rich();
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("damaged.pptx");
    // The deck as it is opens, or nothing below would reach a part.
    std::fs::write(&path, packed(&parts)).unwrap();
    assert!(Deck::open(&path, &OpenOptions::default(), &NoProgress).is_ok());
    for (number, (name, xml)) in parts.iter().enumerate() {
        if !(name.ends_with(".xml") || name.ends_with(".rels")) {
            continue;
        }
        for (case, bytes) in damaged(xml).into_iter().enumerate() {
            let mut broken = parts.clone();
            broken[number].1 = bytes;
            std::fs::write(&path, packed(&broken)).unwrap();
            // Named, so that a panic says which part and which damage.
            println!("{name} case {case}");
            read_whole(&path);
        }
    }
}
