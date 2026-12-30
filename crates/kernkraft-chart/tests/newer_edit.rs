// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The newer kinds of chart edited: their data and their parts.

#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;

use common::{parse, theme};
use kernkraft_chart::{
    edit, new_chart, read_ex, steps_ex, AxisOf, Cell, CellEdit, ChartError, ChartOp, ChartPart,
    LegendAt, NewKind, Stacking, Surface, Workbook,
};
use kernkraft_drawing::{ColourMap, Theme};
use kernkraft_font::FontList;
use kernkraft_opc::{Limits, XmlDoc};
use kernkraft_scene::Step;
use kernkraft_typeset::fonts::FontSet;

fn made(kind: NewKind) -> (XmlDoc, Workbook) {
    let made = new_chart(kind, Stacking::None, false).unwrap();
    let doc = parse(std::str::from_utf8(&made.part).unwrap());
    let book = Workbook::from_bytes(made.workbook, &Limits::default()).unwrap();
    (doc, book)
}

/// How many stretches of letters the chart draws.
fn lettered(doc: &XmlDoc) -> usize {
    let theme = Theme::read(&parse(&theme())).unwrap();
    let fonts = FontSet::new(Vec::new(), Arc::new(FontList::default()));
    let surface = Surface {
        theme: &theme,
        map: ColourMap::default(),
        fonts: &fonts,
    };
    let model = read_ex(doc, None, None).unwrap();
    let (drawn, _) = steps_ex(&model, (600.0, 350.0), surface).unwrap();
    drawn
        .iter()
        .filter(|s| matches!(s, Step::Glyphs { .. }))
        .count()
}

fn part(doc: &mut XmlDoc, book: &mut Workbook, part: ChartPart) {
    edit(doc, Some(book), &ChartOp::SetPart(part)).unwrap();
}

#[test]
fn the_parts_of_a_newer_chart_are_set_and_read_back() {
    let (mut doc, mut book) = made(NewKind::Waterfall);
    let title = |text: Option<&str>| ChartPart::Title {
        text: text.map(str::to_owned),
    };
    part(&mut doc, &mut book, title(Some("Cash & carry")));
    part(
        &mut doc,
        &mut book,
        ChartPart::Legend {
            at: Some(LegendAt::Bottom),
        },
    );
    part(&mut doc, &mut book, ChartPart::Gridlines { shown: false });
    let untitled = lettered(&doc);
    part(
        &mut doc,
        &mut book,
        ChartPart::AxisTitle {
            axis: AxisOf::Value,
            text: Some("Pounds".to_owned()),
        },
    );
    assert!(lettered(&doc) > untitled, "the axis title is drawn");
    part(&mut doc, &mut book, ChartPart::DataLabels { shown: false });
    let model = read_ex(&doc, None, None).unwrap();
    assert_eq!(model.title.unwrap().words, "Cash & carry");
    assert!(model.legend.is_some());
    let value = model.axes.iter().find(|a| a.is_value).unwrap();
    assert!(!value.gridlines);
    assert_eq!(value.title.as_ref().unwrap().words, "Pounds");
    assert!(model.series.iter().all(|s| s.labels.is_none()));

    part(&mut doc, &mut book, title(None));
    part(&mut doc, &mut book, ChartPart::Legend { at: None });
    part(&mut doc, &mut book, ChartPart::Gridlines { shown: true });
    part(&mut doc, &mut book, ChartPart::DataLabels { shown: true });
    let model = read_ex(&doc, None, None).unwrap();
    assert!(model.title.is_none() && model.legend.is_none());
    assert!(model.axes.iter().any(|a| a.is_value && a.gridlines));
    assert!(model.series.iter().all(|s| s.labels.is_some()));
}

#[test]
fn the_cells_of_a_newer_chart_are_written_to_its_points() {
    for kind in [NewKind::Funnel, NewKind::Treemap] {
        let (mut doc, mut book) = made(kind);
        let before = read_ex(&doc, None, None).unwrap();
        let data = &before.data[0];
        // The category beside the first value, and the first value: the
        // sheet's columns end with the values.
        let columns = data.levels.len();
        let label = char::from(b'A' + u8::try_from(columns).unwrap() - 1);
        let value = char::from(b'A' + u8::try_from(columns).unwrap());
        let cells = vec![
            CellEdit {
                reference: format!("Sheet1!{label}2"),
                value: Some(Cell::Text("Leaf".to_owned())),
            },
            CellEdit {
                reference: format!("Sheet1!{value}2"),
                value: Some(Cell::Number(41.0)),
            },
        ];
        assert!(edit(&mut doc, Some(&mut book), &ChartOp::SetCells { cells }).unwrap());
        let after = read_ex(&doc, None, None).unwrap();
        assert_eq!(after.data[0].levels[0][0], "Leaf", "{kind:?}");
        assert_eq!(after.data[0].values[0], Some(41.0), "{kind:?}");
    }
    let (mut doc, mut book) = made(NewKind::Funnel);
    let refused = edit(&mut doc, Some(&mut book), &ChartOp::SwitchRowsColumns);
    assert!(matches!(refused, Err(ChartError::Unsupported(_))));
}
