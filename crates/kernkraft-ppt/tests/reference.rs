// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Old presentations that cannot be published, from the folder that
//! `KERN_REFERENCE_DIR` names, each beside what PowerPoint itself says of it.
//! Ignored by default.

#![allow(clippy::unwrap_used, clippy::print_stdout)]

use std::fs;
use std::path::{Path, PathBuf};

use kernkraft_fs::NoProgress;
use kernkraft_opc::{Limits, Package, PartName};
use kernkraft_pptx::{Deck, DeckKind, EditSession, OpenOptions, SlideId};

/// Places are compared within a point, PowerPoint's own rounding.
const TOLERANCE: f64 = 1.0;

/// Each old deck with the folder that holds it.
fn decks() -> Vec<(PathBuf, PathBuf)> {
    let Some(folder) = std::env::var_os("KERN_REFERENCE_DIR") else {
        println!("skipped: KERN_REFERENCE_DIR is not set");
        return Vec::new();
    };
    let mut found = Vec::new();
    for entry in fs::read_dir(PathBuf::from(folder).join("decks")).unwrap() {
        let folder = entry.unwrap().path();
        let name = folder.file_name().unwrap().to_string_lossy().into_owned();
        let path = folder.join(format!("{name}.ppt"));
        if path.exists() {
            found.push((path, folder));
        }
    }
    found.sort();
    found
}

fn letters(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_whitespace() && !c.is_control())
        .collect()
}

/// The number at `name` of a shape of `text.json`.
fn number(shape: &serde_json::Value, name: &str) -> f64 {
    shape[name].as_f64().unwrap()
}

#[test]
#[ignore = "needs KERN_REFERENCE_DIR"]
fn old_decks_open_as_powerpoint_reads_them() {
    let mut failed = Vec::new();
    for (path, folder) in decks() {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let (mut deck, lost) =
            match kernkraft_ppt::read(&path, &OpenOptions::default(), &NoProgress) {
                Ok(read) => read,
                Err(error) => {
                    failed.push(format!("{name}: {error}"));
                    continue;
                }
            };
        let ids: Vec<SlideId> = deck.slides().map(|s| s.id).collect();
        let info: serde_json::Value =
            serde_json::from_slice(&fs::read(folder.join("info.json")).unwrap()).unwrap();
        let slides = info["slides"]
            .as_u64()
            .or_else(|| info["slideCount"].as_u64());
        if let Some(slides) = slides {
            if slides != ids.len() as u64 {
                failed.push(format!("{name}: {} slides, not {slides}", ids.len()));
            }
        }
        let text: serde_json::Value =
            serde_json::from_slice(&fs::read(folder.join("text.json")).unwrap()).unwrap();
        let (mut shapes, mut placed, mut worded) = (0, 0, 0);
        let mut misses = Vec::new();
        for shape in text["shapes"].as_array().unwrap() {
            shapes += 1;
            let slide = usize::try_from(shape["slide"].as_u64().unwrap()).unwrap() - 1;
            let Some(&id) = ids.get(slide) else {
                misses.push(format!("slide {} is missing", slide + 1));
                continue;
            };
            let wanted = [
                number(shape, "left"),
                number(shape, "top"),
                number(shape, "width"),
                number(shape, "height"),
            ];
            let said: String = shape["lines"]
                .as_array()
                .map(|lines| lines.iter().filter_map(|l| l["text"].as_str()).collect())
                .unwrap_or_default();
            // PowerPoint numbers shapes anew as it opens an old deck, so a
            // shape is found by its place and words.
            let drawn = deck.layers(id).unwrap();
            let mut at_place = Vec::new();
            for object in deck.objects(id).unwrap() {
                let Some(b) = deck.object_details(id, object.shape).unwrap().bounds else {
                    continue;
                };
                let ours = [b.x, b.y, b.width, b.height];
                if ours
                    .iter()
                    .zip(wanted)
                    .all(|(a, w)| (a - w).abs() <= TOLERANCE)
                {
                    let words: String = drawn
                        .texts
                        .iter()
                        .filter(|t| t.shape == object.shape)
                        .flat_map(|t| t.lines.iter().map(|l| l.text.as_str()))
                        .collect();
                    at_place.push(words);
                }
            }
            if at_place.is_empty() {
                misses.push(format!(
                    "slide {}: nothing at {wanted:?} ({said:?})",
                    slide + 1
                ));
                continue;
            }
            placed += 1;
            if at_place.iter().any(|ours| letters(ours) == letters(&said)) {
                worded += 1;
            } else {
                misses.push(format!("slide {}: {at_place:?}, not {said:?}", slide + 1));
            }
        }
        println!(
            "{name}: {} slides, {shapes} shapes, {placed} placed, {worded} with their words",
            ids.len()
        );
        let mut lost: Vec<&str> = lost.iter().map(|l| l.what.as_str()).collect();
        lost.sort_unstable();
        lost.dedup();
        println!("  not carried: {lost:?}");
        let mut problems: Vec<&str> = deck.problems().iter().map(|p| p.what.as_str()).collect();
        problems.sort_unstable();
        problems.dedup();
        println!("  problems: {problems:?}");
        for miss in misses.iter().take(12) {
            println!("  {miss}");
        }
        if !misses.is_empty() {
            failed.push(format!("{name}: {} misses", misses.len()));
        }
    }
    assert!(failed.is_empty(), "{failed:#?}");
}

