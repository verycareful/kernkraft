// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)
//! Animations made by PowerPoint, from `KERN_REFERENCE_DIR`.

#![allow(clippy::expect_used, clippy::print_stdout)]

use std::path::PathBuf;

use kernkraft_fs::NoProgress;
use kernkraft_pptx::{Deck, OpenOptions, ShowState, SlideId};

#[test]
#[ignore = "needs KERN_REFERENCE_DIR"]
fn every_reference_animation_plays() {
    let Some(folder) = std::env::var_os("KERN_REFERENCE_DIR") else {
        println!("skipped: KERN_REFERENCE_DIR is not set");
        return;
    };
    let path = PathBuf::from(folder).join("made/animations.pptx");
    let mut deck = Deck::open(&path, &OpenOptions::default(), &NoProgress).expect("the deck");
    let slides: Vec<SlideId> = deck.slides().map(|s| s.id).collect();
    let mut moved = 0;
    for id in slides {
        let timeline = deck.timeline(id).expect("a timeline");
        assert_eq!(timeline.clicks(), 1, "slide {id:?}");
        let length = timeline.duration(1);
        assert!(length.is_finite(), "slide {id:?}: {length}");
        let state = |step| ShowState {
            step,
            fired: Vec::new(),
        };
        // Sixteenths: a shake is back where it started at every quarter.
        let start = timeline.at(&state(0), 0.0);
        let changed = (0..=16).any(|part| {
            let now = timeline.at(&state(1), length * f64::from(part) / 16.0);
            now != start
        });
        moved += usize::from(changed);
    }
    assert_eq!(moved, deck.slides().len());
    assert_eq!(
        deck.problems()
            .iter()
            .filter(|p| format!("{p:?}").contains("animation"))
            .count(),
        0,
        "{:?}",
        deck.problems()
    );
}
