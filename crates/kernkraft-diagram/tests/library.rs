// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Kern's own layouts, colour sets and styles: every layout with 1, 3, 5 and
//! 12 items keeps its shapes in the frame and its text in its shapes.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeSet;
use std::sync::Arc;

use kernkraft_diagram::edit::{self, Definitions, Draft};
use kernkraft_diagram::library::{Category, KernLayout, LAYOUTS};
use kernkraft_diagram::looks::{colours_for, style_for, COLOUR_SETS, STYLES};
use kernkraft_diagram::{Diagram, Measure};
use kernkraft_drawing::{read_text, set_text, StyleText, TextContext, TextSource, Theme};
use kernkraft_font::FontList;
use kernkraft_opc::{Limits, NodeId, XmlDoc};
use kernkraft_scene::Rect;
use kernkraft_typeset::fonts::FontSet;

const DML: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const EMU_PER_POINT: f64 = 12_700.0;
const FRAME: (f64, f64) = (600.0, 400.0);
/// Places are written in whole EMU, and sums of shares round.
const CLOSE: f64 = 0.5;

fn parse(bytes: Vec<u8>) -> XmlDoc {
    XmlDoc::parse(Arc::from(bytes), &Limits::default()).unwrap()
}

fn theme() -> Theme {
    let colours: String = [
        "dk1", "lt1", "dk2", "lt2", "accent1", "accent2", "accent3", "accent4", "accent5",
        "accent6", "hlink", "folHlink",
    ]
    .iter()
    .map(|name| format!("<a:{name}><a:srgbClr val=\"336699\"/></a:{name}>"))
    .collect();
    let font = "<a:latin typeface=\"Carlito\"/><a:ea typeface=\"\"/><a:cs typeface=\"\"/>";
    Theme::read(&parse(
        format!(
            "<a:theme xmlns:a=\"{DML}\"><a:themeElements><a:clrScheme name=\"t\">{colours}</a:clrScheme>\
             <a:fontScheme name=\"t\"><a:majorFont>{font}</a:majorFont><a:minorFont>{font}</a:minorFont>\
             </a:fontScheme><a:fmtScheme name=\"t\">\
             <a:fillStyleLst><a:noFill/><a:noFill/><a:noFill/></a:fillStyleLst>\
             <a:lnStyleLst><a:ln/><a:ln/><a:ln/></a:lnStyleLst><a:effectStyleLst/>\
             <a:bgFillStyleLst><a:noFill/></a:bgFillStyleLst></a:fmtScheme></a:themeElements></a:theme>"
        )
        .into_bytes(),
    ))
    .unwrap()
}

fn word(at: usize) -> Draft {
    Draft {
        text: format!("Item {}", at + 1),
        children: Vec::new(),
    }
}

/// `count` items: a row of them, or for a hierarchy a tree of them with up
/// to three under each.
fn items(category: Category, count: usize) -> Vec<Draft> {
    if category != Category::Hierarchy {
        return (0..count).map(word).collect();
    }
    let mut made: Vec<Draft> = (0..count).map(word).collect();
    for at in (1..count).rev() {
        let child = made.remove(at);
        made[(at - 1) / 3].children.insert(0, child);
    }
    made
}

struct Shape {
    place: [f64; 4],
    rotation: f64,
    text: Vec<String>,
    /// Whether the text stands in its box at the size it was given.
    fits: bool,
    filled: bool,
}

fn all(doc: &XmlDoc, node: NodeId, local: &str, out: &mut Vec<NodeId>) {
    for child in doc.children(node) {
        if doc.name(child).local == local {
            out.push(child);
        }
        all(doc, child, local, out);
    }
}

fn every(doc: &XmlDoc, node: NodeId, local: &str) -> Vec<NodeId> {
    let mut out = Vec::new();
    all(doc, node, local, &mut out);
    out
}

fn number(doc: &XmlDoc, node: NodeId, name: &str) -> f64 {
    doc.attr(node, None, name)
        .map_or(0.0, |v| v.parse().unwrap())
}

fn rect_of(doc: &XmlDoc, transform: NodeId) -> [f64; 4] {
    let off = every(doc, transform, "off")[0];
    let ext = every(doc, transform, "ext")[0];
    [
        number(doc, off, "x") / EMU_PER_POINT,
        number(doc, off, "y") / EMU_PER_POINT,
        number(doc, ext, "cx") / EMU_PER_POINT,
        number(doc, ext, "cy") / EMU_PER_POINT,
    ]
}