/// The deck PowerPoint itself made of an old one.
fn converted(folder: &Path) -> Deck {
    let name = folder.file_name().unwrap().to_string_lossy().into_owned();
    let path = folder.join(format!("{name}-converted.pptx"));
    Deck::open(&path, &OpenOptions::default(), &NoProgress).unwrap()
}

#[test]
#[ignore = "needs KERN_REFERENCE_DIR"]
fn old_decks_keep_the_notes_powerpoint_keeps() {
    let mut failed = Vec::new();
    for (path, folder) in decks() {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let (deck, _) = kernkraft_ppt::read(&path, &OpenOptions::default(), &NoProgress).unwrap();
        let wanted = converted(&folder);
        let ids: Vec<SlideId> = deck.slides().map(|s| s.id).collect();
        let theirs: Vec<SlideId> = wanted.slides().map(|s| s.id).collect();
        let mut noted = 0;
        for (n, (&ours, &their)) in ids.iter().zip(&theirs).enumerate() {
            let said = wanted.notes(their).unwrap();
            let kept = deck.notes(ours).unwrap();
            noted += usize::from(!said.trim().is_empty());
            if letters(&kept) != letters(&said) {
                failed.push(format!("{name} slide {}: {kept:?}, not {said:?}", n + 1));
            }
        }
        println!("{name}: {noted} slides with notes");
    }
    assert!(failed.is_empty(), "{failed:#?}");
}

/// The XML of each slide of a deck file, in order.
fn slides_of(path: &Path) -> Vec<String> {
    let package = Package::open(path, &Limits::default(), &NoProgress).unwrap();
    (1..)
        .map_while(|n| {
            let name = PartName::new(&format!("/ppt/slides/slide{n}.xml")).unwrap();
            let part = package.part(&name).ok()?;
            Some(String::from_utf8(part.into_owned()).unwrap())
        })
        .collect()
}

/// Each slide of an old deck as Kern saves it, and as PowerPoint converted
/// it.
fn both(path: &Path, folder: &Path) -> (Vec<String>, Vec<String>) {
    let (deck, _) = kernkraft_ppt::read(path, &OpenOptions::default(), &NoProgress).unwrap();
    let out = tempfile::tempdir().unwrap();
    let kept = out.path().join("kept.pptx");
    EditSession::new(deck)
        .save_as(&kept, DeckKind::Pptx, false, &[])
        .unwrap();
    let name = folder.file_name().unwrap().to_string_lossy().into_owned();
    (
        slides_of(&kept),
        slides_of(&folder.join(format!("{name}-converted.pptx"))),
    )
}

