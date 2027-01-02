// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Text bodies: where each property comes from, and what is drawn.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::Arc;

use common::{element, parse, theme, NAMESPACE};
use kernkraft_drawing::{
    read_text, set_text, text_steps, Colour, ColourMap, Fill, Frame, Inherited, Palette, StyleText,
    Surroundings, Text, TextContext, TextPlace, TextSource, Theme, Underline,
};
use kernkraft_font::FontList;
use kernkraft_opc::XmlDoc;
use kernkraft_scene::{Paint, Rect, Rgba, Step};
use kernkraft_typeset::bullet::BulletKind;
use kernkraft_typeset::fonts::FontSet;
use kernkraft_typeset::paragraph::Align;

fn loaded() -> Theme {
    Theme::read(&parse(&theme())).unwrap()
}

fn body(body_properties: &str, list_style: &str, paragraphs: &str) -> XmlDoc {
    element(
        "txBody",
        "",
        &format!("<a:bodyPr {body_properties}/><a:lstStyle>{list_style}</a:lstStyle>{paragraphs}"),
    )
}

/// The levels text inherits from beyond the body, nearest first: a layout, a
/// master's placeholder, the master's text style and the presentation.
fn outer(levels: &[String; 4]) -> Vec<XmlDoc> {
    levels
        .iter()
        .map(|inner| element("lstStyle", "", inner))
        .collect()
}

fn read(doc: &XmlDoc, outer: &[XmlDoc], style: &StyleText) -> Text {
    let inherited: Vec<Inherited<'_>> = outer
        .iter()
        .map(|d| Inherited {
            doc: d,
            body_properties: None,
            list_style: Some(d.root()),
        })
        .collect();
    let theme = loaded();
    let fields = |kind: &str| (kind == "slidenum").then(|| "7".to_owned());
    read_text(
        &TextSource {
            doc,
            body: doc.root(),
            inherited: &inherited,
            style,
        },
        &TextContext {
            theme: &theme,
            fonts: &FontSet::new(Vec::new(), Arc::new(FontList::default())),
            fields: &fields,
            pictures: &|_| None,
        },
    )
    .unwrap()
}

/// One property as an element can hold it: attributes of the run properties
/// and of the paragraph properties, and children of each.
#[derive(Default, Clone)]
struct Set {
    run: &'static str,
    run_children: &'static str,
    paragraph: &'static str,
    paragraph_children: &'static str,
}

fn level_style(set: &Set) -> String {
    format!(
        "<a:lvl1pPr {}>{}<a:defRPr {}>{}</a:defRPr></a:lvl1pPr>",
        set.paragraph, set.paragraph_children, set.run, set.run_children
    )
}

/// The text read where `near` is set at `level` and `far` at every level
/// beyond it. Levels: 0 the run, 1 the paragraph, 2 the body's list style,
/// 3 to 6 the layout, master, master text style and presentation.
fn at_level(level: usize, near: &Set, far: &Set) -> Text {
    let pick = |i: usize| -> Set {
        if i == level {
            near.clone()
        } else if i > level {
            far.clone()
        } else {
            Set::default()
        }
    };
    let (run, paragraph, shape) = (pick(0), pick(1), pick(2));
    let paragraphs = format!(
        "<a:p><a:pPr {}>{}<a:defRPr {}>{}</a:defRPr></a:pPr>\
         <a:r><a:rPr {}>{}</a:rPr><a:t>x</a:t></a:r></a:p>",
        paragraph.paragraph,
        paragraph.paragraph_children,
        paragraph.run,
        paragraph.run_children,
        run.run,
        run.run_children
    );
    let doc = body("", &level_style(&shape), &paragraphs);
    let levels = [3, 4, 5, 6].map(|i| level_style(&pick(i)));
    read(&doc, &outer(&levels), &StyleText::default())
}

