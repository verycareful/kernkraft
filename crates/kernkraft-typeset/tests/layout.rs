// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Paragraphs set in a frame: where lines break (UAX #14), the order of
//! bidirectional text (UAX #9), line and paragraph spacing, alignment and
//! the features of the font. Text is set in Calibri, for which the bundled
//! Carlito stands in with the same widths, ascent and descent.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use kernkraft_font::FontList;
use kernkraft_typeset::fonts::{FontRequest, FontSet};
use kernkraft_typeset::frame::Frame;
use kernkraft_typeset::line::TextLayout;
use kernkraft_typeset::paragraph::{
    layout, Align, Caps, FontSpec, Paragraph, ParagraphStyle, Run, Spacing,
};
use kernkraft_typeset::TypesetError;

const SIZE: f64 = 18.0;
/// The single line height of text is its size times this, as PowerPoint's
/// PDF export places it.
const SINGLE: f64 = 1.2;
/// `usWinAscent` and `usWinDescent` of Calibri, in units of 2048.
const ASCENT: f64 = 1950.0;
const DESCENT: f64 = 550.0;
/// A frame wide enough for any line of the tests.
const WIDE: f64 = 10_000.0;
/// Room to spare when a frame is as wide as a piece of text.
const SPARE: f64 = 0.01;
const TOLERANCE: f64 = 1e-6;

fn fonts() -> FontSet {
    FontSet::new(Vec::new(), Arc::new(FontList::default()))
}

fn run(text: &str) -> Run {
    Run {
        text: text.to_owned(),
        font: FontSpec {
            family: "Calibri".to_owned(),
            bold: false,
            italic: false,
        },
        size: SIZE,
        spacing: 0.0,
        baseline: 0.0,
        caps: Caps::None,
        language: None,
        kern: true,
        inline: None,
    }
}

fn styled(text: &str, style: ParagraphStyle) -> Paragraph {
    Paragraph {
        runs: vec![run(text)],
        style,
    }
}

fn plain(text: &str) -> Paragraph {
    styled(text, ParagraphStyle::default())
}

fn set(paragraphs: &[Paragraph], width: f64) -> TextLayout {
    layout(paragraphs, &Frame::new(width, WIDE), &fonts()).unwrap()
}

/// The width of one line of `text`.
fn width_of(text: &str) -> f64 {
    set(&[plain(text)], WIDE).lines[0].rect.width
}

/// The text of each line.
fn lines_of<'a>(layout: &TextLayout, text: &'a str) -> Vec<&'a str> {
    layout
        .lines
        .iter()
        .map(|l| &text[l.range.clone()])
        .collect()
}

/// The lines of `text` in a frame as wide as `fits`.
fn broken<'a>(text: &'a str, fits: &str) -> Vec<&'a str> {
    lines_of(&set(&[plain(text)], width_of(fits) + SPARE), text)
}

/// The clusters of a line's glyphs, from the left.
fn from_the_left(layout: &TextLayout, line: usize) -> Vec<usize> {
    let glyphs = &layout.glyphs[layout.lines[line].glyphs.clone()];
    let mut placed: Vec<_> = glyphs.iter().map(|g| (g.x, g.cluster)).collect();
    placed.sort_by(|a, b| a.0.total_cmp(&b.0));
    placed.into_iter().map(|(_, cluster)| cluster).collect()
}

fn close(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < TOLERANCE,
        "{actual} is not {expected}"
    );
}

