// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! WordArt: letters bent between or along the paths of a text warp.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::Arc;

use common::{element, parse, theme};
use kernkraft_drawing::{
    read_text, set_text, text_steps, warp_names, ColourMap, DrawingError, Frame, Palette,
    StyleText, Surroundings, TextContext, TextPlace, TextSource, Theme,
};
use kernkraft_font::FontList;
use kernkraft_scene::{Path, Rect, Segment, Step};
use kernkraft_typeset::fonts::FontSet;

const BOX: Rect = Rect {
    x: 0.0,
    y: 0.0,
    width: 400.0,
    height: 200.0,
};

/// The steps of `lines` in a box with no insets under this warp.
fn steps(warp: &str, lines: &[&str]) -> Result<Vec<Step>, DrawingError> {
    let paragraphs: String = lines
        .iter()
        .map(|line| format!("<a:p><a:r><a:rPr sz=\"3600\"/><a:t>{line}</a:t></a:r></a:p>"))
        .collect();
    let warp = if warp.is_empty() {
        String::new()
    } else {
        format!("<a:prstTxWarp prst=\"{warp}\"><a:avLst/></a:prstTxWarp>")
    };
    let doc = element(
        "txBody",
        "",
        &format!(
            "<a:bodyPr lIns=\"0\" tIns=\"0\" rIns=\"0\" bIns=\"0\">{warp}</a:bodyPr>{paragraphs}"
        ),
    );
    let theme = Theme::read(&parse(&theme())).unwrap();
    let style = StyleText::default();
    let text = read_text(
        &TextSource {
            doc: &doc,
            body: doc.root(),
            inherited: &[],
            style: &style,
        },
        &TextContext {
            theme: &theme,
            fonts: &FontSet::new(Vec::new(), Arc::new(FontList::default())),
            fields: &|_| None,
            pictures: &|_| None,
        },
    )?;
    let fonts = FontSet::new(Vec::new(), Arc::new(FontList::default()));
    let around = Surroundings {
        palette: Palette::new(&theme.colours, ColourMap::default()),
        frame: Frame::upright(BOX),
        group: None,
        pictures: &|_| None,
    };
    let layout = set_text(&text, BOX, &fonts)?;
    text_steps(&text, &layout, &fonts, &TextPlace::upright(BOX), &around)
}

fn points(path: &Path) -> impl Iterator<Item = (f64, f64)> + '_ {
    path.segments.iter().filter_map(|s| match *s {
        Segment::MoveTo(p) | Segment::LineTo(p) => Some(p),
        _ => None,
    })
}

/// Left, top, right and bottom of all that is filled.
fn bounds(steps: &[Step]) -> (f64, f64, f64, f64) {
    steps
        .iter()
        .flat_map(|step| match step {
            Step::Fill { path, .. } => points(path).collect::<Vec<_>>(),
            _ => Vec::new(),
        })
        .fold(
            (f64::MAX, f64::MAX, f64::MIN, f64::MIN),
            |(a, b, c, d), (x, y)| (a.min(x), b.min(y), c.max(x), d.max(y)),
        )
}

fn glyphs(steps: &[Step]) -> Vec<(u32, i64, i64)> {
    steps
        .iter()
        .flat_map(|step| match step {
            Step::Glyphs { glyphs, .. } => glyphs
                .iter()
                .map(|g| (g.id.0.into(), (g.x * 100.0) as i64, (g.y * 100.0) as i64))
                .collect(),
            _ => Vec::new(),
        })
        .collect()
}

#[test]
fn text_no_shape_is_the_plain_layout() {
    let plain = steps("", &["Word art"]).unwrap();
    let none = steps("textNoShape", &["Word art"]).unwrap();
    assert!(!glyphs(&plain).is_empty());
    assert_eq!(glyphs(&plain), glyphs(&none));
}

#[test]
fn plain_text_is_stretched_over_the_box() {
    let drawn = steps("textPlain", &["WARP"]).unwrap();
    let (left, top, right, bottom) = bounds(&drawn);
    // PowerPoint's export of a plain warp: the ink reaches every edge of the
    // shape's box.
    assert!(
        left.abs() < 0.5 && (right - 400.0).abs() < 0.5,
        "{left} {right}"
    );
    assert!(
        top.abs() < 0.5 && (bottom - 200.0).abs() < 0.5,
        "{top} {bottom}"
    );
}

#[test]
fn text_on_an_arch_follows_it_without_being_stretched() {
    let drawn = steps("textArchUp", &["IIIIIIIIIIIIIIIIIII"]).unwrap();
    let (_, top, _, bottom) = bounds(&drawn);
    // Letters stand along the upper half of the ellipse, the middle ones at
    // its top, the ends lower down.
    assert!(top < 5.0, "{top}");
    assert!(bottom > top + 30.0, "{bottom}");
    assert!(bottom < 190.0, "{bottom}");
}

#[test]
fn two_pairs_of_paths_take_a_paragraph_each() {
    // As PowerPoint exports it, one paragraph stands in the first pair only.
    let one = bounds(&steps("textDeflateInflate", &["AAAA"]).unwrap());
    assert!(one.1 < 1.0 && one.3 < 130.0, "{one:?}");
    let two = bounds(&steps("textDeflateInflate", &["AAAA", "BBBB"]).unwrap());
    assert!(two.1 < 1.0 && two.3 > 199.0, "{two:?}");
}

#[test]
fn every_warp_draws_finite_letters() {
    assert_eq!(warp_names().count(), 40);
    for name in warp_names() {
        let drawn = steps(name, &["one", "two", "three"]).unwrap_or_else(|e| panic!("{name}: {e}"));
        let (left, top, right, bottom) = bounds(&drawn);
        assert!(
            left.is_finite() && right.is_finite() && left < right,
            "{name}"
        );
        assert!(
            top.is_finite() && bottom.is_finite() && top < bottom,
            "{name}"
        );
    }
}

#[test]
fn an_unknown_warp_is_an_error() {
    assert!(matches!(
        steps("textNothing", &["x"]),
        Err(DrawingError::UnknownShape(_))
    ));
}
