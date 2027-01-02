// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The metafiles of the private reference decks.

#![allow(clippy::unwrap_used)]

mod common;

use std::path::Path;

use common::*;
use kernkraft_opc::{Limits, Package};
use kernkraft_scene::{Layer, LayerId};

fn pictures(folder: &Path, found: &mut Vec<(String, Vec<u8>)>) {
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            pictures(&path, found);
        } else if path.extension().is_some_and(|e| e == "pptx") {
            let deck = match Package::open(&path, &Limits::default(), &kernkraft_fs::NoProgress) {
                Ok(deck) => deck,
                Err(error) => {
                    println!("skipped {}: {error}", path.display());
                    continue;
                }
            };
            for name in deck.parts() {
                let lower = name.as_str().to_ascii_lowercase();
                if [".emf", ".wmf", ".emz", ".wmz", ".svg"]
                    .iter()
                    .any(|end| lower.ends_with(end))
                {
                    let label = format!("{}{}", path.display(), name.as_str());
                    found.push((label, deck.part(name).unwrap().into_owned()));
                }
            }
        }
    }
}

#[test]
#[ignore = "needs the private reference decks in KERN_REFERENCE_DIR"]
fn every_reference_metafile_is_read_and_measured() {
    let Some(folder) = std::env::var_os("KERN_REFERENCE_DIR") else {
        println!("skipped: KERN_REFERENCE_DIR is not set");
        return;
    };
    let mut found = Vec::new();
    pictures(Path::new(&folder), &mut found);
    assert!(!found.is_empty());
    let mut failed = Vec::new();
    for (label, bytes) in &found {
        match draw(bytes) {
            Ok(picture) => {
                if !picture.skipped.is_empty() {
                    println!("{label}: {:?}", picture.skipped);
                }
                if picture.steps.is_empty() {
                    println!("{label}: nothing is drawn");
                }
                if let Err(error) = Layer::new(LayerId(1), picture.steps) {
                    failed.push(format!("{label}: {error}"));
                }
            }
            Err(error) => failed.push(format!("{label}: {error}")),
        }
    }
    println!("{} pictures read", found.len());
    assert!(failed.is_empty(), "{failed:#?}");
}