#[test]
fn breaks_where_uax14_allows() {
    // A line may end after a hyphen (LB21, LB31), not after an opening
    // parenthesis (LB14), not beside a no-break space (LB12) and always at a
    // vertical tab (LB4, LB5).
    assert_eq!(
        broken("aaa well-known", "aaa well-"),
        ["aaa well-", "known"]
    );
    assert_eq!(broken("aaa (bbbb)", "(bbbb)"), ["aaa ", "(bbbb)"]);
    assert_eq!(
        broken("x aaa\u{a0}bbb", "aaa\u{a0}bbb"),
        ["x ", "aaa\u{a0}bbb"]
    );
    assert_eq!(broken("aa\u{b}bb", "aaaaaaaa"), ["aa\u{b}", "bb"]);
    // PowerPoint also ends a line after a space that UAX #14 would keep.
    assert_eq!(broken("aaaa ; b", "aaaa "), ["aaaa ", "; b"]);
    assert_eq!(
        broken("aaaa \"b\" (cccc)", "aaaa \"b\" "),
        ["aaaa \"b\" ", "(cccc)"]
    );
    assert_eq!(broken("aa\u{b}", "aaaaaaaa"), ["aa\u{b}", ""]);
}

#[test]
fn trailing_spaces_hang() {
    let text = "aaa    aaa";
    let width = width_of("aaa") + SPARE;
    let right = ParagraphStyle {
        align: Align::Right,
        ..ParagraphStyle::default()
    };
    let set = set(&[styled(text, right)], width);
    assert_eq!(lines_of(&set, text), ["aaa    ", "aaa"]);
    close(set.lines[0].rect.width, width_of("aaa"));
    close(set.lines[0].rect.x, SPARE);
    close(set.glyphs[0].x, SPARE);
}

#[test]
fn a_word_longer_than_the_line_breaks_inside() {
    let text = "abcdefghij";
    let width = width_of("abcd") + SPARE;
    let set_in = set(&[plain(text)], width);
    let lines = lines_of(&set_in, text);
    assert_eq!(lines[0], "abcd");
    assert_eq!(lines.concat(), text);
    assert!(set_in.lines.iter().all(|l| l.rect.width <= width));

    let text = "xx abcdefgh";
    assert_eq!(broken(text, "xx abcd")[0], "xx ");
    let anywhere = ParagraphStyle {
        latin_break: true,
        ..ParagraphStyle::default()
    };
    let set_in = set(&[styled(text, anywhere)], width_of("xx abcd") + SPARE);
    assert_eq!(lines_of(&set_in, text)[0], "xx abcd");
}

#[test]
fn mixed_direction_line_orders_by_uax9() {
    // Two Hebrew words in Latin text: the two words and the space between
    // them read from the right.
    let set_in = set(&[plain("abc אבג דהו def")], WIDE);
    assert_eq!(
        from_the_left(&set_in, 0),
        [0, 1, 2, 3, 15, 13, 11, 10, 8, 6, 4, 17, 18, 19, 20]
    );
    // A Latin word in a right-to-left paragraph.
    let rtl = ParagraphStyle {
        rtl: true,
        align: Align::Right,
        ..ParagraphStyle::default()
    };
    let set_in = set(&[styled("אבג abc דהו", rtl)], WIDE);
    assert_eq!(
        from_the_left(&set_in, 0),
        [15, 13, 11, 10, 7, 8, 9, 6, 4, 2, 0]
    );
    close(set_in.lines[0].rect.x + set_in.lines[0].rect.width, WIDE);
}

#[test]
fn line_spacing_percent_uses_font_ascent_and_descent() {
    let baselines = |line: Spacing, sizes: [f64; 2]| {
        let mut first = run("a");
        first.size = sizes[0];
        let mut second = run("a\u{b}a");
        second.size = sizes[1];
        let style = ParagraphStyle {
            line,
            ..ParagraphStyle::default()
        };
        let set_in = set(
            &[Paragraph {
                runs: vec![first, second],
                style,
            }],
            WIDE,
        );
        [set_in.lines[0].baseline, set_in.lines[1].baseline]
    };
    let single = SINGLE * SIZE;
    let ascent = single * ASCENT / (ASCENT + DESCENT);
    let [first, second] = baselines(Spacing::Percent(100.0), [SIZE, SIZE]);
    close(first, ascent);
    close(second, single + ascent);

    // At any other spacing the baseline is three quarters down the line.
    let [first, second] = baselines(Spacing::Percent(90.0), [SIZE, SIZE]);
    close(first, 0.75 * 0.9 * single);
    close(second, 1.75 * 0.9 * single);
    let [first, second] = baselines(Spacing::Points(40.0), [SIZE, SIZE]);
    close(first, 30.0);
    close(second, 70.0);

    // The largest size on a line gives the line its height.
    let [first, _] = baselines(Spacing::Percent(100.0), [30.0, 10.0]);
    close(first, SINGLE * 30.0 * ASCENT / (ASCENT + DESCENT));
}