/// The first element inside the slide's `p:transition`.
fn transition(xml: &str) -> Option<&str> {
    let inside = xml.split("<p:transition").nth(1)?;
    let end = inside.find('>')?;
    // An empty element says nothing of how the slide comes.
    if inside[..end].ends_with('/') {
        return None;
    }
    let inside = &inside[end + 1..];
    let child = inside.strip_prefix("<p:")?;
    Some(&child[..child.find(['/', ' ', '>'])?])
}

#[test]
#[ignore = "needs KERN_REFERENCE_DIR"]
fn old_decks_keep_the_transitions_powerpoint_keeps() {
    let mut failed = Vec::new();
    for (path, folder) in decks() {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let (ours, theirs) = both(&path, &folder);
        let mut moving = 0;
        for (n, (ours, theirs)) in ours.iter().zip(&theirs).enumerate() {
            let said = transition(theirs);
            moving += usize::from(said.is_some());
            if transition(ours) != said {
                failed.push(format!(
                    "{name} slide {}: {:?}, not {said:?}",
                    n + 1,
                    transition(ours)
                ));
            }
        }
        println!("{name}: {moving} slides with a transition");
    }
    assert!(failed.is_empty(), "{failed:#?}");
}

/// The elements of a slide's `p:timing` in order, each with its attributes
/// sorted and shapes numbered as they are first named, since PowerPoint gives
/// shapes new ids.
fn timing(xml: &str) -> Vec<String> {
    let Some(start) = xml.find("<p:timing") else {
        return Vec::new();
    };
    let end = xml.find("</p:timing>").unwrap();
    let mut shapes: Vec<String> = Vec::new();
    xml[start..end]
        .split('<')
        .skip(1)
        .filter(|tag| !tag.starts_with('/'))
        .map(|tag| {
            let tag = &tag[..tag.find('>').unwrap()];
            let tag = tag.trim_end_matches('/');
            let (name, rest) = tag.split_once(' ').unwrap_or((tag, ""));
            let mut attributes = Vec::new();
            let mut parts = rest.split('"');
            while let (Some(key), Some(value)) = (parts.next(), parts.next()) {
                let key = key.trim().trim_end_matches('=').to_owned();
                let value = if key == "spid" {
                    let at = shapes.iter().position(|s| s == value).unwrap_or_else(|| {
                        shapes.push(value.to_owned());
                        shapes.len() - 1
                    });
                    format!("#{at}")
                } else {
                    value.to_owned()
                };
                attributes.push(format!("{key}={value}"));
            }
            attributes.sort();
            format!("{name} {}", attributes.join(" "))
        })
        .collect()
}

#[test]
#[ignore = "needs KERN_REFERENCE_DIR"]
fn old_decks_keep_the_animations_powerpoint_keeps() {
    let mut failed = Vec::new();
    for (path, folder) in decks() {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let (ours, theirs) = both(&path, &folder);
        let (mut moving, mut same) = (0, 0);
        for (n, (ours, theirs)) in ours.iter().zip(&theirs).enumerate() {
            let (ours, theirs) = (timing(ours), timing(theirs));
            if theirs.is_empty() && ours.is_empty() {
                continue;
            }
            moving += 1;
            if ours == theirs {
                same += 1;
                continue;
            }
            let at = ours
                .iter()
                .zip(&theirs)
                .position(|(a, b)| a != b)
                .unwrap_or(ours.len().min(theirs.len()));
            failed.push(format!(
                "{name} slide {}: at {at} of {} and {}: {:?}, not {:?}",
                n + 1,
                ours.len(),
                theirs.len(),
                ours.get(at),
                theirs.get(at)
            ));
        }
        println!("{name}: {same} of {moving} slides with animations as PowerPoint's");
    }
    assert!(failed.is_empty(), "{failed:#?}");
}
