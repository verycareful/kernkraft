// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! That the pinned Skia links and draws.

#![allow(clippy::expect_used)]

use skia_safe::{surfaces, Color};

#[test]
fn the_pinned_skia_links_and_draws() {
    let mut surface = surfaces::raster_n32_premul((4, 4)).expect("a 4 by 4 surface");
    surface.canvas().clear(Color::RED);
    let pixels = surface.peek_pixels().expect("a raster surface has pixels");
    assert_eq!(pixels.get_color((1, 1)), Color::RED);
}