#[test]
fn paragraph_spacing_goes_between_paragraphs_only() {
    let spaced = |before, after| {
        let style = ParagraphStyle {
            before,
            after,
            ..ParagraphStyle::default()
        };
        let paragraphs = [styled("a", style.clone()), styled("a", style)];
        set(&paragraphs, WIDE)
    };
    let single = SINGLE * SIZE;
    let set_in = spaced(Spacing::Percent(20.0), Spacing::Points(0.0));
    close(set_in.lines[0].rect.y, 0.0);
    close(set_in.lines[1].rect.y, single + 0.2 * single);
    let set_in = spaced(Spacing::Points(2.0), Spacing::Points(6.0));
    close(set_in.lines[1].rect.y, single + 8.0);
    close(set_in.height, 2.0 * single + 8.0);
}

#[test]
fn margins_and_indent_set_the_first_line_apart() {
    let style = ParagraphStyle {
        margin_left: 30.0,
        indent: -20.0,
        ..ParagraphStyle::default()
    };
    let text = "aaaa\u{b}aaaa";
    let set_in = set(&[styled(text, style)], WIDE);
    close(set_in.lines[0].rect.x, 10.0);
    close(set_in.lines[1].rect.x, 30.0);
    let rtl = ParagraphStyle {
        rtl: true,
        align: Align::Right,
        margin_right: 30.0,
        indent: 20.0,
        ..ParagraphStyle::default()
    };
    let set_in = set(&[styled(text, rtl)], WIDE);
    close(
        set_in.lines[0].rect.x + set_in.lines[0].rect.width,
        WIDE - 50.0,
    );
    close(
        set_in.lines[1].rect.x + set_in.lines[1].rect.width,
        WIDE - 30.0,
    );
}

#[test]
fn justify_leaves_the_last_line() {
    let text = "one two three four five six seven eight nine ten";
    let width = width_of("one two three ") + 5.0;
    let justified = ParagraphStyle {
        align: Align::Justify,
        ..ParagraphStyle::default()
    };
    let set_in = set(&[styled(text, justified.clone())], width);
    let lines = lines_of(&set_in, text);
    assert!(lines.len() >= 3);
    let (last, rest) = set_in.lines.split_last().unwrap();
    for line in rest {
        close(line.rect.width, width);
    }
    close(last.rect.width, width_of(lines[lines.len() - 1].trim_end()));

    // A line ended by a break is not spread either.
    let set_in = set(&[styled("a b\u{b}c", justified)], width);
    close(set_in.lines[0].rect.width, width_of("a b"));

    let distributed = ParagraphStyle {
        align: Align::Distributed,
        ..ParagraphStyle::default()
    };
    let set_in = set(&[styled("a b", distributed)], width);
    close(set_in.lines[0].rect.width, width);
}

#[test]
fn kerning_and_ligatures_follow_the_font() {
    let without = |text: &str| {
        let mut unkerned = run(text);
        unkerned.kern = false;
        let paragraph = Paragraph {
            runs: vec![unkerned],
            style: ParagraphStyle::default(),
        };
        set(&[paragraph], WIDE).lines[0].rect.width
    };
    // Carlito kerns the pair AV, as Calibri does.
    assert!(width_of("AVAVAV") < without("AVAVAV") - 1.0);
    close(without("AVAVAV"), 3.0 * (width_of("A") + width_of("V")));

    // The font offers a ligature for `ffi`, which PowerPoint does not use.
    let fonts = fonts();
    let set_in = layout(&[plain("office")], &Frame::new(WIDE, WIDE), &fonts).unwrap();
    assert_eq!(set_in.glyphs.len(), "office".len());
    let face = fonts.face(set_in.glyphs[0].face).unwrap();
    let ligated = face
        .shaper()
        .shape(
            "office",
            false,
            unicode_script::Script::Latin,
            kernkraft_typeset::shape::Features {
                kerning: true,
                optional_ligatures: true,
                vertical_forms: false,
                script_level: 0,
            },
        )
        .unwrap();
    assert!(ligated.len() < "office".len());
}

