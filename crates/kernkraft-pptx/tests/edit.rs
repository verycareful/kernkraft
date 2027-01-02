// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Typing, styles, links, fields, undo and the caret.

#![allow(clippy::unwrap_used)]

mod common;

use std::thread::sleep;
use std::time::Duration;

use common::{xfrm, Builder, Slide};
use kernkraft_pptx::{
    Affinity, Changed, ColourChoice, CopiedStyle, EditSession, FindOptions, LinkTarget, List, Move,
    NewEffects, Op, OpenOptions, ParagraphChange, RunStyle, Shadow, SlideId, State, StrikeChoice,
    TabAlignment, TabStop, TextOutline, TextPosition, TextRange, TextTarget,
};

const SLIDE: SlideId = SlideId(256);

fn at(paragraph: usize, offset: usize) -> TextPosition {
    TextPosition { paragraph, offset }
}

fn target(shape: u32) -> TextTarget {
    TextTarget {
        slide: SLIDE,
        shape,
        cell: None,
    }
}

fn range(shape: u32, from: TextPosition, to: TextPosition) -> TextRange {
    TextRange {
        target: target(shape),
        from,
        to,
    }
}

fn run(properties: &str, text: &str) -> String {
    format!("<a:r><a:rPr {properties}/><a:t>{text}</a:t></a:r>")
}

/// A text box of 400 by 100 points with these paragraphs.
fn boxed(id: u32, autofit: &str, paragraphs: &str) -> String {
    format!(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"Box {id}\"/><p:cNvSpPr txBox=\"1\"/><p:nvPr/></p:nvSpPr>\
         <p:spPr>{}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr>\
         <p:txBody><a:bodyPr wrap=\"square\">{autofit}</a:bodyPr><a:lstStyle/>{paragraphs}</p:txBody></p:sp>",
        xfrm(50, 50, 400, 100)
    )
}

fn session(shapes: &str) -> EditSession {
    EditSession::new(Builder::new(vec![Slide::with(shapes)]).open())
}

fn simple(text: &str) -> EditSession {
    session(&boxed(2, "", &format!("<a:p>{}</a:p>", run("", text))))
}

fn typing(range: TextRange, text: &str) -> Op {
    Op::InsertText {
        range,
        text: text.to_owned(),
        style: RunStyle::default(),
    }
}

fn typed(
    edit: &mut EditSession,
    shape: u32,
    paragraph: usize,
    offset: usize,
    text: &str,
) -> Changed {
    edit.apply(typing(
        TextRange::caret(target(shape), at(paragraph, offset)),
        text,
    ))
    .unwrap()
}

fn xml(edit: &EditSession) -> String {
    edit.changed_parts()
        .map(|(_, bytes)| String::from_utf8(bytes).unwrap())
        .collect()
}

fn text(edit: &EditSession, shape: u32) -> Vec<String> {
    edit.paragraphs(target(shape)).unwrap()
}

#[test]
fn typing_within_a_second_is_one_step() {
    let mut edit = simple("ab");
    assert!(!edit.is_modified());
    for (offset, letter) in [(2, "c"), (3, "d")] {
        typed(&mut edit, 2, 0, offset, letter);
    }
    sleep(Duration::from_millis(1100));
    typed(&mut edit, 2, 0, 4, "e");
    assert_eq!(text(&edit, 2), ["abcde"]);
    assert!(edit.is_modified());
    edit.undo().unwrap();
    assert_eq!(text(&edit, 2), ["abcd"]);
    edit.undo().unwrap();
    assert_eq!(text(&edit, 2), ["ab"]);
    assert!(edit.undo().is_none());
    assert!(!edit.is_modified());
    edit.redo().unwrap();
    assert_eq!(text(&edit, 2), ["abcd"]);
}

