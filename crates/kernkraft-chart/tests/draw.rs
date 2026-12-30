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

/// The corners of the first shape filled with `colour`.
fn outline(steps: &[Step], colour: Rgba) -> Vec<(f64, f64)> {
    steps
        .iter()
        .find_map(|step| match step {
            Step::Fill {
                path,
                paint: Paint::Solid(c),
                ..
            } if *c == colour => Some(
                path.segments
                    .iter()
                    .filter_map(|s| match *s {
                        Segment::MoveTo(p) | Segment::LineTo(p) => Some((p.0, p.1)),
                        _ => None,
                    })
                    .collect(),
            ),
            _ => None,
        })
        .unwrap_or_default()
}

/// A perspective view at PowerPoint's usual angles, with a plot laid out by
/// hand as wide as the chart and `high` of its height, and walls to find.
fn perspective(plot: &str, high: f64) -> (String, String) {
    let layout = format!(
        "<c:layout><c:manualLayout><c:layoutTarget val=\"inner\"/><c:xMode val=\"edge\"/>\
         <c:yMode val=\"edge\"/><c:x val=\"0\"/><c:y val=\"0\"/><c:w val=\"1\"/>\
         <c:h val=\"{high}\"/></c:manualLayout></c:layout>"
    );
    let filled = |name: &str, colour: &str| {
        format!(
            "<c:{name}><c:spPr><a:solidFill><a:srgbClr val=\"{colour}\"/></a:solidFill>\
             </c:spPr></c:{name}>"
        )
    };
    let after = format!(
        "<c:view3D><c:rotX val=\"15\"/><c:rotY val=\"20\"/><c:rAngAx val=\"0\"/></c:view3D>{}{}",
        filled("floor", "FF00FF"),
        filled("backWall", "00FFFF")
    );
    (format!("{layout}{plot}{AXES}"), after)
}

const FLOOR: Rgba = Rgba::opaque(255, 0, 255);
const BACK_WALL: Rgba = Rgba::opaque(0, 255, 255);

/// Whether each corner is near the one PowerPoint draws, measured in its
/// picture of the plot, `across` pixels wide.
fn near(found: &[(f64, f64)], measured: &[(f64, f64)], across: f64, within: f64) {
    for &(x, y) in measured {
        let want = (x * SIZE.0 / across, y * SIZE.0 / across);
        assert!(
            found
                .iter()
                .any(|p| (p.0 - want.0).hypot(p.1 - want.1) <= within),
            "no corner near {want:?} among {found:?}"
        );
    }
}

#[test]
fn a_perspective_view_stands_where_powerpoint_draws_it() {
    // Four categories and three series of 3-D lines, in a plot PowerPoint
    // pictured 1700 by 837.
    let lines = format!(
        "<c:line3DChart><c:grouping val=\"standard\"/>{}{}{}<c:gapDepth val=\"150\"/>\
         <c:axId val=\"1\"/><c:axId val=\"2\"/></c:line3DChart>",
        series(0, &[4.3, 2.5, 3.5, 4.5]),
        series(1, &[2.4, 4.4, 1.8, 2.8]),
        series(2, &[2.0, 2.0, 3.0, 5.0])
    );
    let (plot, after) = perspective(&lines, 500.0 * 837.0 / 1700.0 / 300.0);
    let (steps, problems) = draw(&plot, &after);
    assert_eq!(problems, Vec::<String>::new());
    near(
        &outline(&steps, FLOOR),
        &[(95., 644.), (537., 400.), (1616., 503.), (1469., 823.)],
        1700.0,
        1.5,
    );
    near(
        &outline(&steps, BACK_WALL),
        &[(527., 10.), (1645., 66.), (1616., 503.), (537., 400.)],
        1700.0,
        1.5,
    );
}

#[test]
fn a_perspective_area_stands_in_the_middle_of_its_depth() {
    // Five categories of stacked areas, in a plot pictured 1719 by 837: one
    // row, so the box is a fifth as deep as it is wide, and the body takes
    // the middle two fifths of that (a gap depth of 150%).
    let front = "<c:spPr><a:solidFill><a:srgbClr val=\"112233\"/></a:solidFill></c:spPr>";
    let areas = format!(
        "<c:area3DChart><c:grouping val=\"stacked\"/>{}{}<c:axId val=\"1\"/><c:axId val=\"2\"/>\
         </c:area3DChart>",
        series(0, &[32.0, 32.0, 28.0, 12.0, 15.0]).replace("<c:val>", &format!("{front}<c:val>")),
        series(1, &[12.0, 12.0, 12.0, 21.0, 28.0])
    );
    let (plot, after) = perspective(&areas, 500.0 * 837.0 / 1719.0 / 300.0);
    // An area's ends stand at the box's sides.
    let plot = plot.replace(
        "<c:crossAx val=\"1\"/>",
        "<c:crossAx val=\"1\"/><c:crossBetween val=\"midCat\"/>",
    );
    let (steps, problems) = draw(&plot, &after);
    assert_eq!(problems, Vec::<String>::new());
    near(
        &outline(&steps, Rgba::opaque(0x11, 0x22, 0x33)),
        &[(128., 602.), (1608., 786.)],
        1719.0,
        2.5,
    );
}

