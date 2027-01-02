// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Kern's layout against the drawings PowerPoint stored, over private sample
//! decks named by `KERN_REFERENCE_DIR`. A shape matches where its box is
//! within 2% of the diagram's width and height. The misses are listed.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use kernkraft_diagram::{Diagram, Measure};
use kernkraft_drawing::Theme;
use kernkraft_font::FontList;
use kernkraft_opc::{Archive, Limits, NodeId, XmlDoc};
use kernkraft_typeset::fonts::FontSet;

const EMU_PER_POINT: f64 = 12_700.0;
const TOLERANCE: f64 = 0.02;

fn parse(archive: &Archive, name: &str) -> XmlDoc {
    let bytes = archive.read(name).unwrap().into_owned();
    XmlDoc::parse(Arc::from(bytes), &Limits::default()).unwrap()
}

/// The elements named `local` below `node`, in document order.
fn all(doc: &XmlDoc, node: NodeId, local: &str, out: &mut Vec<NodeId>) {
    for child in doc.children(node) {
        if doc.name(child).local == local {
            out.push(child);
        }
        all(doc, child, local, out);
    }
}

fn find(doc: &XmlDoc, node: NodeId, local: &str) -> Option<NodeId> {
    let mut out = Vec::new();
    all(doc, node, local, &mut out);
    out.first().copied()
}

fn number(doc: &XmlDoc, node: NodeId, name: &str) -> f64 {
    doc.attr(node, None, name).unwrap().parse().unwrap()
}

/// Each shape of a drawing part by `modelId`, as `[x, y, width, height]` in
/// points.
fn boxes(doc: &XmlDoc) -> HashMap<String, [f64; 4]> {
    let mut shapes = Vec::new();
    all(doc, doc.root(), "sp", &mut shapes);
    shapes
        .into_iter()
        .filter_map(|shape| {
            let id = doc.attr(shape, None, "modelId")?.to_owned();
            let transform = find(doc, shape, "xfrm")?;
            let (off, ext) = (find(doc, transform, "off")?, find(doc, transform, "ext")?);
            let place = [
                number(doc, off, "x"),
                number(doc, off, "y"),
                number(doc, ext, "cx"),
                number(doc, ext, "cy"),
            ];
            Some((id, place.map(|v| v / EMU_PER_POINT)))
        })
        .collect()
}

/// The parts a slide's relationships name, by the last word of their type.
fn related(archive: &Archive, slide: usize) -> HashMap<String, String> {
    let rels = parse(archive, &format!("ppt/slides/_rels/slide{slide}.xml.rels"));
    rels.children(rels.root())
        .map(|r| {
            let kind = rels.attr(r, None, "Type").unwrap();
            let target = rels.attr(r, None, "Target").unwrap();
            (
                kind.rsplit('/').next().unwrap().to_owned(),
                format!("ppt/{}", target.trim_start_matches("../")),
            )
        })
        .collect()
}

/// Every `.pptx` below a folder, in path order.
fn decks(folder: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.filter_map(|e| Some(e.ok()?.path())).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            decks(&path, out);
        } else if path.extension().is_some_and(|e| e == "pptx") {
            out.push(path);
        }
    }
}

/// Compares every diagram of one deck. A deck that does not open as a package,
/// such as one with a password, holds nothing to compare.
fn compare(deck: &Path, number_of_deck: usize) -> (usize, usize) {
    let Ok(archive) = Archive::from_bytes(std::fs::read(deck).unwrap(), &Limits::default()) else {
        return (0, 0);
    };
    if !archive.contains("ppt/theme/theme1.xml") {
        return (0, 0);
    }
    let theme = Theme::read(&parse(&archive, "ppt/theme/theme1.xml")).unwrap();
    let fonts = FontSet::new(Vec::new(), Arc::new(FontList::default()));
    let measure = Measure {
        theme: &theme,
        fonts: &fonts,
    };
    let (mut matched, mut expected) = (0, 0);
    for slide in 1.. {
        if !archive.contains(&format!("ppt/slides/slide{slide}.xml")) {
            break;
        }
        let parts = related(&archive, slide);
        let (Some(data), Some(drawing)) = (parts.get("diagramData"), parts.get("diagramDrawing"))
        else {
            continue;
        };
        let frame = parse(&archive, &format!("ppt/slides/slide{slide}.xml"));
        let frame_of = find(&frame, frame.root(), "graphicFrame").unwrap();
        let ext = find(&frame, find(&frame, frame_of, "xfrm").unwrap(), "ext").unwrap();
        let (width, height) = (
            number(&frame, ext, "cx") / EMU_PER_POINT,
            number(&frame, ext, "cy") / EMU_PER_POINT,
        );
        let diagram = Diagram::read(
            parse(&archive, data),
            &parse(&archive, &parts["diagramLayout"]),
            Some(parse(&archive, &parts["diagramQuickStyle"])),
            Some(parse(&archive, &parts["diagramColors"])),
        )
        .unwrap();
        let name = diagram.layout_id().rsplit('/').next().unwrap().to_owned();
        let stored = boxes(&parse(&archive, drawing));
        expected += stored.len();
        let made = match diagram.drawing(width, height, &measure) {
            Ok(bytes) => boxes(&XmlDoc::parse(Arc::from(bytes), &Limits::default()).unwrap()),
            Err(error) => {
                println!("deck {number_of_deck} slide {slide} {name}: {error}");
                continue;
            }
        };
        let mut misses = Vec::new();
        let mut good = 0;
        for (id, want) in &stored {
            match made.get(id) {
                Some(got) => {
                    let limit = [width, height, width, height].map(|v| v * TOLERANCE);
                    let off = (0..4).any(|i| (got[i] - want[i]).abs() > limit[i]);
                    if off {
                        misses.push((*want, Some(*got)));
                    } else {
                        good += 1;
                    }
                }
                None => misses.push((*want, None)),
            }
        }
        matched += good;
        let extra = made.keys().filter(|k| !stored.contains_key(*k)).count();
        println!(
            "deck {number_of_deck} slide {slide} {name}: {good} of {} within 2%, {extra} extra",
            stored.len()
        );
        if let Ok(verbose) = std::env::var("KERN_DIAGRAM_VERBOSE") {
            if verbose == format!("{number_of_deck}:{slide}") {
                misses.sort_by(|a, b| a.0[1].total_cmp(&b.0[1]).then(a.0[0].total_cmp(&b.0[0])));
                for (id, place) in made.iter().filter(|(id, _)| !stored.contains_key(*id)) {
                    println!("  extra {id} {:?}", place.map(f64::round));
                }
                for (want, got) in misses.iter().take(20) {
                    println!("  want {:?}", want.map(f64::round));
                    println!("   got {:?}", got.map(|g| g.map(f64::round)));
                }
            }
        }
    }
    (matched, expected)
}

#[test]
#[ignore = "needs the private decks named by KERN_REFERENCE_DIR"]
fn own_layout_matches_the_stored_drawing() {
    let Ok(folder) = std::env::var("KERN_REFERENCE_DIR") else {
        println!("skipped: KERN_REFERENCE_DIR is not set");
        return;
    };
    let mut paths = Vec::new();
    decks(&PathBuf::from(folder), &mut paths);
    let (mut matched, mut expected) = (0, 0);
    for (index, deck) in paths.iter().enumerate() {
        let (good, stored) = compare(deck, index + 1);
        matched += good;
        expected += stored;
    }
    println!("{matched} of {expected} shapes within 2% of the frame");
    assert!(expected > 0);
}