#[test]
fn paragraphs_split_and_join() {
    let mut edit = simple("onetwo");
    let changed = typed(&mut edit, 2, 0, 3, "\n");
    assert_eq!(changed.caret, Some((target(2), at(1, 0))));
    assert_eq!(text(&edit, 2), ["one", "two"]);
    edit.apply(Op::DeleteText {
        range: range(2, at(0, 2), at(1, 1)),
    })
    .unwrap();
    assert_eq!(text(&edit, 2), ["onwo"]);
    edit.apply(Op::SplitParagraph {
        target: target(2),
        at: at(0, 2),
    })
    .unwrap();
    edit.apply(Op::JoinParagraph {
        target: target(2),
        paragraph: 0,
    })
    .unwrap();
    assert_eq!(text(&edit, 2), ["onwo"]);
}

#[test]
fn run_properties_kern_does_not_know_survive_a_split() {
    let mut edit = session(&boxed(
        2,
        "",
        &format!("<a:p>{}</a:p>", run("b=\"1\" mystery=\"7\"", "abcd")),
    ));
    edit.apply(Op::SetRunStyle {
        range: range(2, at(0, 1), at(0, 3)),
        style: RunStyle {
            italic: Some(true),
            ..RunStyle::default()
        },
    })
    .unwrap();
    let xml = xml(&edit);
    assert_eq!(xml.matches("mystery=\"7\"").count(), 3, "{xml}");
    assert!(
        xml.contains("mystery=\"7\" i=\"1\"/><a:t>bc</a:t>"),
        "{xml}"
    );
}

#[test]
fn a_link_does_not_grow_when_typing_at_its_end() {
    let mut edit = simple("see here now");
    edit.apply(Op::SetLink {
        range: range(2, at(0, 4), at(0, 8)),
        link: Some(LinkTarget::Url("https://example.org/".to_owned())),
    })
    .unwrap();
    typed(&mut edit, 2, 0, 8, "!");
    typed(&mut edit, 2, 0, 6, "-");
    let xml = xml(&edit);
    assert!(xml.contains("<a:t>he-re</a:t>"), "{xml}");
    assert!(!xml.contains("<a:t>he-re!</a:t>"), "{xml}");
    assert_eq!(xml.matches("hlinkClick").count(), 1, "{xml}");
    assert_eq!(text(&edit, 2), ["see he-re! now"]);
}

fn with_field() -> EditSession {
    session(&boxed(
        2,
        "",
        "<a:p><a:r><a:t>Slide </a:t></a:r><a:fld id=\"{00000000-0000-0000-0000-000000000001}\" type=\"slidenum\">\
         <a:rPr/><a:t>9</a:t></a:fld></a:p>",
    ))
}

#[test]
fn typing_in_a_field_makes_plain_text_only_when_changed() {
    // The field shows the slide's number, 1, whatever it stores.
    let mut edit = with_field();
    assert_eq!(text(&edit, 2), ["Slide 1"]);
    edit.apply(typing(range(2, at(0, 6), at(0, 7)), "1"))
        .unwrap();
    assert!(!edit.is_modified());
    typed(&mut edit, 2, 0, 7, ".");
    assert!(xml(&edit).contains("<a:fld"), "typing beside it keeps it");
    edit.apply(typing(range(2, at(0, 6), at(0, 7)), "one"))
        .unwrap();
    assert!(!xml(&edit).contains("<a:fld"));
    assert_eq!(text(&edit, 2), ["Slide one."]);
}

#[test]
fn composition_replaces_only_its_own_range() {
    let mut edit = simple("ab cd");
    let caret = TextRange::caret(target(2), at(0, 3));
    let (composed, _) = edit.compose(caret, "n").unwrap();
    assert_eq!((composed.from, composed.to), (at(0, 3), at(0, 4)));
    let (composed, _) = edit.compose(composed, "ni").unwrap();
    let (composed, _) = edit.compose(composed, "に").unwrap();
    assert_eq!(composed.to, at(0, 3 + "に".len()));
    edit.commit();
    assert_eq!(text(&edit, 2), ["ab にcd"]);
    // All of one composition is one step.
    edit.undo().unwrap();
    assert_eq!(text(&edit, 2), ["ab cd"]);
    assert!(!edit.is_modified());
}

