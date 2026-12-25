// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! New charts: every kind reads, draws and has its workbook behind it.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::Arc;

use common::{parse, theme};
use kernkraft_chart::{
    new_chart, read, read_ex, steps, steps_ex, Stacking, Surface, Workbook, ALL_KINDS,
};
use kernkraft_drawing::{ColourMap, Theme};
use kernkraft_font::FontList;
use kernkraft_opc::Limits;
use kernkraft_typeset::fonts::FontSet;

#[test]
fn every_new_kind_draws_and_agrees_with_its_workbook() {
    let theme = Theme::read(&parse(&theme())).unwrap();
    let fonts = FontSet::new(Vec::new(), Arc::new(FontList::default()));
    let surface = Surface {
        theme: &theme,
        map: ColourMap::default(),
        fonts: &fonts,
    };
    for kind in ALL_KINDS {
        let made = new_chart(kind, Stacking::None, false).unwrap();
        let doc = parse(std::str::from_utf8(&made.part).unwrap());
        let book = Workbook::from_bytes(made.workbook.clone(), &Limits::default()).unwrap();
        assert!(!book.used().unwrap().1.is_empty(), "{kind:?}");
        let (drawn, problems) = if made.requires.is_some() {
            let model = read_ex(&doc, None, None).unwrap();
            assert!(!model.series.is_empty() && !model.data[0].values.is_empty());
            steps_ex(&model, (600.0, 350.0), surface).unwrap()
        } else {
            // From the caches alone, as PowerPoint shows it.
            let model = read(&doc, None, None).unwrap();
            let series = &model.groups[0].series[0];
            let values = if series.values.is_empty() {
                &series.x_values
            } else {
                &series.values
            };
            assert!(values.iter().any(Option::is_some), "{kind:?}");
            steps(&model, (600.0, 350.0), surface).unwrap()
        };
        assert!(drawn.len() > 3, "{kind:?}");
        assert!(problems.is_empty(), "{kind:?}: {problems:?}");
    }
}
