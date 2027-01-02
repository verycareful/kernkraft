// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Where the parts of an equation stand, checked against the constants and
//! glyph sizes of the font it is set in.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::*;
use kernkraft_math::{layout, MathBox};
use kernkraft_typeset::paragraph::RAISED_SIZE;
use skrifa::raw::tables::math::MathConstant;

const NEAR: f64 = 1e-6;

fn fraction(num: &str, den: &str) -> String {
    format!(
        "<m:f><m:num>{}</m:num><m:den>{}</m:den></m:f>",
        run(num),
        run(den)
    )
}

#[test]
fn fraction_bar_sits_on_the_axis() {
    let boxed = set(&fraction("1", "2"), true);
    assert_eq!(boxed.rules.len(), 1);
    let rule = boxed.rules[0];
    let axis = constant(MathConstant::AxisHeight);
    assert!((rule.from.1 + axis).abs() < NEAR, "{rule:?}");
    assert!((rule.thickness - constant(MathConstant::FractionRuleThickness)).abs() < NEAR);
    let [num, den] = boxed.glyphs[..] else {
        panic!("two glyphs: {:?}", boxed.glyphs);
    };
    let gap = constant(MathConstant::FractionNumDisplayStyleGapMin);
    assert!(rule.from.1 - rule.thickness / 2.0 - span(&num).1 >= gap - NEAR);
    let gap = constant(MathConstant::FractionDenomDisplayStyleGapMin);
    assert!(span(&den).0 - (rule.from.1 + rule.thickness / 2.0) >= gap - NEAR);
    let shift = constant(MathConstant::FractionNumeratorDisplayStyleShiftUp);
    assert!(-num.y >= shift - NEAR);
    // In a line of text the parts are set as small as scripts.
    let inline = set(&fraction("1", "2"), false);
    let small = SIZE * percent(MathConstant::ScriptPercentScaleDown);
    assert!((inline.glyphs[0].size - small).abs() < NEAR);
}

#[test]
fn delimiters_grow_to_their_content() {
    let content = fraction("a", "b");
    let boxed = set(&format!("<m:d><m:e>{content}</m:e></m:d>"), true);
    let open = boxed.glyphs.first().unwrap();
    let close = boxed.glyphs.last().unwrap();
    assert_ne!(open.id.0, glyph_of('('), "a larger form is taken");
    let inner = set(&content, true);
    let axis = constant(MathConstant::AxisHeight);
    let target = 2.0 * (inner.ascent - axis).max(inner.descent + axis);
    for bracket in [open, close] {
        let (top, bottom) = span(bracket);
        assert!(bottom - top >= 0.901 * target - NEAR, "{top} {bottom}");
        assert!(
            ((top + bottom) / 2.0 + axis).abs() < 1.0,
            "centered on the axis"
        );
    }
    // Around one letter the brackets are the font's own.
    let small = set(&format!("<m:d><m:e>{}</m:e></m:d>", run("a")), true);
    assert_eq!(small.glyphs[0].id.0, glyph_of('('));
    assert!(small.glyphs[0].y.abs() < NEAR);
}

#[test]
fn an_empty_bracket_is_left_out() {
    let boxed = set(
        &format!(
            "<m:d><m:dPr><m:begChr m:val=\"\"/><m:endChr m:val=\"⟩\"/></m:dPr><m:e>{}</m:e></m:d>",
            run("q")
        ),
        true,
    );
    let ids: Vec<u16> = boxed.glyphs.iter().map(|g| g.id.0).collect();
    assert_eq!(ids.len(), 2);
    assert_eq!(ids[1], glyph_of('⟩'));
}

#[test]
fn superscripts_are_small_and_raised() {
    let boxed = set(
        &format!(
            "<m:sSup><m:e>{}</m:e><m:sup>{}</m:sup></m:sSup>",
            run("x"),
            run("2")
        ),
        false,
    );
    let [base, script] = boxed.glyphs[..] else {
        panic!("{:?}", boxed.glyphs);
    };
    assert!(base.y.abs() < NEAR);
    assert!(-script.y >= constant(MathConstant::SuperscriptShiftUp) - NEAR);
    let small = SIZE * percent(MathConstant::ScriptPercentScaleDown);
    assert!((script.size - small).abs() < NEAR, "{}", script.size);
    assert!(script.x > base.x);
}