/// The font scale the slide stores, in percent.
fn scale(edit: &EditSession) -> Option<f64> {
    let xml = xml(edit);
    let from = xml.find("fontScale=\"")? + "fontScale=\"".len();
    let value = xml[from..].split('"').next()?;
    Some(value.parse::<f64>().unwrap() / 1000.0)
}

#[test]
fn autofit_scale_updates_while_typing() {
    let mut edit = session(&boxed(
        2,
        "<a:normAutofit/>",
        &format!("<a:p>{}</a:p>", run("sz=\"2400\"", "Start")),
    ));
    // Five lines of 24 pt are 144 pt, and the box has room for 92.8.
    let changed = typed(&mut edit, 2, 0, 5, "\nb\nc\nd\ne");
    assert_eq!(changed.layers.len(), 1);
    let shrunk = scale(&edit).unwrap();
    assert!(shrunk < 100.0);
    typed(&mut edit, 2, 4, 1, "\nf\ng");
    assert!(scale(&edit).unwrap() < shrunk);
    edit.apply(Op::DeleteText {
        range: range(2, at(0, 5), at(6, 1)),
    })
    .unwrap();
    assert_eq!(scale(&edit), None);
}

#[test]
fn a_box_that_grows_is_made_taller_for_its_text() {
    let mut edit = session(&boxed(
        2,
        "<a:spAutoFit/>",
        &format!("<a:p>{}</a:p>", run("sz=\"2000\"", "a")),
    ));
    typed(&mut edit, 2, 0, 1, "\nb");
    // Two lines of 20 pt at 1.2 each, and 3.6 pt of inset above and below.
    let xml = xml(&edit);
    assert!(xml.contains("cy=\"701040\""), "{xml}");
    assert!(xml.contains("<a:off x=\"635000\" y=\"635000\"/>"), "{xml}");
}

#[test]
fn styles_toggle_and_are_copied() {
    let mut edit = simple("abcd");
    let bold = RunStyle {
        bold: Some(true),
        size: Some(32.0),
        ..RunStyle::default()
    };
    edit.apply(Op::SetRunStyle {
        range: range(2, at(0, 0), at(0, 2)),
        style: bold,
    })
    .unwrap();
    let style = edit.selection_style(range(2, at(0, 0), at(0, 4))).unwrap();
    assert_eq!((style.bold, style.size), (State::Mixed, None));
    let style = edit.selection_style(range(2, at(0, 2), at(0, 2))).unwrap();
    assert_eq!((style.bold, style.size), (State::On, Some(32.0)));
    let copied: CopiedStyle = edit.copy_style(range(2, at(0, 0), at(0, 1))).unwrap();
    edit.apply(Op::ApplyStyle {
        range: range(2, at(0, 2), at(0, 4)),
        style: copied,
    })
    .unwrap();
    let style = edit.selection_style(range(2, at(0, 0), at(0, 4))).unwrap();
    assert_eq!((style.bold, style.size), (State::On, Some(32.0)));
}

#[test]
fn a_list_hangs_its_bullets() {
    let mut edit = simple("abcd");
    let whole = range(2, at(0, 0), at(0, 4));
    edit.apply(Op::SetList {
        range: whole,
        list: List::Bullet('\u{2022}'),
    })
    .unwrap();
    assert!(xml(&edit).contains(
        "<a:pPr marL=\"285750\" indent=\"-285750\"><a:buFont typeface=\"Arial\"/><a:buChar char=\"\u{2022}\"/></a:pPr>"
    ));
    let style = edit.selection_style(whole).unwrap();
    assert_eq!((style.bullet, style.numbered), (State::On, State::Off));
}