#[test]
fn each_property_is_found_at_each_level() {
    type Check = (
        &'static str,
        Set,
        Set,
        fn(&Text) -> String,
        &'static str,
        &'static str,
    );
    let run = |run: &'static str| Set {
        run,
        ..Set::default()
    };
    let run_child = |run_children: &'static str| Set {
        run_children,
        ..Set::default()
    };
    let par = |paragraph: &'static str| Set {
        paragraph,
        ..Set::default()
    };
    let par_child = |paragraph_children: &'static str| Set {
        paragraph_children,
        ..Set::default()
    };
    let cases: Vec<Check> = vec![
        (
            "size",
            run("sz=\"2400\""),
            run("sz=\"3200\""),
            |t| t.paragraphs[0].runs[0].size.to_string(),
            "24",
            "32",
        ),
        (
            "bold",
            run("b=\"1\""),
            run("b=\"0\""),
            |t| t.paragraphs[0].runs[0].font.bold.to_string(),
            "true",
            "false",
        ),
        (
            "italic",
            run("i=\"1\""),
            run("i=\"0\""),
            |t| t.paragraphs[0].runs[0].font.italic.to_string(),
            "true",
            "false",
        ),
        (
            "typeface",
            run_child("<a:latin typeface=\"Arial\"/>"),
            run_child("<a:latin typeface=\"+mj-lt\"/>"),
            |t| t.paragraphs[0].runs[0].font.family.clone(),
            "Arial",
            "Caladea",
        ),
        (
            "underline",
            run("u=\"sng\""),
            run("u=\"dbl\""),
            |t| format!("{:?}", t.looks[0][0].underline),
            "Single",
            "Double",
        ),
        (
            "fill",
            run_child("<a:solidFill><a:srgbClr val=\"123456\"/></a:solidFill>"),
            run_child("<a:noFill/>"),
            |t| match &t.looks[0][0].fill {
                Fill::None => "none".to_owned(),
                Fill::Solid(c) => format!("{}", *c == Colour::srgb([0x12, 0x34, 0x56])),
                other => format!("{other:?}"),
            },
            "true",
            "none",
        ),
        (
            "alignment",
            par("algn=\"ctr\""),
            par("algn=\"r\""),
            |t| format!("{:?}", t.paragraphs[0].style.align),
            "Center",
            "Right",
        ),
        (
            "margin",
            par("marL=\"127000\""),
            par("marL=\"254000\""),
            |t| t.paragraphs[0].style.margin_left.to_string(),
            "10",
            "20",
        ),
        (
            "line spacing",
            par_child("<a:lnSpc><a:spcPct val=\"90000\"/></a:lnSpc>"),
            par_child("<a:lnSpc><a:spcPts val=\"3000\"/></a:lnSpc>"),
            |t| format!("{:?}", t.paragraphs[0].style.line),
            "Percent(90.0)",
            "Points(30.0)",
        ),
        (
            "bullet",
            par_child("<a:buChar char=\"-\"/>"),
            par_child("<a:buNone/>"),
            |t| match t.paragraphs[0].style.bullet.as_ref().map(|b| &b.kind) {
                Some(BulletKind::Character(c)) => c.clone(),
                None => "none".to_owned(),
                other => format!("{other:?}"),
            },
            "-",
            "none",
        ),
    ];
    for (name, near, far, got, near_value, far_value) in cases {
        for level in 0..7 {
            // Paragraph properties have no run level.
            if level == 0 && !near.paragraph.is_empty() {
                continue;
            }
            if level == 0 && !near.paragraph_children.is_empty() {
                continue;
            }
            let text = at_level(level, &near, &far);
            assert_eq!(got(&text), near_value, "{name} at level {level}");
        }
        // Where only the farthest level says it.
        let text = at_level(6, &far, &Set::default());
        assert_eq!(got(&text), far_value, "{name} at the presentation");
    }
}

