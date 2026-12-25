// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Changing a diagram's data model (ECMA-376 Part 1, 21.4.3).

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use kernkraft_diagram::edit::{self, Definitions, Draft, Item, Place};
use kernkraft_diagram::{DataModel, DiagramError};
use kernkraft_opc::{Limits, XmlDoc};

fn parse(bytes: Vec<u8>) -> XmlDoc {
    XmlDoc::parse(Arc::from(bytes), &Limits::default()).unwrap()
}

/// Ids in the order asked for: `i1`, `i2` and on.
fn counter() -> impl FnMut() -> String {
    let mut next = 0;
    move || {
        next += 1;
        format!("i{next}")
    }
}

fn draft(text: &str, children: Vec<Draft>) -> Draft {
    Draft {
        text: text.to_owned(),
        children,
    }
}

fn leaf(text: &str) -> Draft {
    draft(text, Vec::new())
}

/// `A{B{B1}, C{C1}, D}` and `E`.
fn sample() -> XmlDoc {
    let items = [
        draft(
            "A",
            vec![
                draft("B", vec![leaf("B1")]),
                draft("C", vec![leaf("C1")]),
                leaf("D"),
            ],
        ),
        leaf("E"),
    ];
    let mut ids = counter();
    parse(edit::new_data(&items, &Definitions::default(), false, &mut ids).unwrap())
}

/// The tree as text: `A{B{B1},C},E`.
fn shown(items: &[Item]) -> String {
    let parts: Vec<String> = items
        .iter()
        .map(|i| {
            if i.children.is_empty() {
                i.text.clone()
            } else {
                format!("{}{{{}}}", i.text, shown(&i.children))
            }
        })
        .collect();
    parts.join(",")
}

fn tree(data: &XmlDoc) -> String {
    // What the layout reads must still be a tree.
    DataModel::read(data.clone()).unwrap();
    shown(&edit::outline(data).unwrap())
}

fn id_of(data: &XmlDoc, text: &str) -> String {
    fn find(items: &[Item], text: &str) -> Option<String> {
        items.iter().find_map(|i| {
            if i.text == text {
                Some(i.id.clone())
            } else {
                find(&i.children, text)
            }
        })
    }
    find(&edit::outline(data).unwrap(), text).unwrap()
}

/// The `srcOrd` of each parent's connections count up from 0.
fn orders_are_whole(data: &XmlDoc) {
    let text = String::from_utf8(data.to_bytes()).unwrap();
    let mut seen: std::collections::BTreeMap<String, Vec<u32>> = Default::default();
    for connection in text.split("<dgm:cxn ").skip(1) {
        let value = |name: &str| {
            connection
                .split(&format!("{name}=\""))
                .nth(1)
                .and_then(|r| r.split('"').next())
                .unwrap()
                .to_owned()
        };
        if connection.split('>').next().unwrap().contains("type=") {
            continue;
        }
        seen.entry(value("srcId"))
            .or_default()
            .push(value("srcOrd").parse().unwrap());
    }
    for (parent, mut orders) in seen {
        orders.sort_unstable();
        let whole: Vec<u32> = (0..orders.len() as u32).collect();
        assert_eq!(orders, whole, "under {parent}");
    }
}

#[test]
fn a_new_data_model_reads_back_as_drafted() {
    assert_eq!(tree(&sample()), "A{B{B1},C{C1},D},E");
}

#[test]
fn promote_and_demote_keep_children() {
    let mut data = sample();
    let c = id_of(&data, "C");
    edit::promote(&mut data, &c).unwrap();
    // The item that followed C now stands below it, so the order reads on.
    assert_eq!(tree(&data), "A{B{B1}},C{C1,D},E");
    orders_are_whole(&data);
    edit::demote(&mut data, &c).unwrap();
    assert_eq!(tree(&data), "A{B{B1},C{C1,D}},E");
    orders_are_whole(&data);
}

#[test]
fn an_item_with_nowhere_to_go_is_refused() {
    let mut data = sample();
    let (a, b) = (id_of(&data, "A"), id_of(&data, "B"));
    let before = data.to_bytes();
    assert!(matches!(
        edit::promote(&mut data, &a),
        Err(DiagramError::Refused(_))
    ));
    assert!(matches!(
        edit::demote(&mut data, &a),
        Err(DiagramError::Refused(_))
    ));
    assert!(matches!(
        edit::demote(&mut data, &b),
        Err(DiagramError::Refused(_))
    ));
    assert!(matches!(
        edit::promote(&mut data, "nothing"),
        Err(DiagramError::NoPoint(_))
    ));
    assert_eq!(data.to_bytes(), before);
}