#[test]
fn find_and_replace_on_every_slide() {
    let shapes = boxed(
        2,
        "",
        &format!(
            "<a:p>{}{}</a:p>",
            run("", "Cat cat"),
            run("b=\"1\"", "egory cat")
        ),
    );
    let mut edit =
        EditSession::new(Builder::new(vec![Slide::with(&shapes), Slide::with(&shapes)]).open());
    let whole = FindOptions {
        whole_word: true,
        match_case: false,
    };
    assert_eq!(edit.find("cat", whole).unwrap().len(), 4);
    let exact = FindOptions {
        whole_word: false,
        match_case: true,
    };
    assert_eq!(edit.find("cat", exact).unwrap().len(), 4);
    let changed = edit
        .apply(Op::ReplaceAll {
            query: "cat".to_owned(),
            options: whole,
            with: "dog".to_owned(),
        })
        .unwrap();
    assert_eq!(changed.slides.len(), 2);
    assert_eq!(text(&edit, 2), ["dog category dog"]);
    edit.undo().unwrap();
    assert_eq!(text(&edit, 2), ["Cat category cat"]);
}

#[test]
fn a_group_is_one_step_and_a_failed_one_leaves_nothing() {
    let mut edit = simple("ab");
    let failed = edit.group("macro", |edit| {
        typed(edit, 2, 0, 0, "x");
        edit.apply(typing(TextRange::caret(target(2), at(5, 0)), "y"))
    });
    assert!(failed.is_err());
    assert_eq!(text(&edit, 2), ["ab"]);
    assert!(!edit.is_modified());
    let (_, changed) = edit
        .group("macro", |edit| {
            typed(edit, 2, 0, 0, "x");
            typed(edit, 2, 0, 3, "y");
            Ok(())
        })
        .unwrap();
    assert_eq!(changed.layers.len(), 1);
    assert_eq!(edit.undo_name(), Some("macro"));
    edit.undo().unwrap();
    assert!(!edit.is_modified());
}

#[test]
fn a_full_history_drops_its_oldest_steps() {
    let options = OpenOptions {
        history: 1,
        ..OpenOptions::default()
    };
    let slide = Slide::with(&boxed(2, "", "<a:p/>"));
    let mut edit = EditSession::new(Builder::new(vec![slide]).open_with(&options));
    typed(&mut edit, 2, 0, 0, "a\n");
    typed(&mut edit, 2, 1, 0, "b\n");
    assert!(edit.undo().is_some());
    assert!(edit.undo().is_none());
    assert!(edit.is_modified());
}

#[test]
fn the_caret_stands_where_a_point_hits() {
    let mut edit = simple("abc def");
    let caret = edit
        .caret(target(2), at(0, 4), Affinity::Downstream)
        .unwrap();
    // The box starts at (50, 50) and has 7.2 and 3.6 pt of inset.
    assert!(caret.top.0 > 57.2 && caret.top.1 >= 53.5 && caret.bottom.1 > caret.top.1);
    let middle = (caret.top.1 + caret.bottom.1) / 2.0;
    let (hit, _) = edit.hit(target(2), caret.top.0 + 0.1, middle).unwrap();
    assert_eq!(hit, at(0, 4));
    let (next, _) = edit
        .move_caret(target(2), at(0, 4), Affinity::Downstream, Move::WordBack)
        .unwrap();
    assert_eq!(next, at(0, 0));
    let quads = edit.selection(range(2, at(0, 0), at(0, 4))).unwrap();
    assert!((quads[0].0[1].0 - caret.top.0).abs() < 1e-9);
}

#[test]
fn a_table_cell_and_an_empty_shape_take_text() {
    let cell = "<a:tc><a:txBody><a:bodyPr/><a:lstStyle/><a:p/></a:txBody><a:tcPr/></a:tc>";
    let table = format!(
        "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"3\" name=\"T\"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr>\
         <p:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"2540000\" cy=\"370840\"/></p:xfrm><a:graphic>\
         <a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/table\"><a:tbl><a:tblGrid><a:gridCol w=\"2540000\"/></a:tblGrid>\
         <a:tr h=\"370840\">{cell}</a:tr></a:tbl></a:graphicData></a:graphic></p:graphicFrame>"
    );
    let mut edit = session(&format!(
        "{table}{}",
        common::shape(4, "", &xfrm(1, 1, 90, 50), "")
    ));
    let inside = TextTarget {
        cell: Some((0, 0)),
        ..target(3)
    };
    edit.apply(typing(TextRange::caret(inside, at(0, 0)), "in"))
        .unwrap();
    assert_eq!(edit.paragraphs(inside).unwrap(), ["in"]);
    assert!(edit.caret(inside, at(0, 2), Affinity::Upstream).is_ok());
    typed(&mut edit, 4, 0, 0, "new");
    assert_eq!(text(&edit, 4), ["new"]);
}