/// A start number past `ST_TextBulletStartAtNum`, or a margin past
/// `ST_TextMargin`, is refused: either would ask for gigabytes of label or
/// underline.
#[test]
fn a_start_number_or_margin_beyond_the_schema_is_refused() {
    for paragraph in [
        r#"<a:pPr><a:buAutoNum type="alphaLcPeriod" startAt="4294967295"/></a:pPr>"#,
        r#"<a:pPr><a:buAutoNum type="romanLcPeriod" startAt="0"/></a:pPr>"#,
        r#"<a:pPr marL="1270000000000000000000"/>"#,
        r#"<a:pPr marR="-1"/>"#,
        r#"<a:pPr indent="51206401"/>"#,
    ] {
        let doc = body(
            "",
            "",
            &format!("<a:p>{paragraph}<a:r><a:t>x</a:t></a:r></a:p>"),
        );
        let theme = loaded();
        let result = read_text(
            &TextSource {
                doc: &doc,
                body: doc.root(),
                inherited: &[],
                style: &StyleText::default(),
            },
            &TextContext {
                theme: &theme,
                fonts: &FontSet::new(Vec::new(), Arc::new(FontList::default())),
                fields: &|_| None,
                pictures: &|_| None,
            },
        );
        assert!(result.is_err(), "{paragraph} was accepted");
    }
}

#[test]
fn text_with_nothing_said_has_the_defaults() {
    let doc = body("", "", "<a:p><a:r><a:t>x</a:t></a:r></a:p>");
    let text = read(&doc, &[], &StyleText::default());
    let run = &text.paragraphs[0].runs[0];
    // 18 pt in the theme's body face (ECMA-376-1 21.1.2.3.9, 20.1.4.1.16).
    assert_eq!((run.size, run.font.family.as_str()), (18.0, "Carlito"));
    assert_eq!(text.paragraphs[0].style.align, Align::Left);
    assert!(text.paragraphs[0].style.bullet.is_none());
    // PowerPoint does not kern text that names no size to kern from.
    assert!(!run.kern);
}

#[test]
fn a_shape_style_stands_below_the_body_and_above_what_is_inherited() {
    let doc = body("", "", "<a:p><a:r><a:t>x</a:t></a:r></a:p>");
    let levels = [
        "<a:lvl1pPr><a:defRPr><a:solidFill><a:srgbClr val=\"000080\"/></a:solidFill>\
         <a:latin typeface=\"Arial\"/></a:defRPr></a:lvl1pPr>"
            .to_owned(),
        String::new(),
        String::new(),
        String::new(),
    ];
    let style = StyleText {
        typeface: Some("+mj-lt".to_owned()),
        colour: Some(Colour::srgb([255, 0, 0])),
        ..StyleText::default()
    };
    let text = read(&doc, &outer(&levels), &style);
    assert_eq!(text.paragraphs[0].runs[0].font.family, "Caladea");
    assert_eq!(
        text.looks[0][0].fill,
        Fill::Solid(Colour::srgb([255, 0, 0]))
    );
}

#[test]
fn levels_take_their_own_list_style_and_default() {
    let doc = body(
        "",
        "<a:defPPr><a:defRPr sz=\"1000\"/></a:defPPr><a:lvl2pPr><a:defRPr sz=\"2000\"/></a:lvl2pPr>",
        "<a:p><a:pPr lvl=\"1\"/><a:r><a:t>x</a:t></a:r></a:p>\
         <a:p><a:pPr lvl=\"2\"/><a:r><a:t>y</a:t></a:r></a:p>",
    );
    let text = read(&doc, &[], &StyleText::default());
    assert_eq!(text.paragraphs[0].runs[0].size, 20.0);
    assert_eq!(text.paragraphs[0].style.level, 1);
    assert_eq!(text.paragraphs[1].runs[0].size, 10.0);
}