#[test]
fn letter_spacing_follows_each_character() {
    let mut spaced = run("abc");
    spaced.spacing = 2.0;
    let paragraph = Paragraph {
        runs: vec![spaced],
        style: ParagraphStyle::default(),
    };
    close(
        set(&[paragraph], WIDE).lines[0].rect.width,
        width_of("abc") + 3.0 * 2.0,
    );
}

#[test]
fn superscript_is_smaller_and_raised() {
    let mut raised = run("2");
    raised.baseline = 30.0;
    let paragraph = Paragraph {
        runs: vec![run("x"), raised],
        style: ParagraphStyle::default(),
    };
    let set_in = set(&[paragraph], WIDE);
    let line = &set_in.lines[0];
    close(line.rect.height, SINGLE * SIZE);
    close(set_in.glyphs[0].y, line.baseline);
    close(set_in.glyphs[1].y, line.baseline - 0.3 * SIZE);
    close(set_in.glyphs[1].size, SIZE * 2.0 / 3.0);
    assert_eq!(set_in.glyphs[1].run, 1);
}

#[test]
fn a_soft_hyphen_shows_only_where_the_line_breaks() {
    let text = "aaa bb\u{ad}cccc";
    let set_in = set(&[plain(text)], width_of("aaa bb-") + SPARE);
    assert_eq!(lines_of(&set_in, text), ["aaa bb\u{ad}", "cccc"]);
    close(set_in.lines[0].rect.width, width_of("aaa bb-"));
    close(
        set(&[plain(text)], WIDE).lines[0].rect.width,
        width_of("aaa bbcccc"),
    );
}

#[test]
fn capitals_keep_the_places_of_their_letters() {
    let mut capitals = run("aße");
    capitals.caps = Caps::All;
    let paragraph = Paragraph {
        runs: vec![capitals],
        style: ParagraphStyle::default(),
    };
    let set_in = set(&[paragraph], WIDE);
    close(set_in.lines[0].rect.width, width_of("ASSE"));
    assert_eq!(from_the_left(&set_in, 0), [0, 1, 1, 3]);
    assert_eq!(set_in.lines[0].range, 0..4);
}

#[test]
fn east_asian_line_start_rules() {
    // The bundled fonts have no kana, so each character is drawn as the
    // missing glyph, which is one width; where lines break is by character.
    let five = "あいうえお";
    // An ideographic full stop does not start a line, and an opening corner
    // bracket does not end one (UAX #14, LB13 and LB14).
    assert_eq!(broken("あいうえお。か", five), ["あいうえ", "お。か"]);
    assert_eq!(broken("あいうえ「お」", five), ["あいうえ", "「お」"]);

    // A full stop that may hang stays on the line it closes (W3C,
    // Requirements for Japanese Text Layout, 3.8.2).
    let hanging = ParagraphStyle {
        hanging_punctuation: true,
        ..ParagraphStyle::default()
    };
    let width = width_of(five) + SPARE;
    let set_in = set(&[styled("あいうえお。", hanging.clone())], width);
    assert_eq!(set_in.lines.len(), 1);
    close(set_in.lines[0].rect.width, width_of(five));
    let set_in = set(&[styled("あいうえおか", hanging)], width);
    assert_eq!(set_in.lines.len(), 2);

    let fonts = fonts();
    let request = FontRequest {
        family: "Calibri",
        bold: false,
        italic: false,
        text: "あ",
        language: None,
    };
    fonts.choose(&request).unwrap();
    assert_eq!(fonts.missing(), ['あ']);
}