#[test]
fn a_subscript_and_superscript_keep_apart() {
    let boxed = set(
        &format!(
            "<m:sSubSup><m:e>{}</m:e><m:sub>{}</m:sub><m:sup>{}</m:sup></m:sSubSup>",
            run("x"),
            run("i"),
            run("2")
        ),
        false,
    );
    let [_, sup, sub] = boxed.glyphs[..] else {
        panic!("{:?}", boxed.glyphs);
    };
    let gap = span(&sub).0 - span(&sup).1;
    assert!(
        gap >= constant(MathConstant::SubSuperscriptGapMin) - 1.0,
        "{gap}"
    );
}

#[test]
fn a_display_sum_is_large_with_its_limits_above_and_below() {
    let sum = format!(
        "<m:nary><m:naryPr><m:chr m:val=\"∑\"/></m:naryPr><m:sub>{}</m:sub><m:sup>{}</m:sup><m:e>{}</m:e></m:nary>",
        run("i"),
        run("n"),
        run("x")
    );
    let boxed = set(&sum, true);
    let operator = boxed.glyphs[0];
    assert_ne!(operator.id.0, glyph_of('∑'));
    let (top, bottom) = span(&operator);
    // The font asks for 1800 units and its largest sum is 1325 tall, from
    // 406 below its origin to 919 above: that one is taken.
    assert!(
        (bottom - top - 1.325 * SIZE).abs() < NEAR,
        "{}",
        bottom - top
    );
    let (sup, sub) = (boxed.glyphs[1], boxed.glyphs[2]);
    assert!(span(&sup).1 < top, "{:?} {top}", span(&sup));
    assert!(span(&sub).0 > bottom);
    // In a line of text the limits stand beside an integral.
    let integral = sum.replace('∑', "∫");
    let boxed = set(&integral, false);
    assert!(boxed.glyphs[1].x > boxed.glyphs[0].x);
}

#[test]
fn a_root_covers_its_body() {
    let body = fraction("a", "b");
    let boxed = set(
        &format!("<m:rad><m:radPr><m:degHide/></m:radPr><m:deg/><m:e>{body}</m:e></m:rad>"),
        true,
    );
    let inner = set(&body, true);
    let rule = boxed
        .rules
        .iter()
        .max_by(|a, b| a.to.0.total_cmp(&b.to.0))
        .unwrap();
    let top = boxed
        .rules
        .iter()
        .map(|r| r.from.1)
        .fold(f64::INFINITY, f64::min);
    assert_eq!(boxed.rules.len(), 2);
    assert!(top < -inner.ascent);
    assert!(rule.to.0 - rule.from.0 >= inner.width - NEAR);
    assert!(boxed.descent >= inner.descent - NEAR);
}

#[test]
fn a_matrix_is_centered_with_its_columns_in_line() {
    let row = |a: &str, b: &str| format!("<m:mr><m:e>{}</m:e><m:e>{}</m:e></m:mr>", run(a), run(b));
    let boxed = set(
        &format!("<m:m>{}{}</m:m>", row("1", "2"), row("1", "2")),
        true,
    );
    let [a, b, c, d] = boxed.glyphs[..] else {
        panic!("{:?}", boxed.glyphs);
    };
    assert!((a.x - c.x).abs() < NEAR && (b.x - d.x).abs() < NEAR);
    assert!((a.y - b.y).abs() < NEAR && c.y > a.y);
    let axis = constant(MathConstant::AxisHeight);
    assert!(((boxed.descent - boxed.ascent) / 2.0 + axis).abs() < 1.0);
}

#[test]
fn a_bar_stands_over_its_base_and_a_hidden_phantom_takes_room_only() {
    let barred = set(
        &format!(
            "<m:bar><m:barPr><m:pos m:val=\"top\"/></m:barPr><m:e>{}</m:e></m:bar>",
            run("x")
        ),
        false,
    );
    let plain = set(&run("x"), false);
    assert!(barred.rules[0].from.1 < -plain.ascent);
    let hidden = set(
        &format!(
            "<m:phant><m:phantPr><m:show m:val=\"0\"/></m:phantPr><m:e>{}</m:e></m:phant>",
            run("x")
        ),
        false,
    );
    assert!(hidden.glyphs.is_empty());
    assert!((hidden.width - plain.width).abs() < NEAR);
    assert!((hidden.ascent - plain.ascent).abs() < NEAR);
}

