// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! SVG pictures.

#![allow(clippy::unwrap_used)]

mod common;

use std::io::Write;

use common::*;
use kernkraft_fs::NoProgress;
use kernkraft_metafile::{read, Limits, MetafileError};
use kernkraft_scene::Step;

fn svg(inner: &str) -> Vec<u8> {
    format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"100\" height=\"40\">{inner}</svg>")
        .into_bytes()
}

const HALF_RED: &str = "<rect width=\"50\" height=\"40\" fill=\"#ff0000\"/>";

#[test]
fn an_svg_is_drawn_at_its_size_in_points_at_the_side_asked_for() {
    let limits = Limits {
        svg_side: 400,
        ..Limits::default()
    };
    let picture = read(&svg(HALF_RED), &fonts(), &limits, &NoProgress).unwrap();
    // CSS pixels are three quarters of a point.
    assert_eq!((picture.width, picture.height), (75.0, 30.0));
    let Some(Step::Image { image, .. }) = flat(&picture.steps).first().copied() else {
        panic!("an SVG is one picture");
    };
    assert_eq!((image.width, image.height), (400, 160));
    let pixels = painted(&picture, 4.0 / 3.0);
    assert_eq!(at(&pixels, 25, 20), RED);
    assert_eq!(at(&pixels, 75, 20), NOTHING);
    assert!(picture.skipped.is_empty());
}

#[test]
fn what_an_svg_points_to_outside_itself_is_refused_and_reported() {
    let inner = format!(
        "{HALF_RED}<image width=\"10\" height=\"10\" href=\"file:///etc/hostname\"/>\
         <image width=\"10\" height=\"10\" href=\"https://example.org/a.png\"/>"
    );
    let picture = draw(&svg(&inner)).unwrap();
    assert_eq!(picture.skipped.len(), 1);
    assert_eq!(picture.skipped[0].what, "a picture an SVG points to");
    assert_eq!(picture.skipped[0].count, 2);
}

#[test]
fn a_compressed_svg_is_unpacked_within_the_limit() {
    let mut packed = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    packed.write_all(&svg(HALF_RED)).unwrap();
    let packed = packed.finish().unwrap();
    assert!(draw(&packed).is_ok());
    let limits = Limits {
        bytes: 64,
        ..Limits::default()
    };
    assert!(matches!(
        read(&packed, &fonts(), &limits, &NoProgress),
        Err(MetafileError::TooLarge("bytes"))
    ));
}

#[test]
fn an_svg_nested_past_the_limit_is_an_error() {
    let inner = "<g>".repeat(10_000) + &"</g>".repeat(10_000);
    assert!(matches!(draw(&svg(&inner)), Err(MetafileError::Svg(_))));
}

#[test]
fn an_svg_is_charged_against_the_pixel_limit() {
    let limits = Limits {
        image_pixels: 1000,
        ..Limits::default()
    };
    assert!(matches!(
        read(&svg(HALF_RED), &fonts(), &limits, &NoProgress),
        Err(MetafileError::TooLarge("bitmap pixels"))
    ));
}

struct Cancelled;

impl kernkraft_fs::Progress for Cancelled {
    fn report(&self, _done: u64, _total: u64, _stage: &str) {}

    fn is_cancelled(&self) -> bool {
        true
    }
}

#[test]
fn a_cancelled_read_stops() {
    let read = read(&svg(HALF_RED), &fonts(), &Limits::default(), &Cancelled);
    assert!(matches!(read, Err(MetafileError::Cancelled)));
}