/// Xorshift: the same operations on every run.
struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % limit.max(1) as u64) as usize
    }
}

fn place(random: &mut Random, paragraphs: &[String]) -> TextPosition {
    let paragraph = random.below(paragraphs.len());
    let text = &paragraphs[paragraph];
    let mut offset = random.below(text.len() + 1);
    while !text.is_char_boundary(offset) {
        offset -= 1;
    }
    at(paragraph, offset)
}

#[test]
fn random_operations_undone_give_the_first_model() {
    let paragraphs = format!(
        "<a:p>{}{}</a:p><a:p><a:fld id=\"{{00000000-0000-0000-0000-000000000001}}\" type=\"slidenum\"><a:t>1</a:t></a:fld>{}<a:br/></a:p>",
        run("b=\"1\"", "Alpha "),
        run("q=\"1\"", "beta"),
        run("", " gamma"),
    );
    let shapes = format!(
        "{}{}",
        boxed(2, "<a:normAutofit/>", &paragraphs),
        boxed(3, "<a:spAutoFit/>", "<a:p/>")
    );
    let deck = Builder::new(vec![Slide::with(&shapes)]).open();
    let mut edit = EditSession::new(deck);
    let original: Vec<Vec<String>> = vec![text(&edit, 2), text(&edit, 3)];
    let mut random = Random(0x9E37_79B9_7F4A_7C15);
    let mut copied = None;
    for _ in 0..10_000 {
        let shape = if random.below(5) == 0 { 3 } else { 2 };
        let now = text(&edit, shape);
        // Kept short, so that each layout stays quick.
        let long = now.iter().map(String::len).sum::<usize>() > 120 || now.len() > 8;
        let (a, b) = (place(&mut random, &now), place(&mut random, &now));
        let span = range(shape, a.min(b), a.max(b));
        let caret = TextRange::caret(target(shape), a);
        let choice = if long { 1 } else { random.below(14) };
        let op = match choice {
            0 => typing(
                caret,
                ["a", "é ", "\n", "x\u{b}y", "word "][random.below(5)],
            ),
            1 => Op::DeleteText { range: span },
            2 => Op::SplitParagraph {
                target: target(shape),
                at: a,
            },
            3 if now.len() > 1 => Op::JoinParagraph {
                target: target(shape),
                paragraph: random.below(now.len() - 1),
            },
            4 => Op::SetRunStyle {
                range: span,
                style: RunStyle {
                    italic: Some(random.below(2) == 0),
                    size: Some(12.0 + random.below(20) as f64),
                    ..RunStyle::default()
                },
            },
            5 => Op::SetParagraphStyle {
                range: span,
                change: ParagraphChange {
                    level: Some(random.below(3) as u8),
                    ..ParagraphChange::default()
                },
            },
            6 => Op::SetList {
                range: span,
                list: [List::None, List::Bullet('-')][random.below(2)].clone(),
            },
            7 => Op::SetLink {
                range: span,
                link: [
                    None,
                    Some(LinkTarget::NextSlide),
                    Some(LinkTarget::Url("u:v".to_owned())),
                ][random.below(3)]
                .clone(),
            },
            8 => Op::InsertField {
                target: target(shape),
                at: a,
                field: "slidenum".to_owned(),
            },
            9 => Op::ReplaceAll {
                query: "a".to_owned(),
                options: FindOptions::default(),
                with: ["", "o", "aa"][random.below(3)].to_owned(),
            },
            10 => {
                copied = Some(edit.copy_style(span).unwrap());
                continue;
            }
            11 => match &copied {
                Some(style) => Op::ApplyStyle {
                    range: span,
                    style: CopiedStyle::clone(style),
                },
                None => continue,
            },
            12 => {
                edit.compose(span, "kana").unwrap();
                continue;
            }
            _ => {
                if random.below(2) == 0 {
                    edit.undo();
                } else {
                    edit.redo();
                }
                continue;
            }
        };
        edit.apply(op).unwrap();
    }
    assert!(edit.is_modified());
    while edit.undo().is_some() {}
    assert!(!edit.is_modified());
    assert_eq!(vec![text(&edit, 2), text(&edit, 3)], original);
    let first = Builder::new(vec![Slide::with(&shapes)]).bytes();
    let package =
        kernkraft_opc::Package::from_bytes(first, &kernkraft_opc::Limits::default()).unwrap();
    let mut compared = 0;
    for (name, bytes) in edit.changed_parts() {
        assert_eq!(bytes, package.part(name).unwrap().as_ref());
        compared += 1;
    }
    assert_eq!(compared, 1);
}