#[test]
fn a_hat_sits_over_its_letter() {
    let boxed = set(&format!("<m:acc><m:e>{}</m:e></m:acc>", run("x")), false);
    let plain = set(&run("x"), false);
    let [letter, hat] = boxed.glyphs[..] else {
        panic!("{:?}", boxed.glyphs);
    };
    assert!(
        span(&hat).1 < span(&letter).0 + 2.0,
        "{:?} {:?}",
        span(&hat),
        span(&letter)
    );
    assert!((boxed.width - plain.width).abs() < NEAR);
}

#[test]
fn lines_break_before_operators_and_relations() {
    let chunks = chunks(&run("a=b+c"), false);
    assert_eq!(chunks.len(), 3);
    let widths: f64 = chunks.iter().map(|c| c.boxed.width).sum();
    assert!(widths > 0.0 && chunks.iter().all(|c| !c.forced));
    // A minus sign with nothing before it is no operator.
    assert_eq!(common::chunks(&run("-a"), false).len(), 1);
}

#[test]
fn elements_are_read_with_their_defaults() {
    use kernkraft_math::{Justification, Node};
    let para = para(&format!(
        "<m:oMathParaPr><m:jc m:val=\"left\"/></m:oMathParaPr><m:oMath><m:nary><m:e>{}</m:e></m:nary><m:d><m:e/></m:d></m:oMath>",
        run("x")
    ));
    assert!(para.display);
    assert_eq!(para.justification, Justification::Left);
    let [Node::Nary(nary), Node::Delimiter(d)] = &para.equations[0].nodes[..] else {
        panic!("{:?}", para.equations);
    };
    // An operator that names no character is an integral, whose limits stand
    // beside it.
    assert_eq!((nary.operator, nary.under_over), ('∫', false));
    assert_eq!((d.open, d.close, d.grow), (Some('('), Some(')'), true));
}

#[test]
fn bracketed_groups_stand_against_their_neighbours() {
    let group = format!("<m:d><m:e>{}</m:e></m:d>", run("x"));
    let one = set(&group, false);
    let two = set(&format!("{}{group}{group}", run("a")), false);
    let letter = set(&run("a"), false);
    assert!((two.width - letter.width - 2.0 * one.width).abs() < NEAR);
}

#[test]
fn a_line_may_break_inside_brackets_and_what_a_sum_takes() {
    let group = format!("<m:d><m:e>{}</m:e></m:d>", run("a−b"));
    let sum =
        format!("<m:nary><m:naryPr><m:chr m:val=\"∑\"/></m:naryPr><m:e>{group}</m:e></m:nary>");
    let parts = chunks(&sum, true);
    // The sum and the opening bracket with `a`, then the minus sign on.
    assert_eq!(parts.len(), 2);
    let glyphs: usize = parts.iter().map(|c| c.boxed.glyphs.len()).sum();
    assert_eq!(glyphs, 6);
    assert_eq!(parts[1].boxed.glyphs.len(), 3);
}

/// One run of one letter, set with its run properties' `baseline`.
fn raised(baseline: f64) -> MathBox {
    let mut styles = styles();
    styles[0].baseline = baseline;
    let para = para(&format!("<m:oMath>{}</m:oMath>", run("2")));
    let mut chunks = layout(&para.equations[0], false, &styles, &fonts()).unwrap();
    chunks.remove(0).boxed
}

#[test]
fn a_run_raised_or_lowered_is_set_so_as_text_is() {
    let plain = raised(0.0);
    for baseline in [30.0, -25.0] {
        let moved = raised(baseline);
        let glyph = moved.glyphs[0];
        // `baseline` is a percentage of the run's own size (21.1.2.3.9), and
        // text that leaves the baseline is set smaller.
        assert!(
            (glyph.y + baseline / 100.0 * SIZE).abs() < NEAR,
            "{glyph:?}"
        );
        assert!((glyph.size - SIZE * RAISED_SIZE).abs() < NEAR, "{glyph:?}");
        assert!(moved.width < plain.width);
    }
    assert!(raised(30.0).ascent > plain.ascent * RAISED_SIZE);
}