#[test]
fn a_view_that_is_not_drawn_in_perspective_says_so() {
    let bars = format!(
        "<c:bar3DChart><c:barDir val=\"col\"/>{}<c:axId val=\"1\"/><c:axId val=\"2\"/></c:bar3DChart>",
        series(0, &[1.0, 2.0])
    );
    let (plot, after) = perspective(&bars, 0.8);
    let (_, problems) = draw(&plot, &after);
    assert_eq!(problems, ["the perspective of a 3-D bar chart"]);
    let lines = format!(
        "<c:line3DChart>{}<c:axId val=\"1\"/><c:axId val=\"2\"/></c:line3DChart>",
        series(0, &[1.0, 2.0])
    );
    let (plot, after) = perspective(&lines, 0.8);
    let (_, problems) = draw(&plot, &after.replace("rotY val=\"20\"", "rotY val=\"200\""));
    assert_eq!(problems, ["a 3-D chart seen from behind or below"]);
}

#[test]
fn a_perspective_surface_stands_where_powerpoint_draws_it() {
    // Four categories and three series, in a plot pictured 1686 by 837; the
    // series and categories run to the box's sides.
    let surface = format!(
        "<c:surface3DChart>{}{}{}<c:axId val=\"1\"/><c:axId val=\"2\"/></c:surface3DChart>",
        series(0, &[0.0, 0.0, 0.0, 0.0]),
        series(1, &[0.0, 0.0, 0.0, 0.0]),
        series(2, &[0.0, 0.0, 0.0, 5.0])
    );
    let (plot, after) = perspective(&surface, 500.0 * 837.0 / 1686.0 / 300.0);
    let (steps, problems) = draw(&plot, &after);
    assert_eq!(problems, Vec::<String>::new());
    let corners: Vec<(f64, f64)> = steps
        .iter()
        .flat_map(|step| match step {
            Step::Fill { path, .. } => path.segments.clone(),
            _ => Vec::new(),
        })
        .filter_map(|s| match s {
            Segment::MoveTo(p) | Segment::LineTo(p) => Some((p.0, p.1)),
            _ => None,
        })
        .collect();
    // The front left and the far right corner of the surface at its lowest
    // and highest values.
    near(&corners, &[(92., 645.), (1634., 66.)], 1686.0, 2.5);
}

#[test]
fn a_chart_style_colours_its_series() {
    let plot = format!(
        "<c:barChart><c:barDir val=\"col\"/>{}{}<c:axId val=\"1\"/><c:axId val=\"2\"/></c:barChart>{AXES}",
        series(0, &[4.0]),
        series(1, &[2.0])
    );
    // The colours of the two columns under the style numbered `style`.
    let columns = |style: u32| {
        let xml =
            chart(&plot, "").replace("<c:chart>", &format!("<c:style val=\"{style}\"/><c:chart>"));
        let model = read(&parse(&xml), None, None).unwrap();
        let theme = Theme::read(&parse(&theme())).unwrap();
        let fonts = FontSet::new(Vec::new(), Arc::new(FontList::default()));
        let surface = Surface {
            theme: &theme,
            map: ColourMap::default(),
            fonts: &fonts,
        };
        let (drawn, _) = steps(&model, SIZE, surface).unwrap();
        let mut found: Vec<(u8, u8, u8)> = drawn
            .iter()
            .filter_map(|step| match step {
                Step::Fill {
                    paint: Paint::Solid(c),
                    ..
                } if *c != Rgba::opaque(255, 255, 255) => Some((c.r, c.g, c.b)),
                _ => None,
            })
            .collect();
        found.dedup();
        found
    };
    let colourful = columns(2);
    let one_accent = columns(3);
    let greys = columns(1);
    assert_eq!(colourful.len(), 2, "{colourful:?}");
    assert_eq!(one_accent.len(), 2, "{one_accent:?}");
    assert_ne!(one_accent, colourful);
    // Shades of the first accent: the first darker than the second.
    let light = |c: (u8, u8, u8)| u32::from(c.0) + u32::from(c.1) + u32::from(c.2);
    assert!(
        light(one_accent[0]) < light(one_accent[1]),
        "{one_accent:?}"
    );
    assert!(greys.iter().all(|c| c.0 == c.1 && c.1 == c.2), "{greys:?}");
    // A later row of styles takes the same colours as the first.
    assert_eq!(columns(11), one_accent);
}