#[test]
fn a_point_of_a_layer_names_its_cell_or_grouped_shape() {
    let cell = |text: &str| {
        format!(
            "<a:tc><a:txBody><a:bodyPr/><a:lstStyle/><a:p>{}</a:p></a:txBody><a:tcPr/></a:tc>",
            run("", text)
        )
    };
    // Two columns of 100 pt at the slide's top left.
    let table = format!(
        "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"3\" name=\"T\"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr>\
         <p:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"2540000\" cy=\"370840\"/></p:xfrm><a:graphic>\
         <a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/table\"><a:tbl><a:tblGrid><a:gridCol w=\"1270000\"/><a:gridCol w=\"1270000\"/></a:tblGrid>\
         <a:tr h=\"370840\">{}{}</a:tr></a:tbl></a:graphicData></a:graphic></p:graphicFrame>",
        cell("left"),
        cell("right")
    );
    let group = format!(
        "<p:grpSp><p:nvGrpSpPr><p:cNvPr id=\"4\" name=\"G\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>\
         <p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"2540000\"/><a:ext cx=\"5080000\" cy=\"1270000\"/>\
         <a:chOff x=\"0\" y=\"2540000\"/><a:chExt cx=\"5080000\" cy=\"1270000\"/></a:xfrm></p:grpSpPr>{}{}</p:grpSp>",
        common::shape(5, "", &xfrm(0, 200, 190, 100), "one"),
        common::shape(6, "", &xfrm(200, 200, 200, 100), "two"),
    );
    let mut edit = session(&format!("{table}{group}"));
    let layers = edit.deck_mut().layers(SLIDE).unwrap();
    let layer = |shape: u32| {
        let found = layers.layers.iter().find(|l| l.shape == shape).unwrap();
        found.scene.id.0
    };
    let (table, group) = (layer(3), layer(4));
    let (hit, at, _) = edit.hit_layer(SLIDE, table, 199.0, 8.0).unwrap();
    assert_eq!((hit.shape, hit.cell, at.offset), (3, Some((0, 1)), 5));
    let (hit, at, _) = edit.hit_layer(SLIDE, group, 201.0, 208.0).unwrap();
    assert_eq!((hit.shape, hit.cell, at.offset), (6, None, 0));
    assert!(edit.hit_layer(SLIDE, 12345, 0.0, 0.0).is_err());
}