/// The paragraphs of a shape in the text dump of a deck PowerPoint laid out,
/// one for each carriage return.
fn dumped(shape: &serde_json::Value) -> Vec<Paragraph> {
    let mut paragraphs = vec![Vec::new()];
    for dumped in shape["runs"].as_array().unwrap() {
        let pieces = dumped["text"].as_str().unwrap().split('\r');
        for (index, piece) in pieces.enumerate() {
            if index > 0 {
                paragraphs.push(Vec::new());
            }
            if !piece.is_empty() {
                let mut part = run(piece);
                part.font = FontSpec {
                    family: dumped["font"].as_str().unwrap().to_owned(),
                    bold: dumped["bold"].as_bool().unwrap(),
                    italic: dumped["italic"].as_bool().unwrap(),
                };
                part.size = dumped["size"].as_f64().unwrap();
                paragraphs.last_mut().unwrap().push(part);
            }
        }
    }
    paragraphs
        .into_iter()
        .map(|runs| Paragraph {
            runs: if runs.is_empty() { vec![run("")] } else { runs },
            style: ParagraphStyle::default(),
        })
        .collect()
}

/// The families of the reference deck whose stand-ins have their widths.
const SAME_WIDTHS: [&str; 5] = [
    "Calibri",
    "Cambria",
    "Arial",
    "Times New Roman",
    "Courier New",
];

/// How far the widths of a stand-in may be from those of the family it
/// stands in for, as a part of a line: the two have the same advances but
/// not the same kerning pairs.
const STAND_IN_KERNING: f64 = 0.002;

#[test]
#[ignore = "needs the reference decks: KERN_REFERENCE_DIR"]
fn lines_break_where_powerpoint_breaks_them() {
    let Some(reference) = std::env::var_os("KERN_REFERENCE_DIR") else {
        eprintln!("skipped: KERN_REFERENCE_DIR is not set");
        return;
    };
    let path = std::path::Path::new(&reference).join("made/fonts/text.json");
    let dump: serde_json::Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let (mut shapes, mut lines, mut close_calls) = (0, 0, 0);
    for shape in dump["shapes"].as_array().unwrap() {
        let family = shape["runs"][0]["font"].as_str().unwrap();
        if !SAME_WIDTHS.contains(&family) {
            continue;
        }
        let number = |v: &serde_json::Value| v.as_f64().unwrap();
        let margins = &shape["margins"];
        let width = number(&shape["width"]) - number(&margins["left"]) - number(&margins["right"]);
        let paragraphs = dumped(shape);
        let ours = |width: f64| -> Vec<String> {
            set(&paragraphs, width)
                .lines
                .iter()
                .map(|line| {
                    let paragraph = &paragraphs[line.paragraph];
                    paragraph.runs[0].text[line.range.clone()].to_owned()
                })
                .collect()
        };
        let theirs: Vec<&str> = shape["lines"]
            .as_array()
            .unwrap()
            .iter()
            .map(|line| line["text"].as_str().unwrap().trim_end_matches('\r'))
            .collect();
        // A line that fills the frame to within what the kerning of a
        // stand-in can change may go either way.
        if ours(width) != theirs {
            assert_eq!(
                ours(width * (1.0 - STAND_IN_KERNING)),
                theirs,
                "slide {}",
                shape["slide"]
            );
            close_calls += 1;
        }
        shapes += 1;
        lines += theirs.len();
    }
    println!("compared {lines} lines of {shapes} shapes, {close_calls} of them close calls");
    assert!(shapes > 0, "the deck has no shape to compare");
}