#[test]
fn fields_breaks_links_and_runs_that_show_nothing_are_kept() {
    let doc = body(
        "",
        "",
        "<a:p><a:fld id=\"{1}\" type=\"slidenum\"><a:t>2</a:t></a:fld><a:br/>\
         <a:fld id=\"{2}\" type=\"datetime1\"><a:t>then</a:t></a:fld>\
         <a:r><a:rPr><a:noFill/></a:rPr><a:t>unseen</a:t></a:r>\
         <a:r><a:rPr><a:hlinkClick xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" r:id=\"rId3\"/></a:rPr><a:t>there</a:t></a:r></a:p>\
         <a:p><a:endParaRPr sz=\"4000\"/></a:p>",
    );
    let text = read(&doc, &[], &StyleText::default());
    let words: Vec<&str> = text.paragraphs[0]
        .runs
        .iter()
        .map(|r| r.text.as_str())
        .collect();
    assert_eq!(words, ["7", "\u{b}", "then", "unseen", "there"]);
    assert_eq!(text.looks[0][0].field.as_deref(), Some("slidenum"));
    assert_eq!(text.looks[0][3].fill, Fill::None);
    let link = text.looks[0][4].link.as_ref().expect("a link");
    assert_eq!(link.relationship, "rId3");
    // A link is underlined in the theme's link colour.
    assert_eq!(text.looks[0][4].underline, Underline::Single);
    assert_eq!(text.paragraphs[1].runs[0].text, "");
    assert_eq!(text.paragraphs[1].runs[0].size, 40.0);
}

#[test]
fn each_script_takes_its_own_typeface() {
    let doc = body(
        "",
        "",
        "<a:p><a:r><a:rPr><a:latin typeface=\"Arial\"/><a:ea typeface=\"+mn-ea\"/>\
         <a:cs typeface=\"Naskh\"/></a:rPr><a:t>ab\u{65e5}\u{672c} \u{627}\u{628}</a:t></a:r></a:p>",
    );
    let text = read(&doc, &[], &StyleText::default());
    let runs: Vec<(&str, &str)> = text.paragraphs[0]
        .runs
        .iter()
        .map(|r| (r.text.as_str(), r.font.family.as_str()))
        .collect();
    assert_eq!(
        runs,
        [
            ("ab", "Arial"),
            ("\u{65e5}\u{672c} ", "Sun"),
            ("\u{627}\u{628}", "Naskh")
        ]
    );
}

#[test]
fn body_properties_come_from_the_nearest_that_says() {
    let doc = body("anchor=\"b\" wrap=\"none\"", "", "<a:p/>");
    let layout = element("bodyPr", "anchor=\"ctr\" lIns=\"0\" tIns=\"127000\"", "");
    let master = element(
        "bodyPr",
        "lIns=\"127000\" rIns=\"254000\"",
        "<a:normAutofit fontScale=\"85000\" lnSpcReduction=\"10000\"/>",
    );
    let style = StyleText::default();
    let inherited = [&layout, &master].map(|d| Inherited {
        doc: d,
        body_properties: Some(d.root()),
        list_style: None,
    });
    let theme = loaded();
    let text = read_text(
        &TextSource {
            doc: &doc,
            body: doc.root(),
            inherited: &inherited,
            style: &style,
        },
        &TextContext {
            theme: &theme,
            fonts: &FontSet::new(Vec::new(), Arc::new(FontList::default())),
            fields: &|_| None,
            pictures: &|_| None,
        },
    )
    .unwrap();
    let frame = text.body.frame(100.0, 50.0);
    assert_eq!(frame.insets.left, 0.0);
    assert_eq!(frame.insets.top, 10.0);
    assert_eq!(frame.insets.right, 20.0);
    assert_eq!(frame.anchor, kernkraft_typeset::frame::Anchor::Bottom);
    assert!(!frame.wrap);
    assert_eq!(
        frame.autofit,
        kernkraft_typeset::frame::Autofit::Shrink {
            font_scale: 85.0,
            line_reduction: 10.0
        }
    );
}

fn steps(text: &Text) -> Vec<Step> {
    let fonts = FontSet::new(Vec::new(), Arc::new(FontList::default()));
    let rect = Rect {
        x: 10.0,
        y: 20.0,
        width: 300.0,
        height: 100.0,
    };
    let theme = loaded();
    let around = Surroundings {
        palette: Palette::new(&theme.colours, ColourMap::default()),
        frame: Frame::upright(rect),
        group: None,
        pictures: &|_| None,
    };
    let layout = set_text(text, rect, &fonts).unwrap();
    text_steps(text, &layout, &fonts, &TextPlace::upright(rect), &around).unwrap()
}

