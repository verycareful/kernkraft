// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The newer chart kinds: read, and their shapes placed. Expected places
//! follow what PowerPoint draws for the same data.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::sync::Arc;

use common::{parse, theme};
use kernkraft_chart::{read_ex, steps_ex, Surface};
use kernkraft_drawing::{ColourMap, Theme};
use kernkraft_font::FontList;
use kernkraft_scene::{Paint, Rgba, Segment, Step};
use kernkraft_typeset::fonts::FontSet;

const SIZE: (f64, f64) = (700.0, 400.0);
/// The test theme's first three accents.
const ACCENT1: Rgba = Rgba::opaque(0, 255, 0);
const ACCENT2: Rgba = Rgba::opaque(255, 0, 0);
const ACCENT3: Rgba = Rgba::opaque(0, 0, 255);

fn part(data: &str, plot: &str, beside: &str) -> String {
    format!(
        "<cx:chartSpace xmlns:cx=\"http://schemas.microsoft.com/office/drawing/2014/chartex\" \
         xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\">\
         <cx:chartData>{data}</cx:chartData><cx:chart><cx:plotArea>\
         <cx:plotAreaRegion>{plot}</cx:plotAreaRegion>\
         <cx:axis id=\"0\"><cx:catScaling gapWidth=\"0\"/><cx:tickLabels/></cx:axis>\
         <cx:axis id=\"1\"><cx:valScaling/></cx:axis></cx:plotArea>{beside}</cx:chart></cx:chartSpace>"
    )
}

fn dimension(tag: &str, kind: &str, levels: &[&[&str]]) -> String {
    let levels: String = levels
        .iter()
        .map(|level| {
            let points: String = level
                .iter()
                .enumerate()
                .map(|(i, v)| format!("<cx:pt idx=\"{i}\">{v}</cx:pt>"))
                .collect();
            format!("<cx:lvl ptCount=\"{}\">{points}</cx:lvl>", level.len())
        })
        .collect();
    format!("<cx:{tag} type=\"{kind}\">{levels}</cx:{tag}>")
}

fn data(levels: &[&[&str]], values: &[&str]) -> String {
    format!(
        "<cx:data id=\"0\">{}{}</cx:data>",
        dimension("strDim", "cat", levels),
        dimension("numDim", "val", &[values])
    )
}

fn series(layout: &str, inside: &str) -> String {
    format!("<cx:series layoutId=\"{layout}\"><cx:dataId val=\"0\"/>{inside}</cx:series>")
}

fn draw(xml: &str) -> Vec<Step> {
    let model = read_ex(&parse(xml), None, None).unwrap();
    let theme = Theme::read(&parse(&theme())).unwrap();
    let fonts = FontSet::new(Vec::new(), Arc::new(FontList::default()));
    let surface = Surface {
        theme: &theme,
        map: ColourMap::default(),
        fonts: &fonts,
    };
    let (steps, problems) = steps_ex(&model, SIZE, surface).unwrap();
    assert!(problems.is_empty(), "{problems:?}");
    steps
}

/// The boxes filled with `colour`, as left, top, width and height.
fn filled(steps: &[Step], colour: Rgba) -> Vec<[f64; 4]> {
    steps
        .iter()
        .filter_map(|step| match step {
            Step::Fill {
                path,
                paint: Paint::Solid(c),
                ..
            } if *c == colour => {
                let points: Vec<(f64, f64)> = path
                    .segments
                    .iter()
                    .filter_map(|s| match *s {
                        Segment::MoveTo(p) | Segment::LineTo(p) | Segment::CubicTo(_, _, p) => {
                            Some(p)
                        }
                        _ => None,
                    })
                    .collect();
                let fold = |f: fn(f64, f64) -> f64, start: f64, axis: fn(&(f64, f64)) -> f64| {
                    points.iter().map(axis).fold(start, f)
                };
                let left = fold(f64::min, f64::MAX, |p| p.0);
                let top = fold(f64::min, f64::MAX, |p| p.1);
                let right = fold(f64::max, f64::MIN, |p| p.0);
                let bottom = fold(f64::max, f64::MIN, |p| p.1);
                Some([left, top, right - left, bottom - top])
            }
            _ => None,
        })
        .collect()
}

fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 0.5, "{a} and {b}");
}

#[test]
fn a_waterfall_floats_each_step_on_the_running_total() {
    let xml = part(
        &data(&[&["a", "b", "c", "d"]], &["120", "24", "-48", "96"]),
        &series(
            "waterfall",
            "<cx:layoutPr><cx:subtotals><cx:idx val=\"0\"/><cx:idx val=\"3\"/></cx:subtotals></cx:layoutPr>",
        ),
        "",
    );
    let steps = draw(&xml);
    let (up, down, total) = (
        filled(&steps, ACCENT1),
        filled(&steps, ACCENT2),
        filled(&steps, ACCENT3),
    );
    assert_eq!((up.len(), down.len(), total.len()), (1, 1, 2));
    // 120 to 144 upwards, then 144 down to 96, then the total of 96.
    let unit = total[0][3] / 120.0;
    near(up[0][3], 24.0 * unit);
    near(down[0][3], 48.0 * unit);
    near(total[1][3], 96.0 * unit);
    near(up[0][1] + up[0][3], total[0][1]);
    near(down[0][1], up[0][1]);
}