fn draw(layout: &KernLayout, count: usize, theme: &Theme, fonts: &FontSet) -> Vec<Shape> {
    let definition = parse(layout.definition(false));
    let colours = parse(colours_for(&COLOUR_SETS[0], &definition, false));
    let style = parse(style_for(&STYLES[0], &definition, false));
    let mut next = 0;
    let mut ids = move || {
        next += 1;
        format!("i{next}")
    };
    let data = edit::new_data(
        &items(layout.category, count),
        &Definitions::default(),
        false,
        &mut ids,
    )
    .unwrap();
    let measure = Measure { theme, fonts };
    let bytes = Diagram::read(parse(data), &definition, Some(style), Some(colours))
        .unwrap()
        .drawing(FRAME.0, FRAME.1, &measure)
        .unwrap();
    let doc = parse(bytes);
    let style = StyleText {
        typeface: Some("+mn-lt".to_owned()),
        ..StyleText::default()
    };
    every(&doc, doc.root(), "sp")
        .into_iter()
        .map(|shape| {
            let transform = every(&doc, shape, "xfrm")[0];
            let place = rect_of(&doc, transform);
            let rotation = number(&doc, transform, "rot") / 60_000.0;
            let mut text = Vec::new();
            let mut fits = true;
            if let Some(&body) = every(&doc, shape, "txBody").first() {
                let area = every(&doc, shape, "txXfrm")
                    .first()
                    .map_or(place, |&t| rect_of(&doc, t));
                let read = read_text(
                    &TextSource {
                        doc: &doc,
                        body,
                        inherited: &[],
                        style: &style,
                    },
                    &TextContext {
                        theme,
                        fonts,
                        fields: &|_| None,
                        pictures: &|_| None,
                    },
                )
                .unwrap();
                let rect = Rect {
                    x: 0.0,
                    y: 0.0,
                    width: area[2],
                    height: area[3],
                };
                let laid = set_text(&read, rect, fonts).unwrap();
                fits = laid.height <= area[3] + CLOSE
                    && laid.lines.iter().all(|l| l.rect.width <= area[2] + CLOSE);
                text = laid
                    .texts
                    .iter()
                    .filter(|t| !t.is_empty())
                    .cloned()
                    .collect();
            }
            let filled = !every(&doc, shape, "solidFill").is_empty();
            Shape {
                place,
                rotation,
                text,
                fits,
                filled,
            }
        })
        .collect()
}

/// The box around a shape turned about its middle.
fn around(shape: &Shape) -> [f64; 4] {
    let [x, y, wide, tall] = shape.place;
    let (sin, cos) = shape.rotation.to_radians().sin_cos();
    let width = wide * cos.abs() + tall * sin.abs();
    let height = wide * sin.abs() + tall * cos.abs();
    [
        x + (wide - width) / 2.0,
        y + (tall - height) / 2.0,
        width,
        height,
    ]
}

/// Every layout with each number of items, with what went wrong.
fn wrong(check: impl Fn(&KernLayout, usize, &[Shape]) -> Option<String>) -> Vec<String> {
    let theme = theme();
    let fonts = FontSet::new(Vec::new(), Arc::new(FontList::default()));
    let mut found = Vec::new();
    for layout in &LAYOUTS {
        for count in [1, 3, 5, 12] {
            let shapes = draw(layout, count, &theme, &fonts);
            if let Some(what) = check(layout, count, &shapes) {
                found.push(format!("{} with {count}: {what}", layout.key));
            }
        }
    }
    found
}

#[test]
fn there_are_three_layouts_of_each_kind_with_names_of_their_own() {
    assert_eq!(LAYOUTS.len(), 24);
    let keys: BTreeSet<&str> = LAYOUTS.iter().map(|l| l.key).collect();
    let names: BTreeSet<&str> = LAYOUTS.iter().map(|l| l.name).collect();
    assert_eq!((keys.len(), names.len()), (24, 24));
    for category in [
        Category::List,
        Category::Process,
        Category::Cycle,
        Category::Hierarchy,
        Category::Relationship,
        Category::Matrix,
        Category::Pyramid,
        Category::Picture,
    ] {
        let of = LAYOUTS.iter().filter(|l| l.category == category).count();
        assert_eq!(of, 3, "{category:?}");
    }
}

#[test]
fn every_shape_stays_in_the_frame() {
    let out = wrong(|_, _, shapes| {
        shapes.iter().map(around).find_map(|[x, y, w, h]| {
            let inside =
                x >= -CLOSE && y >= -CLOSE && x + w <= FRAME.0 + CLOSE && y + h <= FRAME.1 + CLOSE;
            (!inside).then(|| format!("[{x:.1}, {y:.1}, {w:.1}, {h:.1}]"))
        })
    });
    assert!(out.is_empty(), "{out:#?}");
}

#[test]
fn every_item_is_written_once_and_fits_its_shape() {
    let out = wrong(|_, count, shapes| {
        let written: Vec<&str> = shapes
            .iter()
            .flat_map(|s| s.text.iter().map(String::as_str))
            .collect();
        let distinct: BTreeSet<&str> = written.iter().copied().collect();
        if written.len() != count || distinct.len() != count {
            return Some(format!("wrote {written:?}"));
        }
        shapes
            .iter()
            .find(|s| !s.fits)
            .map(|s| format!("{:?} does not fit {:?}", s.text, s.place))
    });
    assert!(out.is_empty(), "{out:#?}");
}

#[test]
fn each_colour_set_fills_the_shapes() {
    let definition = parse(LAYOUTS[0].definition(false));
    for set in &COLOUR_SETS {
        let text = String::from_utf8(colours_for(set, &definition, false)).unwrap();
        assert!(
            text.contains("name=\"node1\"><dgm:fillClrLst meth"),
            "{}",
            set.key
        );
        assert!(text.contains(&set.id()), "{}", set.key);
    }
    let theme = theme();
    let fonts = FontSet::new(Vec::new(), Arc::new(FontList::default()));
    let shapes = draw(&LAYOUTS[0], 3, &theme, &fonts);
    assert!(shapes.iter().all(|s| s.filled));
}

#[test]
fn a_branch_with_nothing_below_takes_no_room() {
    let theme = theme();
    let fonts = FontSet::new(Vec::new(), Arc::new(FontList::default()));
    let indented = LAYOUTS.iter().find(|l| l.key == "indented").unwrap();
    // One item with two below it, neither with any of its own.
    let shapes = draw(indented, 3, &theme, &fonts);
    let card = |words: &str| {
        shapes
            .iter()
            .find(|s| s.text.iter().any(|t| t == words))
            .unwrap()
            .place
    };
    let (first, second) = (card("Item 2"), card("Item 3"));
    let gap = second[1] - (first[1] + first[3]);
    assert!(gap > 0.0 && gap < first[3], "{first:?} {second:?}");
}
