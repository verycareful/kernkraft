// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The 3-D models PowerPoint drew, from `KERN_REFERENCE_DIR`.

#![allow(clippy::expect_used, clippy::print_stdout)]

use std::path::PathBuf;

use kernkraft_fs::NoProgress;
use kernkraft_pptx::{Deck, Kind, OpenOptions, SlideId};
use kernkraft_scene::Step;

/// Pixels of PowerPoint's export to a point of its 960 point wide slide.
const EXPORTED: f64 = 2.0;

#[test]
#[ignore = "needs KERN_REFERENCE_DIR"]
fn every_reference_model_looks_like_powerpoints() {
    let Some(folder) = std::env::var_os("KERN_REFERENCE_DIR") else {
        println!("skipped: KERN_REFERENCE_DIR is not set");
        return;
    };
    let folder = PathBuf::from(folder);
    let path = folder.join("made/model3d.pptx");
    let mut deck = Deck::open(&path, &OpenOptions::default(), &NoProgress).expect("the deck");
    let slides: Vec<SlideId> = deck.slides().map(|s| s.id).collect();
    for (number, id) in slides.into_iter().enumerate() {
        let drawing = deck.layers(id).expect("layers");
        let layer = drawing
            .layers
            .iter()
            .find(|l| l.kind == Kind::Model)
            .expect("a model");
        let Some(Step::Image { image, .. }) = layer.scene.steps.first() else {
            panic!("slide {number} shows no picture");
        };
        let export = image::open(folder.join(format!("made/model3d/slides/{:03}.png", number + 1)))
            .expect("PowerPoint's picture")
            .to_rgb8();
        // Ours over white, against theirs where theirs is not white.
        let (mut total, mut covered, mut differing) = (0.0, 0_u32, 0_u32);
        let rect = layer.rect;
        for y in 0..(rect.height * EXPORTED) as u32 {
            for x in 0..(rect.width * EXPORTED) as u32 {
                let across = f64::from(x) / (rect.width * EXPORTED);
                let down = f64::from(y) / (rect.height * EXPORTED);
                let ours = image.rgba[((down * f64::from(image.height)) as usize
                    * image.width as usize
                    + (across * f64::from(image.width)) as usize)
                    * 4..][..4]
                    .to_vec();
                let theirs = export.get_pixel(
                    (rect.x * EXPORTED).round() as u32 + x,
                    (rect.y * EXPORTED).round() as u32 + y,
                );
                let drawn = theirs.0 != [255; 3];
                differing += u32::from(drawn != (ours[3] > 127));
                if drawn && ours[3] == 255 {
                    covered += 1;
                    total += (0..3)
                        .map(|i| (f64::from(ours[i]) - f64::from(theirs.0[i])).abs())
                        .sum::<f64>()
                        / 3.0;
                }
            }
        }
        let area = rect.width * rect.height * EXPORTED * EXPORTED;
        println!(
            "slide {}: mean colour difference {:.1} of 255, outline differs on {:.2}% of the frame",
            number + 1,
            total / f64::from(covered.max(1)),
            f64::from(differing) / area * 100.0
        );
    }
    assert!(deck.problems().is_empty(), "{:?}", deck.problems());
}
