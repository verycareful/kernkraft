// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! What a chart draws: where its shapes stand and that every kind draws.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::Arc;

use common::{chart, parse, theme};
use kernkraft_chart::{read, steps, Surface};
use kernkraft_drawing::{ColourMap, Theme};
use kernkraft_font::FontList;
use kernkraft_scene::{Paint, Rgba, Segment, Step};
use kernkraft_typeset::fonts::FontSet;

const SIZE: (f64, f64) = (500.0, 300.0);

fn draw(plot: &str, after: &str) -> (Vec<Step>, Vec<String>) {
    let model = read(&parse(&chart(plot, after)), None, None).unwrap();
    let theme = Theme::read(&parse(&theme())).unwrap();
    let fonts = FontSet::new(Vec::new(), Arc::new(FontList::default()));
    let surface = Surface {
        theme: &theme,
        map: ColourMap::default(),
        fonts: &fonts,
    };
    steps(&model, SIZE, surface).unwrap()
}

fn series(index: u32, values: &[f64]) -> String {
    let points: String = values
        .iter()
        .enumerate()
        .map(|(i, v)| format!("<c:pt idx=\"{i}\"><c:v>{v}</c:v></c:pt>"))
        .collect();
    format!(
        "<c:ser><c:idx val=\"{index}\"/><c:order val=\"{index}\"/><c:val><c:numLit>\
         <c:ptCount val=\"{}\"/>{points}</c:numLit></c:val></c:ser>",
        values.len()
    )
}

const AXES: &str =
    "<c:catAx><c:axId val=\"1\"/><c:axPos val=\"b\"/><c:crossAx val=\"2\"/></c:catAx>\
<c:valAx><c:axId val=\"2\"/><c:axPos val=\"l\"/><c:crossAx val=\"1\"/></c:valAx>";

/// The boxes of the shapes filled with `colour`, as left, top and bottom.
fn filled(steps: &[Step], colour: Rgba) -> Vec<(f64, f64, f64)> {
    steps
        .iter()
        .filter_map(|step| match step {
            Step::Fill {
                path,
                paint: Paint::Solid(c),
                ..
            } if *c == colour => {
                let points = || {
                    path.segments.iter().filter_map(|s| match *s {
                        Segment::MoveTo(p) | Segment::LineTo(p) => Some(p),
                        _ => None,
                    })
                };
                let least = |a: f64, b: f64| a.min(b);
                Some((
                    points().map(|p| p.0).reduce(least)?,
                    points().map(|p| p.1).reduce(least)?,
                    points().map(|p| p.1).reduce(f64::max)?,
                ))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn percent_stacks_sum_to_the_axis() {
    let plot = format!(
        "<c:barChart><c:barDir val=\"col\"/><c:grouping val=\"percentStacked\"/>{}{}\
         <c:overlap val=\"100\"/><c:axId val=\"1\"/><c:axId val=\"2\"/></c:barChart>{AXES}",
        series(0, &[1.0, 30.0]),
        series(1, &[3.0, 10.0])
    );
    let (steps, problems) = draw(&plot, "");
    assert!(problems.is_empty(), "{problems:?}");
    let lower = filled(&steps, Rgba::opaque(0, 255, 0));
    let upper = filled(&steps, Rgba::opaque(255, 0, 0));
    assert_eq!((lower.len(), upper.len()), (2, 2));
    for (a, b) in lower.iter().zip(&upper) {
        assert!((a.1 - b.2).abs() < 1e-6, "one stands on the other");
        assert!(
            (b.1 - upper[0].1).abs() < 1e-6,
            "each stack reaches the top"
        );
    }
    // A quarter and three quarters of the first stack.
    let (a, b) = (lower[0].2 - lower[0].1, upper[0].2 - upper[0].1);
    assert!((a * 3.0 - b).abs() < 1e-6, "{a} and {b}");
}

#[test]
fn every_kind_draws() {
    let both = format!(
        "{}{}",
        series(0, &[4.0, 2.0, 3.0]),
        series(1, &[1.0, 5.0, 2.0])
    );
    let ids = "<c:axId val=\"1\"/><c:axId val=\"2\"/>";
    let extra = "<c:trendline><c:trendlineType val=\"linear\"/><c:dispEq val=\"1\"/></c:trendline>\
                 <c:errBars><c:errValType val=\"stdErr\"/></c:errBars></c:ser>";
    let trended = series(0, &[4.0, 2.0, 3.0]).replace("</c:ser>", extra);
    let table = "<c:dTable><c:showOutline val=\"1\"/><c:showKeys val=\"1\"/></c:dTable>";
    let axes = [
        ("barChart", ""),
        ("bar3DChart", "<c:shape val=\"cylinder\"/>"),
        ("lineChart", "<c:marker val=\"1\"/>"),
        ("line3DChart", ""),
        ("areaChart", ""),
        ("area3DChart", ""),
        ("scatterChart", ""),
        ("bubbleChart", ""),
        ("radarChart", ""),
        ("stockChart", "<c:hiLowLines/><c:upDownBars/>"),
        ("surfaceChart", ""),
        ("surface3DChart", "<c:wireframe val=\"1\"/>"),
    ];
    for (kind, more) in axes {
        let plot = format!("<c:{kind}>{both}{more}{ids}</c:{kind}>{AXES}{table}");
        let (steps, problems) = draw(&plot, "<c:legend/>");
        assert!(problems.is_empty(), "{kind}: {problems:?}");
        assert!(!steps.is_empty(), "{kind}");
    }
    for kind in ["pieChart", "pie3DChart", "doughnutChart", "ofPieChart"] {
        let plot = format!("<c:{kind}><c:varyColors val=\"1\"/>{both}</c:{kind}>");
        let (steps, problems) = draw(&plot, "<c:legend/>");
        assert!(
            problems.is_empty() && !steps.is_empty(),
            "{kind}: {problems:?}"
        );
    }
    let plot = format!("<c:lineChart>{trended}{ids}</c:lineChart>{AXES}");
    assert!(draw(&plot, "").1.is_empty());
}

#[test]
fn a_chart_of_nothing_draws_its_area() {
    let (_, problems) = draw("<c:barChart/>", "");
    assert!(problems.is_empty(), "{problems:?}");
    let (_, problems) = draw("", "");
    assert_eq!(problems.len(), 1);
}

#[test]
fn a_scatter_series_with_no_line_still_shows_its_points() {
    let plot = "<c:scatterChart><c:scatterStyle val=\"lineMarker\"/><c:ser><c:idx val=\"0\"/><c:order val=\"0\"/>\
        <c:spPr><a:ln><a:noFill/></a:ln></c:spPr><c:xVal><c:numLit><c:ptCount val=\"1\"/><c:pt idx=\"0\"><c:v>1</c:v></c:pt></c:numLit></c:xVal>\
        <c:yVal><c:numLit><c:ptCount val=\"1\"/><c:pt idx=\"0\"><c:v>2</c:v></c:pt></c:numLit></c:yVal></c:ser>\
        <c:axId val=\"1\"/><c:axId val=\"2\"/></c:scatterChart>\
        <c:valAx><c:axId val=\"1\"/><c:axPos val=\"b\"/><c:crossAx val=\"2\"/></c:valAx>\
        <c:valAx><c:axId val=\"2\"/><c:axPos val=\"l\"/><c:crossAx val=\"1\"/></c:valAx>";
    let (steps, _) = draw(plot, "");
    assert_eq!(filled(&steps, Rgba::opaque(0, 255, 0)).len(), 1);
}