#[test]
fn what_is_not_laid_out_is_said() {
    let fails =
        |paragraph: Paragraph| layout(&[paragraph], &Frame::new(WIDE, WIDE), &fonts()).unwrap_err();
    assert_eq!(
        fails(Paragraph {
            runs: Vec::new(),
            style: ParagraphStyle::default(),
        }),
        TypesetError::EmptyParagraph
    );
    let mut sizeless = run("a");
    sizeless.size = f64::NAN;
    assert_eq!(
        fails(Paragraph {
            runs: vec![sizeless],
            style: ParagraphStyle::default(),
        }),
        TypesetError::BadMeasure("a run's size")
    );
    assert_eq!(
        layout(&[plain("a")], &Frame::new(f64::INFINITY, WIDE), &fonts()).unwrap_err(),
        TypesetError::BadMeasure("the frame's width")
    );
}

#[test]
fn odd_text_and_narrow_frames_are_still_laid_out() {
    let empty = set(&[plain("")], WIDE);
    assert_eq!(empty.lines.len(), 1);
    close(empty.height, SINGLE * SIZE);

    for text in [
        "   ",
        "\n\n",
        "a\r\nb",
        "\u{200d}\u{301}",
        "\u{1d}a\u{2029}b",
    ] {
        for width in [0.0, 1.0, WIDE] {
            let set_in = set(&[plain(text)], width);
            let held: String = lines_of(&set_in, text).concat();
            assert_eq!(held, text, "{text:?} at {width}");
        }
    }
    assert_eq!(set(&[plain("abc")], 0.0).lines.len(), 3);
    // A line of nothing but spaces still starts at the margin.
    close(set(&[plain("   ")], WIDE).glyphs[0].x, 0.0);
    let far = ParagraphStyle {
        indent: -100.0,
        margin_right: 1000.0,
        ..ParagraphStyle::default()
    };
    assert_eq!(set(&[styled("ab", far)], 10.0).lines.len(), 2);
}

/// Where PowerPoint's PDF export puts things, in points from the frame's
/// left edge; it rounds each glyph to its own grid.
const AS_EXPORTED: f64 = 0.5;

/// The `x` of the glyph of the character at byte `cluster`.
fn x_of(layout: &TextLayout, cluster: usize) -> f64 {
    layout
        .glyphs
        .iter()
        .find(|g| g.cluster == cluster)
        .unwrap()
        .x
}

#[test]
fn small_capitals_are_drawn_as_powerpoint_draws_them() {
    let text = "One Line in Small Capitals: the Ferry Leaves at Noon.";
    let mut small = run(text);
    small.caps = Caps::Small;
    let set_in = set(
        &[Paragraph {
            runs: vec![small],
            style: ParagraphStyle::default(),
        }],
        WIDE,
    );
    // Capitals and punctuation keep their size; small letters are 0.8 of it.
    for (cluster, size) in [(0, SIZE), (1, 0.8 * SIZE), (3, SIZE), (26, SIZE)] {
        let glyph = set_in.glyphs.iter().find(|g| g.cluster == cluster).unwrap();
        close(glyph.size, size);
    }
    for (cluster, exported) in [
        (4, 32.3),
        (9, 63.86),
        (12, 80.9),
        (18, 125.9),
        (26, 181.58),
        (52, 366.17),
    ] {
        let x = x_of(&set_in, cluster);
        assert!((x - exported).abs() < AS_EXPORTED, "{cluster}: {x}");
    }
}

#[test]
fn a_distributed_single_word_is_spread_between_its_letters() {
    let mut word = run("Lighthouse");
    word.size = 24.0;
    let style = ParagraphStyle {
        align: Align::Distributed,
        ..ParagraphStyle::default()
    };
    let set_in = set(
        &[Paragraph {
            runs: vec![word],
            style,
        }],
        585.6,
    );
    let exported = [
        0.0, 63.24, 122.04, 186.48, 252.12, 313.32, 379.2, 445.08, 510.96, 573.48,
    ];
    for (cluster, exported) in exported.into_iter().enumerate() {
        let x = x_of(&set_in, cluster);
        assert!((x - exported).abs() < AS_EXPORTED, "{cluster}: {x}");
    }
}
