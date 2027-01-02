// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Equations written as OMML and laid out in the bundled maths font, and the
//! font's own numbers to check them against.

#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use kernkraft_font::FontList;
use kernkraft_math::{layout, read, Chunk, MathBox, MathGlyph, MathPara, TextStyle};
use kernkraft_opc::{Limits, XmlDoc};
use kernkraft_typeset::fonts::FontSet;
use skrifa::instance::{LocationRef, Size};
use skrifa::raw::tables::math::MathConstant;
use skrifa::raw::TableProvider;
use skrifa::{FontRef, MetadataProvider};

pub const SIZE: f64 = 100.0;
pub const STIX: &[u8] = include_bytes!("../../../kernkraft-typeset/fonts/STIXTwoMath-Regular.ttf");

pub fn fonts() -> FontSet {
    FontSet::new(Vec::new(), Arc::new(FontList::default()))
}

pub fn para(omml: &str) -> MathPara {
    let text = format!(
        "<m:oMathPara xmlns:m=\"http://schemas.openxmlformats.org/officeDocument/2006/math\">{omml}</m:oMathPara>"
    );
    let doc = XmlDoc::parse(Arc::from(text.as_bytes()), &Limits::default()).unwrap();
    read(&doc, doc.root())
}

pub fn run(text: &str) -> String {
    format!("<m:r><m:t>{text}</m:t></m:r>")
}

pub fn styles() -> Vec<TextStyle> {
    vec![TextStyle {
        size: SIZE,
        family: "Calibri".to_owned(),
        bold: false,
        italic: false,
        language: None,
        baseline: 0.0,
    }]
}

pub fn chunks(omml: &str, display: bool) -> Vec<Chunk> {
    let para = para(&format!("<m:oMath>{omml}</m:oMath>"));
    assert!(para.problems.is_empty(), "{:?}", para.problems);
    layout(&para.equations[0], display, &styles(), &fonts()).unwrap()
}

/// The whole of an equation that has no place to break.
pub fn set(omml: &str, display: bool) -> MathBox {
    let mut chunks = chunks(omml, display);
    assert_eq!(chunks.len(), 1, "one chunk");
    chunks.remove(0).boxed
}

fn stix() -> FontRef<'static> {
    FontRef::new(STIX).unwrap()
}

/// A constant of the maths table, in points at [`SIZE`].
pub fn constant(which: MathConstant) -> f64 {
    let value = stix()
        .math()
        .unwrap()
        .math_constants()
        .unwrap()
        .constant(which);
    f64::from(value) / f64::from(stix().head().unwrap().units_per_em()) * SIZE
}

/// A constant of the maths table that is a percentage, as a share of one.
pub fn percent(which: MathConstant) -> f64 {
    f64::from(
        stix()
            .math()
            .unwrap()
            .math_constants()
            .unwrap()
            .constant(which),
    ) / 100.0
}

/// A glyph's ink above and below its own origin, in points.
pub fn ink(glyph: &MathGlyph) -> (f64, f64) {
    let font = stix();
    let bounds = font
        .glyph_metrics(Size::unscaled(), LocationRef::default())
        .bounds(skrifa::GlyphId::new(glyph.id.0.into()))
        .unwrap_or_default();
    let units = f64::from(font.head().unwrap().units_per_em());
    (
        f64::from(bounds.y_max) / units * glyph.size,
        -f64::from(bounds.y_min) / units * glyph.size,
    )
}

/// The glyph showing `c`.
pub fn glyph_of(c: char) -> u16 {
    u16::try_from(stix().charmap().map(c).unwrap().to_u32()).unwrap()
}

/// The top and bottom of a glyph in the box, `y` down.
pub fn span(glyph: &MathGlyph) -> (f64, f64) {
    let (up, down) = ink(glyph);
    (glyph.y - up, glyph.y + down)
}