#[test]
fn a_step_held_open_is_one_step_of_undo() {
    let mut edit = simple("abc");
    let before = edit.paragraphs(target(2)).unwrap();
    let mark = edit.begin_step();
    for text in ["x", "y"] {
        edit.apply(Op::InsertText {
            range: range(2, at(0, 0), at(0, 0)),
            text: text.to_owned(),
            style: RunStyle::default(),
        })
        .unwrap();
        // A pause between two changes does not divide the step.
        sleep(Duration::from_millis(1100));
    }
    let changed = edit.end_step(mark, "macro");
    assert!(!changed.layers.is_empty());
    assert_eq!(edit.undo_name(), Some("macro"));
    edit.undo().unwrap();
    assert_eq!(edit.paragraphs(target(2)).unwrap(), before);
    assert!(edit.undo().is_none());
}

#[test]
fn a_step_cancelled_leaves_the_deck_as_it_was() {
    let mut edit = simple("abc");
    let mark = edit.begin_step();
    edit.apply(Op::InsertText {
        range: range(2, at(0, 0), at(0, 0)),
        text: "x".to_owned(),
        style: RunStyle::default(),
    })
    .unwrap();
    let changed = edit.cancel_step(mark);
    assert!(
        !changed.layers.is_empty(),
        "what was taken back is drawn again"
    );
    assert_eq!(edit.paragraphs(target(2)).unwrap(), ["abc"]);
    assert!(!edit.is_modified());
    assert!(edit.undo().is_none());
    assert!(edit.redo().is_none());
}

#[test]
fn the_colour_of_text_is_the_one_it_is_drawn_in() {
    let paragraph = format!(
        "<a:p>{}{}</a:p>",
        "<a:r><a:rPr><a:solidFill><a:srgbClr val=\"123456\"/></a:solidFill></a:rPr><a:t>ab</a:t></a:r>",
        "<a:r><a:rPr><a:solidFill><a:schemeClr val=\"accent2\"/></a:solidFill></a:rPr><a:t>cd</a:t></a:r>"
    );
    let mut edit = session(&boxed(2, "", &paragraph));
    let first = edit.text_colour(target(2), at(0, 0)).unwrap().unwrap();
    assert_eq!((first.rgb, first.theme), (0x123456, None));
    // The theme of the test decks makes accent 2 pure red.
    let second = edit.text_colour(target(2), at(0, 2)).unwrap().unwrap();
    assert_eq!((second.rgb, second.theme), (0xFF0000, Some("accent2")));
}

#[test]
fn a_decks_macro_project_is_given_as_it_is_stored() {
    let mut builder = Builder::new(vec![Slide::with("")]);
    assert!(builder.open().macro_project().unwrap().is_none());
    builder
        .parts
        .push(("ppt/vbaProject.bin".to_owned(), vec![0xD0, 0xCF, 1, 2, 3]));
    builder.presentation_rels.push((
        "rId9".to_owned(),
        "http://schemas.microsoft.com/office/2006/relationships/vbaProject".to_owned(),
        "vbaProject.bin".to_owned(),
    ));
    let stored = builder.open().macro_project().unwrap();
    assert_eq!(stored, Some(vec![0xD0, 0xCF, 1, 2, 3]));
}

#[test]
fn tab_stops_are_written_in_order_read_back_and_taken_away() {
    let mut edit = simple("a\tb");
    let whole = range(2, at(0, 0), at(0, 3));
    let stop = |position, align| TabStop { position, align };
    let tabs = |edit: &mut EditSession| edit.selection_style(whole).unwrap().tabs;
    assert_eq!(tabs(&mut edit), Some(Vec::new()));
    let set = |edit: &mut EditSession, stops: Vec<TabStop>| {
        edit.apply(Op::SetParagraphStyle {
            range: whole,
            change: ParagraphChange {
                tabs: Some(stops),
                ..ParagraphChange::default()
            },
        })
    };
    let right = stop(144.0, TabAlignment::Right);
    let decimal = stop(36.0, TabAlignment::Decimal);
    set(&mut edit, vec![right, decimal]).unwrap();
    // A point is 12700 EMU (20.1.10.16), and the stops stand in their order.
    let written = xml(&edit);
    let first = written.find("<a:tab pos=\"457200\" algn=\"dec\"").unwrap();
    let second = written.find("<a:tab pos=\"1828800\" algn=\"r\"").unwrap();
    assert!(first < second, "{written}");
    assert_eq!(tabs(&mut edit), Some(vec![decimal, right]));
    // None of its own: an empty list, so that no inherited stop comes back.
    set(&mut edit, Vec::new()).unwrap();
    assert!(!xml(&edit).contains("<a:tab "), "{}", xml(&edit));
    assert!(xml(&edit).contains("<a:tabLst"), "{}", xml(&edit));
    assert_eq!(tabs(&mut edit), Some(Vec::new()));
    for wrong in [-1.0, f64::NAN, 1e9] {
        assert!(set(&mut edit, vec![stop(wrong, TabAlignment::Left)]).is_err());
    }
    assert_eq!(tabs(&mut edit), Some(Vec::new()));
}