#[test]
fn items_are_added_after_before_and_below() {
    let mut data = sample();
    let mut ids = {
        let mut next = 0;
        move || {
            next += 1;
            format!("n{next}")
        }
    };
    let c = id_of(&data, "C");
    edit::add(&mut data, Some(&c), Place::After, "after", &mut ids).unwrap();
    edit::add(&mut data, Some(&c), Place::Before, "before", &mut ids).unwrap();
    edit::add(&mut data, Some(&c), Place::Below, "below", &mut ids).unwrap();
    edit::add(&mut data, None, Place::After, "last", &mut ids).unwrap();
    assert_eq!(tree(&data), "A{B{B1},before,C{C1,below},after,D},E,last");
    orders_are_whole(&data);
}

#[test]
fn a_removed_item_leaves_its_own_items_in_its_place() {
    let mut data = sample();
    let c = id_of(&data, "C");
    let points = |data: &XmlDoc| {
        String::from_utf8(data.to_bytes())
            .unwrap()
            .matches("<dgm:pt ")
            .count()
    };
    let held = points(&data);
    edit::remove(&mut data, &c).unwrap();
    assert_eq!(tree(&data), "A{B{B1},C1,D},E");
    // The item and its two transitions.
    assert_eq!(points(&data), held - 3);
    orders_are_whole(&data);
}

#[test]
fn an_item_moves_among_those_beside_it() {
    let mut data = sample();
    let d = id_of(&data, "D");
    edit::move_by(&mut data, &d, -2).unwrap();
    assert_eq!(tree(&data), "A{D,B{B1},C{C1}},E");
    edit::move_by(&mut data, &d, 9).unwrap();
    assert_eq!(tree(&data), "A{B{B1},C{C1},D},E");
    orders_are_whole(&data);
}

#[test]
fn new_words_keep_the_look_of_the_words_not_changed() {
    let mut data = parse(
        br#"<dgm:dataModel xmlns:dgm="http://schemas.openxmlformats.org/drawingml/2006/diagram" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><dgm:ptLst><dgm:pt modelId="d" type="doc"/><dgm:pt modelId="n"><dgm:t><a:bodyPr/><a:p><a:r><a:rPr i="1"/><a:t>one </a:t></a:r><a:r><a:rPr b="1"/><a:t>two</a:t></a:r></a:p></dgm:t></dgm:pt></dgm:ptLst><dgm:cxnLst><dgm:cxn modelId="c" srcId="d" destId="n" srcOrd="0" destOrd="0"/></dgm:cxnLst></dgm:dataModel>"#
            .to_vec(),
    );
    edit::set_text(&mut data, "n", "1 two\nthree").unwrap();
    assert_eq!(tree(&data), "1 two\nthree");
    let text = String::from_utf8(data.to_bytes()).unwrap();
    assert!(text.contains(r#"<a:rPr i="1"/><a:t>1 </a:t>"#), "{text}");
    assert!(text.contains(r#"<a:rPr b="1"/><a:t>two</a:t>"#), "{text}");
}

#[test]
fn a_line_break_typed_in_a_run_keeps_its_look_on_both_sides() {
    let mut data = sample();
    let a = id_of(&data, "A");
    edit::set_text(&mut data, &a, "up\u{000B}down").unwrap();
    assert_eq!(edit::outline(&data).unwrap()[0].text, "up\u{000B}down");
}

#[test]
fn the_direction_is_a_variable_of_the_whole_diagram() {
    let mut data = sample();
    let mut ids = {
        let mut next = 0;
        move || {
            next += 1;
            format!("v{next}")
        }
    };
    assert!(!edit::is_reversed(&data, "root").unwrap());
    edit::set_reversed(&mut data, true, "root", "layout", &mut ids).unwrap();
    assert!(edit::is_reversed(&data, "root").unwrap());
    let text = String::from_utf8(data.to_bytes()).unwrap();
    assert!(text.contains(r#"<dgm:dir val="rev"/>"#), "{text}");
    edit::set_reversed(&mut data, false, "root", "layout", &mut ids).unwrap();
    assert!(!edit::is_reversed(&data, "root").unwrap());
    // Changing the layout drops what belonged to its nodes.
    edit::drop_presentation(&mut data).unwrap();
    let text = String::from_utf8(data.to_bytes()).unwrap();
    assert!(!text.contains("pres"), "{text}");
    assert_eq!(tree(&data), "A{B{B1},C{C1},D},E");
}

#[test]
fn the_definitions_named_are_read_back() {
    let mut data = sample();
    let named = Definitions {
        layout: Some(("urn:l".to_owned(), "list".to_owned())),
        style: Some(("urn:s".to_owned(), "simple".to_owned())),
        colours: Some(("urn:c".to_owned(), "accent1".to_owned())),
    };
    edit::set_definitions(&mut data, &named).unwrap();
    assert_eq!(edit::definitions(&data).unwrap(), named);
}