#[test]
fn highlight_glyphs_and_lines_are_drawn_in_that_order() {
    let doc = body(
        "",
        "",
        "<a:p><a:r><a:rPr u=\"sng\" strike=\"sngStrike\">\
         <a:solidFill><a:schemeClr val=\"accent2\"/></a:solidFill>\
         <a:highlight><a:srgbClr val=\"FFFF00\"/></a:highlight></a:rPr><a:t>Ab</a:t></a:r></a:p>",
    );
    let drawn = steps(&read(&doc, &[], &StyleText::default()));
    let red = Paint::Solid(Rgba::opaque(255, 0, 0));
    let kinds: Vec<&str> = drawn
        .iter()
        .map(|step| match step {
            Step::Fill { paint, .. } if *paint == Paint::Solid(Rgba::opaque(255, 255, 0)) => "mark",
            Step::Fill { paint, .. } if *paint == red => "line",
            Step::Glyphs { paint, glyphs, .. } if *paint == red && glyphs.len() == 2 => "glyphs",
            _ => "other",
        })
        .collect();
    assert_eq!(kinds, ["mark", "glyphs", "line", "line"]);
}

#[test]
fn text_with_an_outline_is_drawn_as_paths() {
    let doc = body(
        "",
        "",
        "<a:p><a:r><a:rPr><a:ln w=\"12700\"><a:solidFill><a:srgbClr val=\"0000FF\"/></a:solidFill></a:ln>\
         </a:rPr><a:t>A</a:t></a:r></a:p>",
    );
    let drawn = steps(&read(&doc, &[], &StyleText::default()));
    assert!(matches!(drawn[0], Step::Fill { .. }), "the letters");
    assert!(matches!(drawn[1], Step::Stroke { .. }), "their outline");
}

#[test]
fn a_namespace_is_needed_for_the_elements() {
    // Only guards the helper: elements outside DrawingML are not text.
    let text = format!("<a:txBody xmlns:a=\"{NAMESPACE}\"><p><r><t>x</t></r></p></a:txBody>");
    let doc = parse(&text);
    assert!(read(&doc, &[], &StyleText::default()).paragraphs.is_empty());
}

const BOX_OF_ONE: Rect = Rect {
    x: 0.0,
    y: 0.0,
    width: 300.0,
    height: 100.0,
};

/// A paragraph's equation as PowerPoint stores it.
fn equation(omml: &str) -> String {
    format!(
        "<a14:m xmlns:a14=\"http://schemas.microsoft.com/office/drawing/2010/main\">\
         <m:oMathPara xmlns:m=\"http://schemas.openxmlformats.org/officeDocument/2006/math\">\
         <m:oMathParaPr><m:jc m:val=\"right\"/></m:oMathParaPr><m:oMath>{omml}</m:oMath></m:oMathPara></a14:m>"
    )
}

#[test]
fn an_equation_is_one_character_of_its_paragraph() {
    let run = "<m:r><a:rPr sz=\"3200\"/><m:t>x</m:t></m:r>";
    let fraction = format!("<m:f><m:num>{run}</m:num><m:den>{run}</m:den></m:f>");
    let doc = body("", "", &format!("<a:p>{}</a:p>", equation(&fraction)));
    let text = read(&doc, &[], &StyleText::default());
    let [paragraph] = &text.paragraphs[..] else {
        panic!("{:?}", text.paragraphs);
    };
    assert_eq!(paragraph.runs.len(), 1);
    assert_eq!(paragraph.runs[0].text, "\u{fffc}");
    assert_eq!(paragraph.runs[0].size, 32.0);
    // Alone on its paragraph, it stands where its own justification says.
    assert_eq!(paragraph.style.align, Align::Right);
    let set = text.looks[0][0].equation.as_ref().expect("an equation");
    assert_eq!(set.parts.len(), 1);
    assert_eq!(set.parts[0].rules.len(), 1);

    let fonts = FontSet::new(Vec::new(), Arc::new(FontList::default()));
    let layout = set_text(&text, BOX_OF_ONE, &fonts).unwrap();
    assert_eq!(layout.lines.len(), 1);
    let steps = steps(&text);
    let glyphs: usize = steps
        .iter()
        .map(|s| match s {
            Step::Glyphs { glyphs, .. } => glyphs.len(),
            _ => 0,
        })
        .sum();
    assert_eq!(glyphs, 2);
    assert!(
        steps.iter().any(|s| matches!(s, Step::Fill { .. })),
        "the bar"
    );
}