#[test]
fn underline_kinds_double_strike_outline_and_shadow_are_written() {
    let mut edit = simple("abcd");
    let whole = range(2, at(0, 0), at(0, 4));
    let styled = RunStyle {
        underline_style: Some("dashHeavy".to_owned()),
        underline_colour: Some(Some(ColourChoice::Rgb(0x00FF00))),
        strike_style: Some(StrikeChoice::Double),
        outline: Some(Some(TextOutline {
            colour: ColourChoice::Theme("accent1".to_owned()),
            width: 1.0,
        })),
        effects: Some(NewEffects {
            shadow: Some(Shadow {
                colour: ColourChoice::Rgb(0),
                transparency: 0.5,
                blur: 4.0,
                distance: 3.0,
                direction: 45.0,
            }),
            ..NewEffects::default()
        }),
        ..RunStyle::default()
    };
    edit.apply(Op::SetRunStyle {
        range: whole,
        style: styled,
    })
    .unwrap();
    let written = xml(&edit);
    for part in [
        "u=\"dashHeavy\"",
        "strike=\"dblStrike\"",
        "<a:ln w=\"12700\"",
        "<a:effectLst",
        "<a:outerShdw",
        "<a:uFill",
        "val=\"00FF00\"",
    ] {
        assert!(written.contains(part), "{part}: {written}");
    }
    // The schema's order: the outline, then effects, then the underline's fill.
    let place = |name: &str| written.find(name).unwrap();
    assert!(place("<a:ln ") < place("<a:effectLst"), "{written}");
    assert!(place("<a:effectLst") < place("<a:uFill"), "{written}");
    let style = edit.selection_style(whole).unwrap();
    assert_eq!(style.underline_style.as_deref(), Some("dashHeavy"));
    assert_eq!(style.strike_style, Some(StrikeChoice::Double));
    edit.apply(Op::SetRunStyle {
        range: whole,
        style: RunStyle {
            underline_colour: Some(None),
            outline: Some(None),
            effects: Some(NewEffects::default()),
            ..RunStyle::default()
        },
    })
    .unwrap();
    let written = xml(&edit);
    assert!(
        !written.contains("<a:ln ") && !written.contains("<a:uFill"),
        "{written}"
    );
    assert!(!written.contains("outerShdw"), "{written}");
    let before = written;
    assert!(edit
        .apply(Op::SetRunStyle {
            range: whole,
            style: RunStyle {
                underline_style: Some("zigzag".to_owned()),
                ..RunStyle::default()
            },
        })
        .is_err());
    assert_eq!(xml(&edit), before);
}

#[test]
fn replace_all_leaves_a_field_as_it_is_and_says_so() {
    let mut edit = simple("page ");
    edit.apply(Op::InsertField {
        target: target(2),
        at: at(0, 5),
        field: "slidenum".to_owned(),
    })
    .unwrap();
    let done = edit
        .apply(Op::ReplaceAll {
            query: "1".to_owned(),
            options: FindOptions::default(),
            with: "one".to_owned(),
        })
        .unwrap();
    assert_eq!(done.skipped_fields, 1);
    assert_eq!(edit.find("1", FindOptions::default()).unwrap().len(), 1);
}
