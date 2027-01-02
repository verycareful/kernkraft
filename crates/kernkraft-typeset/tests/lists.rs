// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Bullets, numbering and tab stops. Where a tab or a bullet puts text is
//! worked out from the widths of the pieces set on their own; that a right,
//! centre or decimal stop counts from the frame's edge, and that a bullet
//! wider than its hanging indent pushes the text on, is as PowerPoint's PDF
//! export shows it.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod text;

use kernkraft_typeset::bullet::{Bullet, BulletKind, BulletSize};
use kernkraft_typeset::line::TextLayout;
use kernkraft_typeset::number::NumberScheme;
use kernkraft_typeset::paragraph::{Align, Paragraph, ParagraphStyle};
use kernkraft_typeset::tabs::{Tab, TabAlign};
use text::{close, fonts, frame, plain, set, styled, width_of, WIDE};

const STOP: f64 = 350.0;

fn tabbed(text: &str, align: TabAlign) -> Paragraph {
    styled(
        text,
        ParagraphStyle {
            tabs: vec![Tab {
                position: STOP,
                align,
            }],
            ..ParagraphStyle::default()
        },
    )
}

/// The `x` of the glyph of the character at byte `cluster` on line `line`.
fn at(layout: &TextLayout, line: usize, cluster: usize) -> f64 {
    layout.glyphs[layout.lines[line].glyphs.clone()]
        .iter()
        .find(|g| g.cluster == cluster && !g.bullet)
        .unwrap()
        .x
}

#[test]
fn right_centre_and_decimal_tabs_line_up() {
    for (align, held) in [
        (TabAlign::Left, 0.0),
        (TabAlign::Right, width_of("1234.75")),
        (TabAlign::Center, width_of("1234.75") / 2.0),
        (TabAlign::Decimal, width_of("1234")),
    ] {
        let set_in = set(&[tabbed("\t1234.75", align)], WIDE);
        close(at(&set_in, 0, 1), STOP - held);
    }
    // A number with no point stands before a decimal stop.
    let set_in = set(&[tabbed("\t12", TabAlign::Decimal)], WIDE);
    close(at(&set_in, 0, 1), STOP - width_of("12"));
}

#[test]
fn tabs_past_the_last_stop_go_to_the_default_ones() {
    // 72 points apart (defTabSz of 914400 EMU).
    let set_in = set(&[plain("a\tb\tc")], WIDE);
    close(at(&set_in, 0, 2), 72.0);
    close(at(&set_in, 0, 4), 144.0);
    let set_in = set(&[tabbed("\ta\tb", TabAlign::Left)], WIDE);
    close(at(&set_in, 0, 3), 360.0);
    assert!(fonts().missing().is_empty());
    assert!(set_in
        .glyphs
        .iter()
        .all(|g| g.cluster != 0 && g.cluster != 2));
}

#[test]
fn a_tab_counts_towards_where_the_line_ends() {
    let text = "a\tbb";
    let set_in = set(&[plain(text)], 72.0 + width_of("bb") - 1.0);
    assert!(set_in.lines.len() > 1);
    let set_in = set(&[plain(text)], 72.0 + width_of("bb") + 1.0);
    assert_eq!(set_in.lines.len(), 1);
}

fn bulleted(text: &str, kind: BulletKind, level: u8) -> Paragraph {
    styled(
        text,
        ParagraphStyle {
            margin_left: 36.0,
            indent: -36.0,
            bullet: Some(Bullet {
                kind,
                font: None,
                size: BulletSize::Text,
            }),
            level,
            ..ParagraphStyle::default()
        },
    )
}

fn numbered(level: u8, start_at: u32) -> Paragraph {
    let kind = BulletKind::Number {
        scheme: NumberScheme::ArabicPeriod,
        start_at,
    };
    bulleted("x", kind, level)
}

/// How many glyphs the label of each paragraph has, and the label's glyph ids.
fn labels(layout: &TextLayout) -> Vec<Vec<u16>> {
    layout
        .lines
        .iter()
        .map(|line| {
            layout.glyphs[line.glyphs.clone()]
                .iter()
                .filter(|g| g.bullet)
                .map(|g| g.id.0)
                .collect()
        })
        .collect()
}

#[test]
fn numbering_restarts_after_a_shallower_level() {
    let digit = |text: &str| -> Vec<u16> {
        set(&[plain(text)], WIDE)
            .glyphs
            .iter()
            .map(|g| g.id.0)
            .collect()
    };
    let paragraphs = [
        numbered(0, 1),
        numbered(1, 1),
        numbered(1, 1),
        numbered(0, 1),
        numbered(1, 1),
        plain("x"),
        numbered(0, 1),
        numbered(0, 5),
        bulleted("", BulletKind::Character("-".to_owned()), 0),
        numbered(0, 5),
    ];
    let expected: Vec<Vec<u16>> = ["1.", "1.", "2.", "2.", "1.", "", "1.", "5.", "", "6."]
        .into_iter()
        .map(|label| {
            if label.is_empty() {
                Vec::new()
            } else {
                digit(label)
            }
        })
        .collect();
    assert_eq!(labels(&set(&paragraphs, WIDE)), expected);
}

#[test]
fn a_bullet_hangs_before_the_text_and_a_wide_one_pushes_it_on() {
    let text = "one two";
    let dot = bulleted(text, BulletKind::Character("•".to_owned()), 0);
    let set_in = set(&[dot], WIDE);
    close(set_in.lines[0].rect.x, 36.0);
    let glyphs = &set_in.glyphs;
    assert!(glyphs[0].bullet);
    close(glyphs[0].x, 0.0);
    close(at(&set_in, 0, 0), 36.0);

    let wide = "(wwww)";
    let long = bulleted(text, BulletKind::Character(wide.to_owned()), 0);
    let set_in = set(&[long], WIDE);
    close(set_in.lines[0].rect.x, width_of(wide));
    close(set_in.glyphs[0].x, 0.0);

    // The bullet takes room from the first line only, and goes where an
    // aligned line goes.
    let mut centred = bulleted("x", BulletKind::Character("•".to_owned()), 0);
    centred.style.align = Align::Center;
    let set_in = set(&[centred], 400.0);
    let line = set_in.lines[0].rect;
    close(line.x, 36.0 + (400.0 - 36.0 - line.width) / 2.0);
    close(set_in.glyphs[0].x, line.x - 36.0);
}

#[test]
fn a_picture_bullet_is_as_high_as_its_size() {
    let mut paragraph = bulleted("x", BulletKind::Picture { aspect: 2.0 }, 0);
    if let Some(bullet) = &mut paragraph.style.bullet {
        bullet.size = BulletSize::Percent(50.0);
    }
    let set_in = set(&[paragraph], WIDE);
    let picture = set_in.pictures[0].rect;
    close(picture.height, 9.0);
    close(picture.width, 18.0);
    close(picture.x, 0.0);
    close(picture.y + picture.height, set_in.lines[0].baseline);
}

#[test]
fn a_right_to_left_bullet_stands_at_the_right() {
    let mut paragraph = bulleted("אבג", BulletKind::Character("•".to_owned()), 0);
    paragraph.style.rtl = true;
    paragraph.style.align = Align::Right;
    paragraph.style.margin_left = 0.0;
    paragraph.style.margin_right = 36.0;
    let set_in = set(&[paragraph], 400.0);
    let line = set_in.lines[0].rect;
    close(line.x + line.width, 364.0);
    let bullet = set_in.glyphs.iter().find(|g| g.bullet).unwrap();
    close(bullet.x + width_of("•"), 400.0);
    let _ = frame(1.0);
}