#[test]
fn a_run_of_an_equation_keeps_its_baseline() {
    let glyph = |properties: &str| {
        let run = format!("<m:r><a:rPr sz=\"3200\"{properties}/><m:t>2</m:t></m:r>");
        let doc = body("", "", &format!("<a:p>{}</a:p>", equation(&run)));
        let text = read(&doc, &[], &StyleText::default());
        let set = text.looks[0][0].equation.as_ref().expect("an equation");
        set.parts[0].glyphs[0]
    };
    let raised = glyph(" baseline=\"30000\"");
    assert!((raised.y + 0.3 * 32.0).abs() < 1e-9, "{raised:?}");
    assert!(raised.size < glyph("").size);
}

#[test]
fn newer_content_is_taken_for_an_equation_and_not_otherwise() {
    let wrapped = |inside: &str| {
        body(
            "",
            "",
            &format!(
                "<mc:AlternateContent xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\">\
                 <mc:Choice xmlns:a14=\"http://schemas.microsoft.com/office/drawing/2010/main\" Requires=\"a14\">{inside}</mc:Choice>\
                 <mc:Fallback><a:p><a:r><a:t>old</a:t></a:r></a:p></mc:Fallback></mc:AlternateContent>"
            ),
        )
    };
    let shown = |doc: &XmlDoc| {
        kernkraft_drawing::alternate_children(doc, doc.root(), &[])
            .into_iter()
            .map(|n| doc.name(n).local.to_owned())
            .collect::<Vec<_>>()
    };
    let with = wrapped(&format!("<a:p>{}</a:p><a:br/>", equation("")));
    assert_eq!(shown(&with), ["bodyPr", "lstStyle", "p", "br"]);
    let without = wrapped("<a:br/>");
    assert_eq!(shown(&without), ["bodyPr", "lstStyle", "p"]);
}

#[test]
fn an_underline_takes_its_kind_and_colour_and_a_run_its_shadow() {
    let run = |kind: &str| {
        format!(
            "<a:p><a:r><a:rPr sz=\"2000\" u=\"{kind}\"><a:uFill><a:solidFill><a:srgbClr val=\"00FF00\"/>\
             </a:solidFill></a:uFill></a:rPr><a:t>Underlined words</a:t></a:r></a:p>"
        )
    };
    let green = Paint::Solid(Rgba::opaque(0, 255, 0));
    let lines = |kind: &str| {
        let doc = body("", "", &run(kind));
        steps(&read(&doc, &[], &StyleText::default()))
            .iter()
            .filter(|s| matches!(s, Step::Fill { paint, .. } if *paint == green))
            .count()
    };
    assert_eq!(lines("sng"), 1);
    assert_eq!(lines("dbl"), 2);
    assert_eq!(lines("wavy"), 1);
    assert!(lines("dotted") > lines("dash"));
    assert!(lines("dash") > lines("dashLong"));
    assert!(lines("dashLong") > 1);
    assert!(lines("dotDash") > lines("dashLong"));

    let doc = body(
        "",
        "",
        "<a:p><a:r><a:rPr><a:effectLst><a:outerShdw blurRad=\"12700\" dist=\"12700\">\
         <a:srgbClr val=\"000000\"/></a:outerShdw></a:effectLst></a:rPr><a:t>A</a:t></a:r></a:p>",
    );
    let drawn = steps(&read(&doc, &[], &StyleText::default()));
    assert!(matches!(&drawn[0], Step::Group { effects, .. } if effects.len() == 1));
}