#[test]
fn a_histogram_counts_values_in_bins_that_hold_their_upper_edge() {
    let values = ["1", "5", "5", "6", "9", "10", "13", "17"];
    let xml = part(
        &data(&[&["x"; 8]], &values),
        &series(
            "clusteredColumn",
            "<cx:layoutPr><cx:binning intervalClosed=\"r\"><cx:binSize val=\"4\"/></cx:binning></cx:layoutPr>",
        ),
        "",
    );
    // [1,5]: 1 5 5; (5,9]: 6 9; (9,13]: 10 13; (13,17]: 17.
    let bars = filled(&draw(&xml), ACCENT1);
    assert_eq!(bars.len(), 4);
    near(bars[1][3] * 3.0, bars[0][3] * 2.0);
    near(bars[3][3] * 3.0, bars[0][3]);
}

#[test]
fn a_pareto_chart_sums_by_category_and_sorts_the_sums() {
    let xml = part(
        &data(&[&["b", "a", "b", "c"]], &["1", "6", "2", "1"]),
        &format!(
            "{}<cx:series layoutId=\"paretoLine\" ownerIdx=\"0\"/>",
            series(
                "clusteredColumn",
                "<cx:layoutPr><cx:aggregation/></cx:layoutPr>"
            )
        ),
        "",
    );
    let bars = filled(&draw(&xml), ACCENT1);
    assert_eq!(bars.len(), 3);
    // a 6, b 3, c 1.
    near(bars[0][3], bars[1][3] * 2.0);
    near(bars[1][3], bars[2][3] * 3.0);
}

#[test]
fn a_funnel_centres_bars_as_wide_as_their_values() {
    let xml = part(
        &data(&[&["a", "b"]], &["500", "100"]),
        &series("funnel", ""),
        "",
    );
    let bars = filled(&draw(&xml), ACCENT1);
    assert_eq!(bars.len(), 2);
    near(bars[1][2] * 5.0, bars[0][2]);
    near(bars[0][0] + bars[0][2] / 2.0, bars[1][0] + bars[1][2] / 2.0);
}

#[test]
fn a_treemap_gives_each_leaf_area_in_proportion() {
    let xml = part(
        &data(
            &[&["p", "q", "r"], &["B1", "B1", "B2"]],
            &["30", "30", "20"],
        ),
        &series("treemap", ""),
        "",
    );
    let steps = draw(&xml);
    let (first, second) = (filled(&steps, ACCENT1), filled(&steps, ACCENT2));
    assert_eq!((first.len(), second.len()), (2, 1));
    let area = |b: &[f64; 4]| b[2] * b[3];
    near(area(&second[0]) / area(&first[0]) * 100.0, 200.0 / 3.0);
    // The larger branch takes the left, as tall as the plot.
    for leaf in &first {
        assert!(leaf[0] + leaf[2] <= second[0][0] + 0.5);
    }
}

#[test]
fn a_sunburst_draws_a_ring_for_each_level() {
    let xml = part(
        &data(
            &[&["p", "", "r"], &["s", "q", "t"], &["B1", "B1", "B2"]],
            &["1", "1", "2"],
        ),
        &series("sunburst", ""),
        "",
    );
    let steps = draw(&xml);
    // q is a leaf at the middle level, so nothing stands outside it.
    assert_eq!(filled(&steps, ACCENT1).len(), 4);
    assert_eq!(filled(&steps, ACCENT2).len(), 3);
}

#[test]
fn a_box_reaches_the_quartiles_the_exclusive_way() {
    let values = ["1", "2", "3", "4", "5", "6", "7", "100"];
    let xml = part(
        &data(&[&["x"; 8]], &values),
        &series(
            "boxWhisker",
            "<cx:layoutPr><cx:visibility meanMarker=\"0\" outliers=\"1\" nonoutliers=\"0\"/>\
             <cx:statistics quartileMethod=\"exclusive\"/></cx:layoutPr>",
        ),
        "",
    );
    let boxes = filled(&draw(&xml), ACCENT1);
    // The box and the outlier's dot. Exclusive quartiles are 2.25 and 6.75.
    assert_eq!(boxes.len(), 2);
    let outlier = boxes.iter().min_by(|a, b| a[3].total_cmp(&b[3])).unwrap();
    let big = boxes.iter().max_by(|a, b| a[3].total_cmp(&b[3])).unwrap();
    // The outlier at 100 stands far above the box of 2.25 to 6.75.
    near(
        (big[1] - outlier[1] - outlier[3] / 2.0) / big[3],
        (100.0 - 6.75) / 4.5,
    );
}
