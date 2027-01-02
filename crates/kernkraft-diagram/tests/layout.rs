// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Small layout definitions, one or more for each algorithm (ECMA-376
//! Part 1, 21.4.7.1), with every place worked out by hand. Lengths are in
//! points.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use kernkraft_diagram::{Diagram, DiagramError, Measure};
use kernkraft_drawing::Theme;
use kernkraft_font::FontList;
use kernkraft_opc::{Limits, NodeId, XmlDoc};
use kernkraft_typeset::fonts::FontSet;

const DGM: &str = "http://schemas.openxmlformats.org/drawingml/2006/diagram";
const DML: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const EMU_PER_POINT: f64 = 12_700.0;
/// Places are written in whole EMU.
const CLOSE: f64 = 0.001;

fn parse(text: &str) -> XmlDoc {
    XmlDoc::parse(Arc::from(text.as_bytes()), &Limits::default()).unwrap()
}

fn theme() -> Theme {
    let colours: String = [
        "dk1", "lt1", "dk2", "lt2", "accent1", "accent2", "accent3", "accent4", "accent5",
        "accent6", "hlink", "folHlink",
    ]
    .iter()
    .map(|name| format!("<a:{name}><a:srgbClr val=\"000000\"/></a:{name}>"))
    .collect();
    let font = "<a:latin typeface=\"Carlito\"/><a:ea typeface=\"\"/><a:cs typeface=\"\"/>";
    Theme::read(&parse(&format!(
        "<a:theme xmlns:a=\"{DML}\"><a:themeElements><a:clrScheme name=\"t\">{colours}</a:clrScheme>\
         <a:fontScheme name=\"t\"><a:majorFont>{font}</a:majorFont><a:minorFont>{font}</a:minorFont>\
         </a:fontScheme><a:fmtScheme name=\"t\">\
         <a:fillStyleLst><a:noFill/><a:noFill/><a:noFill/></a:fillStyleLst>\
         <a:lnStyleLst><a:ln/><a:ln/><a:ln/></a:lnStyleLst><a:effectStyleLst/>\
         <a:bgFillStyleLst><a:noFill/></a:bgFillStyleLst></a:fmtScheme></a:themeElements></a:theme>"
    )))
    .unwrap()
}

/// A data model of the nodes named, each under the node at the given place in
/// the list, or under the document where that is `None`.
fn data(nodes: &[(&str, Option<usize>)]) -> XmlDoc {
    let mut points = String::from("<dgm:pt modelId=\"doc\" type=\"doc\"/>");
    let mut connections = String::new();
    let mut orders = vec![0; nodes.len() + 1];
    for (at, (words, parent)) in nodes.iter().enumerate() {
        points += &format!(
            "<dgm:pt modelId=\"n{at}\"><dgm:t><a:bodyPr/><a:p><a:r><a:t>{words}</a:t></a:r></a:p></dgm:t></dgm:pt>\
             <dgm:pt modelId=\"p{at}\" type=\"parTrans\"/><dgm:pt modelId=\"s{at}\" type=\"sibTrans\"/>"
        );
        let source = parent.map_or_else(|| "doc".to_owned(), |p| format!("n{p}"));
        let slot = parent.map_or(0, |p| p + 1);
        connections += &format!(
            "<dgm:cxn modelId=\"c{at}\" srcId=\"{source}\" destId=\"n{at}\" srcOrd=\"{}\" destOrd=\"0\" \
             parTransId=\"p{at}\" sibTransId=\"s{at}\"/>",
            orders[slot]
        );
        orders[slot] += 1;
    }
    parse(&format!(
        "<dgm:dataModel xmlns:dgm=\"{DGM}\" xmlns:a=\"{DML}\"><dgm:ptLst>{points}</dgm:ptLst>\
         <dgm:cxnLst>{connections}</dgm:cxnLst></dgm:dataModel>"
    ))
}

/// Three nodes under the document.
fn three() -> XmlDoc {
    data(&[("One", None), ("Two", None), ("Three", None)])
}

struct Shape {
    name: String,
    /// `[x, y, width, height]`.
    place: [f64; 4],
    geometry: String,
    /// The values of the geometry's adjustments.
    guides: Vec<i64>,
    /// The size of each run of text, in points.
    sizes: Vec<f64>,
    /// The level of each paragraph, from 0.
    levels: Vec<String>,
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

fn attribute(doc: &XmlDoc, node: NodeId, name: &str) -> Option<String> {
    doc.attr(node, None, name).map(str::to_owned)
}

/// The shapes drawn for `root`, the items of the definition's one layout node,
/// in a frame of `width` by `height`.
fn draw(data: XmlDoc, root: &str, width: f64, height: f64) -> Vec<Shape> {
    let layout = parse(&format!(
        "<dgm:layoutDef xmlns:dgm=\"{DGM}\" uniqueId=\"test\">\
         <dgm:layoutNode name=\"root\">{root}</dgm:layoutNode></dgm:layoutDef>"
    ));
    let theme = theme();
    let fonts = FontSet::new(Vec::new(), Arc::new(FontList::default()));
    let measure = Measure {
        theme: &theme,
        fonts: &fonts,
    };
    let bytes = Diagram::read(data, &layout, None, None)
        .unwrap()
        .drawing(width, height, &measure)
        .unwrap();
    let doc = XmlDoc::parse(Arc::from(bytes), &Limits::default()).unwrap();
    every(&doc, doc.root(), "sp")
        .into_iter()
        .map(|shape| {
            let first = |local: &str| every(&doc, shape, local).first().copied();
            let transform = first("xfrm").unwrap();
            let off = every(&doc, transform, "off")[0];
            let ext = every(&doc, transform, "ext")[0];
            let number = |node: NodeId, name: &str| {
                attribute(&doc, node, name).unwrap().parse::<f64>().unwrap() / EMU_PER_POINT
            };
            let geometry = first("prstGeom")
                .and_then(|g| attribute(&doc, g, "prst"))
                .unwrap_or_else(|| "custom".to_owned());
            Shape {
                name: attribute(&doc, first("cNvPr").unwrap(), "name").unwrap(),
                place: [
                    number(off, "x"),
                    number(off, "y"),
                    number(ext, "cx"),
                    number(ext, "cy"),
                ],
                geometry,
                guides: every(&doc, shape, "gd")
                    .into_iter()
                    .filter_map(|g| {
                        attribute(&doc, g, "fmla")?
                            .strip_prefix("val ")?
                            .parse()
                            .ok()
                    })
                    .collect(),
                sizes: every(&doc, shape, "rPr")
                    .into_iter()
                    .filter_map(|r| attribute(&doc, r, "sz")?.parse::<f64>().ok())
                    .map(|hundredths| hundredths / 100.0)
                    .collect(),
                levels: every(&doc, shape, "pPr")
                    .into_iter()
                    .map(|p| attribute(&doc, p, "lvl").unwrap_or_else(|| "0".to_owned()))
                    .collect(),
            }
        })
        .collect()
}

#[track_caller]
fn assert_places(shapes: &[Shape], wanted: &[(&str, [f64; 4])]) {
    let found: Vec<(&str, [f64; 4])> = shapes.iter().map(|s| (s.name.as_str(), s.place)).collect();
    assert_eq!(found.len(), wanted.len(), "{found:?}");
    for ((name, got), (wanted_name, want)) in found.iter().zip(wanted) {
        assert_eq!(name, wanted_name, "{found:?}");
        for side in 0..4 {
            assert!(
                (got[side] - want[side]).abs() < CLOSE,
                "{name}: {got:?}, not {want:?}"
            );
        }
    }
}

/// A node for each data node, a rectangle that shows the node's text.
fn boxes(name: &str) -> String {
    format!(
        "<dgm:forEach name=\"{name}s\" axis=\"ch\" ptType=\"node\">\
         <dgm:layoutNode name=\"{name}\"><dgm:alg type=\"tx\"/><dgm:shape type=\"rect\"/>\
         <dgm:presOf axis=\"desOrSelf\" ptType=\"node\"/></dgm:layoutNode></dgm:forEach>"
    )
}

/// As [`boxes`], with `between` after each but the last.
fn boxes_and(name: &str, between: &str) -> String {
    format!(
        "<dgm:forEach name=\"{name}s\" axis=\"ch\" ptType=\"node\">\
         <dgm:layoutNode name=\"{name}\"><dgm:alg type=\"tx\"/><dgm:shape type=\"rect\"/>\
         <dgm:presOf axis=\"desOrSelf\" ptType=\"node\"/></dgm:layoutNode>\
         <dgm:forEach name=\"{name}gaps\" axis=\"followSib\" ptType=\"sibTrans\" cnt=\"1\">{between}\
         </dgm:forEach></dgm:forEach>"
    )
}

/// `w` and `h` of each node as shares of the width, and `w` of each sibling
/// transition as a share of a node's.
fn sized(width: f64, height: f64, gap: f64) -> String {
    format!(
        "<dgm:constr type=\"w\" for=\"ch\" ptType=\"node\" refType=\"w\" fact=\"{width}\"/>\
         <dgm:constr type=\"h\" for=\"ch\" ptType=\"node\" refType=\"w\" refFor=\"ch\" refPtType=\"node\" fact=\"{height}\"/>\
         <dgm:constr type=\"w\" for=\"ch\" ptType=\"sibTrans\" refType=\"w\" refFor=\"ch\" refPtType=\"node\" fact=\"{gap}\"/>"
    )
}

#[test]
fn a_row_shrinks_to_fit_and_a_gap_draws_nothing() {
    // Three of 400 by 200 and two gaps of 100 are 1400 long in 400: all
    // shrinks by 2/7, in both directions since height follows width.
    let root = format!(
        "<dgm:alg type=\"lin\"/><dgm:constrLst>{}</dgm:constrLst>{}",
        sized(1.0, 0.5, 0.25),
        boxes_and(
            "box",
            "<dgm:layoutNode name=\"gap\"><dgm:alg type=\"sp\"/></dgm:layoutNode>"
        )
    );
    let shapes = draw(three(), &root, 400.0, 200.0);
    let (wide, tall, step) = (800.0 / 7.0, 400.0 / 7.0, 1000.0 / 7.0);
    let top = (200.0 - tall) / 2.0;
    assert_places(
        &shapes,
        &[
            ("box", [0.0, top, wide, tall]),
            ("box", [step, top, wide, tall]),
            ("box", [2.0 * step, top, wide, tall]),
        ],
    );
}

#[test]
fn a_length_from_what_holds_a_node_stands_over_its_own() {
    // The row of the test above: the gap says it is 100 mm wide, and the row
    // that holds it says 100 points.
    let root = format!(
        "<dgm:alg type=\"lin\"/><dgm:constrLst>{}</dgm:constrLst>{}",
        sized(1.0, 0.5, 0.25),
        boxes_and(
            "box",
            "<dgm:layoutNode name=\"gap\"><dgm:alg type=\"sp\"/><dgm:constrLst>\
             <dgm:constr type=\"w\" val=\"100\"/></dgm:constrLst></dgm:layoutNode>"
        )
    );
    let shapes = draw(three(), &root, 400.0, 200.0);
    let (wide, tall, step) = (800.0 / 7.0, 400.0 / 7.0, 1000.0 / 7.0);
    let top = (200.0 - tall) / 2.0;
    assert_places(
        &shapes,
        &[
            ("box", [0.0, top, wide, tall]),
            ("box", [step, top, wide, tall]),
            ("box", [2.0 * step, top, wide, tall]),
        ],
    );
}

#[test]
fn a_composite_moves_edges_and_sizes_by_their_offsets() {
    let set = |kind: &str, from: &str, fact: f64| {
        format!(
            "<dgm:constr type=\"{kind}\" for=\"ch\" forName=\"a\" refType=\"{from}\" fact=\"{fact}\"/>"
        )
    };
    // 400 wide less 200, and from the top to 200 less 50 at the bottom.
    let constraints = [
        set("w", "w", 1.0),
        set("wOff", "w", -0.5),
        set("t", "h", 0.0),
        set("b", "h", 1.0),
        set("bOff", "h", -0.25),
    ]
    .concat();
    let root = format!(
        "<dgm:alg type=\"composite\"/><dgm:constrLst>{constraints}</dgm:constrLst>\
         <dgm:layoutNode name=\"a\"><dgm:shape type=\"rect\"/></dgm:layoutNode>"
    );
    let shapes = draw(three(), &root, 400.0, 200.0);
    assert_places(&shapes, &[("a", [100.0, 25.0, 200.0, 150.0])]);
}

#[test]
fn a_composite_child_with_no_width_runs_to_the_far_edge() {
    let root = "<dgm:alg type=\"composite\"/><dgm:constrLst>\
         <dgm:constr type=\"l\" for=\"ch\" forName=\"a\" refType=\"w\" fact=\"0.25\"/>\
         </dgm:constrLst><dgm:layoutNode name=\"a\"><dgm:shape type=\"rect\"/></dgm:layoutNode>";
    let shapes = draw(three(), root, 400.0, 200.0);
    // 300 wide, and then centred.
    assert_places(&shapes, &[("a", [50.0, 0.0, 300.0, 200.0])]);
}

#[test]
fn a_hierarchy_centres_over_a_child_made_of_shapes_by_its_whole() {
    let rect = |name: &str| {
        format!("<dgm:layoutNode name=\"{name}\"><dgm:shape type=\"rect\"/></dgm:layoutNode>")
    };
    // A picture on a fifth of the width and words beside it.
    let pair = format!(
        "<dgm:layoutNode name=\"pair\"><dgm:alg type=\"composite\"/><dgm:constrLst>\
         <dgm:constr type=\"w\" for=\"ch\" forName=\"picture\" refType=\"w\" fact=\"0.2\"/>\
         <dgm:constr type=\"l\" for=\"ch\" forName=\"words\" refType=\"w\" fact=\"0.2\"/>\
         </dgm:constrLst>{}{}</dgm:layoutNode>",
        rect("picture"),
        rect("words")
    );
    let root = format!(
        "<dgm:alg type=\"hierChild\"/><dgm:constrLst>\
         <dgm:constr type=\"w\" for=\"des\" forName=\"box\" refType=\"w\"/>\
         <dgm:constr type=\"h\" for=\"des\" forName=\"box\" refType=\"w\" fact=\"0.25\"/>\
         <dgm:constr type=\"w\" for=\"des\" forName=\"pair\" refType=\"w\"/>\
         <dgm:constr type=\"h\" for=\"des\" forName=\"pair\" refType=\"w\" fact=\"0.25\"/>\
         </dgm:constrLst>\
         <dgm:forEach name=\"tops\" axis=\"ch\" ptType=\"node\">\
         <dgm:layoutNode name=\"top\"><dgm:alg type=\"hierRoot\"/>\
         <dgm:layoutNode name=\"box\"><dgm:alg type=\"tx\"/><dgm:shape type=\"rect\"/>\
         <dgm:presOf axis=\"self\"/></dgm:layoutNode>\
         <dgm:layoutNode name=\"kids\"><dgm:alg type=\"hierChild\">\
         <dgm:param type=\"linDir\" val=\"fromT\"/></dgm:alg>\
         <dgm:forEach name=\"lower\" axis=\"ch\" ptType=\"node\">{pair}</dgm:forEach>\
         </dgm:layoutNode></dgm:layoutNode></dgm:forEach>"
    );
    let shapes = draw(
        data(&[("One", None), ("Two", Some(0))]),
        &root,
        400.0,
        200.0,
    );
    assert_places(
        &shapes,
        &[
            ("box", [0.0, 0.0, 400.0, 100.0]),
            ("picture", [0.0, 100.0, 80.0, 100.0]),
            ("words", [80.0, 100.0, 320.0, 100.0]),
        ],
    );
}

#[test]
fn heights_made_equal_with_no_length_named_stay_as_they_are() {
    // The same row, its heights then said to be equal.
    let root = format!(
        "<dgm:alg type=\"lin\"/><dgm:constrLst>{}\
         <dgm:constr type=\"h\" for=\"ch\" ptType=\"node\" op=\"equ\"/></dgm:constrLst>{}",
        sized(1.0, 0.5, 0.25),
        boxes_and(
            "box",
            "<dgm:layoutNode name=\"gap\"><dgm:alg type=\"sp\"/></dgm:layoutNode>"
        )
    );
    let shapes = draw(three(), &root, 400.0, 200.0);
    let (wide, tall, step) = (800.0 / 7.0, 400.0 / 7.0, 1000.0 / 7.0);
    let top = (200.0 - tall) / 2.0;
    assert_places(
        &shapes,
        &[
            ("box", [0.0, top, wide, tall]),
            ("box", [step, top, wide, tall]),
            ("box", [2.0 * step, top, wide, tall]),
        ],
    );
}

#[test]
fn a_line_without_arrows_is_as_thick_as_its_stem() {
    let line = "<dgm:layoutNode name=\"line\"><dgm:alg type=\"conn\">\
         <dgm:param type=\"endSty\" val=\"noArr\"/></dgm:alg><dgm:shape type=\"conn\"/>\
         <dgm:constrLst><dgm:constr type=\"stemThick\" refType=\"h\" fact=\"0.1\"/></dgm:constrLst>\
         </dgm:layoutNode>";
    let root = format!(
        "<dgm:alg type=\"lin\"/><dgm:constrLst>{}\
         <dgm:constr type=\"h\" for=\"ch\" ptType=\"sibTrans\" refType=\"h\" fact=\"0.5\"/>\
         </dgm:constrLst>{}",
        sized(1.0, 0.5, 0.25),
        boxes_and("box", line)
    );
    let shapes = draw(three(), &root, 400.0, 200.0);
    // The row shrinks by 2/7, and the line's 100 with it: a tenth of that.
    let stem = shapes.iter().find(|s| s.name == "line").unwrap();
    assert!(
        (stem.place[3] - 20.0 / 7.0).abs() < CLOSE,
        "{:?}",
        stem.place
    );
}

#[test]
fn a_row_spaced_by_its_transitions_takes_no_other_space() {
    // The same row, with a space between children named as well.
    let root = format!(
        "<dgm:alg type=\"lin\"/><dgm:constrLst>{}\
         <dgm:constr type=\"sp\" refType=\"w\" fact=\"0.2\"/></dgm:constrLst>{}",
        sized(1.0, 0.5, 0.25),
        boxes_and(
            "box",
            "<dgm:layoutNode name=\"gap\"><dgm:alg type=\"sp\"/></dgm:layoutNode>"
        )
    );
    let shapes = draw(three(), &root, 400.0, 200.0);
    let (wide, tall, step) = (800.0 / 7.0, 400.0 / 7.0, 1000.0 / 7.0);
    let top = (200.0 - tall) / 2.0;
    assert_places(
        &shapes,
        &[
            ("box", [0.0, top, wide, tall]),
            ("box", [step, top, wide, tall]),
            ("box", [2.0 * step, top, wide, tall]),
        ],
    );
}

#[test]
fn a_row_whose_widths_follow_its_heights_shrinks_along_itself_only() {
    // Three squares of the height, 600 long in 400.
    let root = format!(
        "<dgm:alg type=\"lin\"/><dgm:constrLst>\
         <dgm:constr type=\"h\" for=\"ch\" ptType=\"node\" refType=\"h\"/>\
         <dgm:constr type=\"w\" for=\"ch\" ptType=\"node\" refType=\"h\" refFor=\"ch\" refPtType=\"node\"/>\
         </dgm:constrLst>{}",
        boxes("box")
    );
    let shapes = draw(three(), &root, 400.0, 200.0);
    let wide = 400.0 / 3.0;
    assert_places(
        &shapes,
        &[
            ("box", [0.0, 0.0, wide, 200.0]),
            ("box", [wide, 0.0, wide, 200.0]),
            ("box", [2.0 * wide, 0.0, wide, 200.0]),
        ],
    );
}

#[test]
fn an_edge_nothing_names_is_read_from_the_middle_and_size() {
    let set = |name: &str, kind: &str, from: &str, fact: f64| {
        format!(
            "<dgm:constr type=\"{kind}\" for=\"ch\" forName=\"{name}\" refType=\"{from}\" fact=\"{fact}\"/>"
        )
    };
    // A dot set by its middle, and a line from the top down to it.
    let constraints = [
        set("dot", "w", "w", 0.1),
        set("dot", "h", "w", 0.1),
        set("dot", "ctrY", "h", 0.8),
        set("line", "w", "w", 0.1),
        set("line", "t", "h", 0.0),
        "<dgm:constr type=\"b\" for=\"ch\" forName=\"line\" refType=\"t\" refFor=\"ch\" refForName=\"dot\"/>"
            .to_owned(),
    ]
    .concat();
    let rect = |name: &str| {
        format!("<dgm:layoutNode name=\"{name}\"><dgm:shape type=\"rect\"/></dgm:layoutNode>")
    };
    let root = format!(
        "<dgm:alg type=\"composite\"/><dgm:constrLst>{constraints}</dgm:constrLst>{}{}",
        rect("dot"),
        rect("line")
    );
    let shapes = draw(three(), &root, 400.0, 200.0);
    // The dot runs from 140 to 180, and both are centred.
    assert_places(
        &shapes,
        &[
            ("dot", [180.0, 150.0, 40.0, 40.0]),
            ("line", [180.0, 10.0, 40.0, 140.0]),
        ],
    );
}

#[test]
fn edges_and_sizes_nothing_names_come_from_the_ones_named() {
    let set = |name: &str, kind: &str, from: &str, fact: f64| {
        format!(
            "<dgm:constr type=\"{kind}\" for=\"ch\" forName=\"{name}\" refType=\"{from}\" fact=\"{fact}\"/>"
        )
    };
    let of = |name: &str, kind: &str, edge: &str, other: &str| {
        format!(
            "<dgm:constr type=\"{kind}\" for=\"ch\" forName=\"{name}\" refType=\"{edge}\" refFor=\"ch\" refForName=\"{other}\"/>"
        )
    };
    // A dot set by its far edge, a line down to its near one, and a bar as
    // wide as the line's far edge is from its near one.
    let constraints = [
        set("dot", "w", "w", 0.1),
        set("dot", "h", "w", 0.1),
        set("dot", "b", "h", 0.9),
        set("line", "l", "w", 0.1),
        set("line", "r", "w", 0.5),
        set("line", "t", "h", 0.0),
        of("line", "b", "t", "dot"),
        set("bar", "h", "h", 0.1),
        set("bar", "t", "h", 0.9),
        of("bar", "w", "w", "line"),
    ]
    .concat();
    let rect = |name: &str| {
        format!("<dgm:layoutNode name=\"{name}\"><dgm:shape type=\"rect\"/></dgm:layoutNode>")
    };
    let root = format!(
        "<dgm:alg type=\"composite\"/><dgm:constrLst>{constraints}</dgm:constrLst>{}{}{}",
        rect("dot"),
        rect("line"),
        rect("bar")
    );
    let shapes = draw(three(), &root, 400.0, 200.0);
    // What they cover is 200 across, so it is moved 100 to the middle.
    assert_places(
        &shapes,
        &[
            ("dot", [100.0, 140.0, 40.0, 40.0]),
            ("line", [140.0, 0.0, 160.0, 140.0]),
            ("bar", [100.0, 180.0, 160.0, 20.0]),
        ],
    );
}

#[test]
fn a_square_too_tall_for_its_holder_takes_the_holders_height() {
    // The box beside the dot keeps its own quarter of the width, so a dot
    // left 400 tall would not come out the same after fitting.
    let root = "<dgm:alg type=\"composite\"/><dgm:constrLst>\
        <dgm:constr type=\"w\" for=\"ch\" forName=\"dot\" refType=\"w\"/>\
        <dgm:constr type=\"h\" for=\"ch\" forName=\"dot\" refType=\"w\" refFor=\"ch\" refForName=\"dot\" op=\"equ\"/>\
        <dgm:constr type=\"l\" for=\"ch\" forName=\"side\" refType=\"r\" refFor=\"ch\" refForName=\"dot\"/>\
        <dgm:constr type=\"w\" for=\"ch\" forName=\"side\" refType=\"w\" fact=\"0.25\"/>\
        <dgm:constr type=\"h\" for=\"ch\" forName=\"side\" refType=\"h\"/>\
        </dgm:constrLst>\
        <dgm:layoutNode name=\"dot\"><dgm:shape type=\"ellipse\"/></dgm:layoutNode>\
        <dgm:layoutNode name=\"side\"><dgm:shape type=\"rect\"/></dgm:layoutNode>";
    let shapes = draw(three(), root, 400.0, 200.0);
    assert_places(
        &shapes,
        &[
            ("dot", [50.0, 0.0, 200.0, 200.0]),
            ("side", [250.0, 0.0, 100.0, 200.0]),
        ],
    );
}

#[test]
fn a_child_said_to_be_as_tall_as_another_stays_so_after_shrinking() {
    // The card is half as tall as it is wide at most, so shrinking the row
    // shortens it, and the spine beside it with it.
    let root = "<dgm:alg type=\"lin\"/><dgm:constrLst>\
        <dgm:constr type=\"w\" for=\"ch\" forName=\"card\" refType=\"w\"/>\
        <dgm:constr type=\"h\" for=\"ch\" forName=\"card\" refType=\"h\"/>\
        <dgm:constr type=\"w\" for=\"ch\" forName=\"spine\" refType=\"w\" fact=\"0.1\"/>\
        <dgm:constr type=\"h\" for=\"ch\" forName=\"spine\" refType=\"h\" refFor=\"ch\" refForName=\"card\" op=\"equ\"/>\
        </dgm:constrLst>\
        <dgm:layoutNode name=\"card\"><dgm:alg type=\"sp\"/><dgm:shape type=\"rect\"/>\
        <dgm:constrLst><dgm:constr type=\"h\" refType=\"w\" op=\"lte\" fact=\"0.5\"/></dgm:constrLst></dgm:layoutNode>\
        <dgm:layoutNode name=\"spine\"><dgm:alg type=\"sp\"/><dgm:shape type=\"rect\"/></dgm:layoutNode>";
    let shapes = draw(three(), root, 400.0, 200.0);
    let (card, high) = (4000.0 / 11.0, 2000.0 / 11.0);
    assert_places(
        &shapes,
        &[
            ("card", [0.0, (200.0 - high) / 2.0, card, high]),
            ("spine", [card, (200.0 - high) / 2.0, 400.0 - card, high]),
        ],
    );
}

#[test]
fn a_share_of_a_gap_that_was_not_made_is_still_a_share() {
    // No child is named `wide`; `gap` is half of what it would be.
    let root = format!(
        "<dgm:alg type=\"lin\"/><dgm:constrLst>\
         <dgm:constr type=\"w\" for=\"ch\" forName=\"box\" refType=\"w\"/>\
         <dgm:constr type=\"w\" for=\"ch\" forName=\"wide\" refType=\"w\" fact=\"0.5\"/>\
         <dgm:constr type=\"w\" for=\"ch\" forName=\"gap\" refType=\"w\" refFor=\"ch\" refForName=\"wide\" fact=\"0.5\"/>\
         </dgm:constrLst>{}",
        boxes_and(
            "box",
            "<dgm:layoutNode name=\"gap\"><dgm:alg type=\"sp\"/><dgm:shape/></dgm:layoutNode>"
        )
    );
    let two = data(&[("1", None), ("2", None)]);
    let shapes = draw(two, &root, 400.0, 200.0);
    // 400, 100 and 400 into 400.
    let (wide, gap) = (1600.0 / 9.0, 400.0 / 9.0);
    assert_places(
        &shapes,
        &[
            ("box", [0.0, 0.0, wide, 200.0]),
            ("box", [wide + gap, 0.0, wide, 200.0]),
        ],
    );
}

#[test]
fn a_column_over_an_endless_row_is_as_wide_as_the_row_needs() {
    // A table of two trees: the first has two leaves, so it takes twice the
    // width of the second, and its top box spans both.
    let each = |name: &str, inside: &str| {
        format!("<dgm:forEach name=\"{name}s\" axis=\"ch\" ptType=\"node\">{inside}</dgm:forEach>")
    };
    let shape = |name: &str| {
        format!(
            "<dgm:layoutNode name=\"{name}\"><dgm:alg type=\"tx\"/><dgm:shape type=\"rect\"/>\
             <dgm:presOf axis=\"self\"/></dgm:layoutNode>"
        )
    };
    let below = format!(
        "<dgm:layoutNode name=\"below\"><dgm:alg type=\"lin\"/><dgm:ruleLst>\
         <dgm:rule type=\"w\" val=\"INF\"/></dgm:ruleLst>{}</dgm:layoutNode>",
        each("leaf", &shape("leaf"))
    );
    let tower = format!(
        "<dgm:layoutNode name=\"tower\"><dgm:alg type=\"lin\"><dgm:param type=\"linDir\" val=\"fromT\"/>\
         </dgm:alg><dgm:constrLst><dgm:constr type=\"w\" for=\"ch\" forName=\"top\" refType=\"w\" \
         refFor=\"ch\" refForName=\"below\" op=\"gte\"/></dgm:constrLst>{}{below}</dgm:layoutNode>",
        shape("top")
    );
    let set = |kind: &str, name: &str, from: &str, fact: f64| {
        format!(
            "<dgm:constr type=\"{kind}\" for=\"des\" forName=\"{name}\" refType=\"{from}\" fact=\"{fact}\"/>"
        )
    };
    let constraints = [
        set("w", "tower", "w", 1.0),
        set("w", "top", "w", 1.0),
        set("w", "below", "w", 1.0),
        set("w", "leaf", "w", 1.0),
        set("h", "top", "h", 0.5),
        set("h", "leaf", "h", 0.5),
    ]
    .concat();
    let root = format!(
        "<dgm:alg type=\"lin\"/><dgm:constrLst>{constraints}</dgm:constrLst>{}",
        each("tower", &tower)
    );
    let family = data(&[
        ("A", None),
        ("B", Some(0)),
        ("C", Some(0)),
        ("D", None),
        ("E", Some(3)),
    ]);
    let shapes = draw(family, &root, 400.0, 200.0);
    let leaf = 400.0 / 3.0;
    assert_places(
        &shapes,
        &[
            ("top", [0.0, 0.0, 2.0 * leaf, 100.0]),
            ("leaf", [0.0, 100.0, leaf, 100.0]),
            ("leaf", [leaf, 100.0, leaf, 100.0]),
            ("top", [2.0 * leaf, 0.0, leaf, 100.0]),
            ("leaf", [2.0 * leaf, 100.0, leaf, 100.0]),
        ],
    );
}

#[test]
fn a_snake_breaks_into_the_rows_that_keep_cells_largest() {
    // Four cells of 400 by 240 with gaps of 40 in 400 by 200: two to a row
    // shrinks by 200/520, which no other count betters.
    let root = format!(
        "<dgm:alg type=\"snake\"/><dgm:constrLst>{}\
         <dgm:constr type=\"sp\" refType=\"w\" refFor=\"ch\" refPtType=\"node\" fact=\"0.1\"/>\
         </dgm:constrLst>{}",
        sized(1.0, 0.6, 0.1),
        boxes_and(
            "box",
            "<dgm:layoutNode name=\"gap\"><dgm:alg type=\"sp\"/></dgm:layoutNode>"
        )
    );
    let four = data(&[("1", None), ("2", None), ("3", None), ("4", None)]);
    let shapes = draw(four, &root, 400.0, 200.0);
    let scale = 200.0 / 520.0;
    let (wide, tall) = (400.0 * scale, 240.0 * scale);
    let left = (400.0 - 2.0 * wide - 40.0 * scale) / 2.0;
    let (right, below) = (left + wide + 40.0 * scale, tall + 40.0 * scale);
    assert_places(
        &shapes,
        &[
            ("box", [left, 0.0, wide, tall]),
            ("box", [right, 0.0, wide, tall]),
            ("box", [left, below, wide, tall]),
            ("box", [right, below, wide, tall]),
        ],
    );
}

#[test]
fn a_cycle_stands_its_nodes_round_a_circle() {
    // Four squares of side d touching along the chords: the radius is d/√2,
    // and the whole spans d·(1+√2), which is the height of 200.
    let root = format!(
        "<dgm:alg type=\"cycle\"><dgm:param type=\"stAng\" val=\"0\"/>\
         <dgm:param type=\"spanAng\" val=\"360\"/></dgm:alg>\
         <dgm:constrLst>{}</dgm:constrLst>{}",
        sized(1.0, 1.0, 0.0),
        boxes("box")
    );
    let four = data(&[("1", None), ("2", None), ("3", None), ("4", None)]);
    let shapes = draw(four, &root, 400.0, 200.0);
    let side = 200.0 * (2.0_f64.sqrt() - 1.0);
    let radius = side / 2.0_f64.sqrt();
    let at = |x: f64, y: f64| [200.0 + x - side / 2.0, 100.0 + y - side / 2.0, side, side];
    assert_places(
        &shapes,
        &[
            ("box", at(0.0, -radius)),
            ("box", at(radius, 0.0)),
            ("box", at(0.0, radius)),
            ("box", at(-radius, 0.0)),
        ],
    );
}

#[test]
fn a_cycle_of_nodes_and_gaps_curves_its_arrows_round_the_circle() {
    // Two nodes and two gaps half their size, a quarter turn apart: the
    // radius is three quarters of a node, and the whole is two nodes tall.
    let gap = "<dgm:layoutNode name=\"space\"><dgm:alg type=\"sp\"/><dgm:shape/></dgm:layoutNode>";
    let arrow = "<dgm:forEach name=\"arrows\" axis=\"followSib\" ptType=\"sibTrans\" cnt=\"1\" \
                 hideLastTrans=\"0\"><dgm:layoutNode name=\"arrow\"><dgm:alg type=\"conn\">\
                 <dgm:param type=\"connRout\" val=\"curve\"/><dgm:param type=\"begPts\" val=\"radial\"/>\
                 <dgm:param type=\"endPts\" val=\"radial\"/></dgm:alg><dgm:shape type=\"conn\"/>\
                 </dgm:layoutNode></dgm:forEach>";
    let root = format!(
        "<dgm:alg type=\"cycle\"><dgm:param type=\"stAng\" val=\"0\"/>\
         <dgm:param type=\"spanAng\" val=\"360\"/></dgm:alg><dgm:constrLst>\
         <dgm:constr type=\"w\" for=\"ch\" forName=\"node\" refType=\"w\"/>\
         <dgm:constr type=\"h\" for=\"ch\" forName=\"node\" refType=\"w\"/>\
         <dgm:constr type=\"w\" for=\"ch\" forName=\"space\" refType=\"w\" fact=\"0.5\"/>\
         <dgm:constr type=\"h\" for=\"ch\" forName=\"space\" refType=\"w\" fact=\"0.5\"/>\
         <dgm:constr type=\"h\" for=\"ch\" ptType=\"sibTrans\" refType=\"w\" fact=\"0.075\"/>\
         </dgm:constrLst><dgm:forEach name=\"nodes\" axis=\"ch\" ptType=\"node\">{gap}\
         <dgm:layoutNode name=\"node\"><dgm:alg type=\"tx\"/><dgm:shape type=\"rect\"/>\
         <dgm:presOf axis=\"desOrSelf\" ptType=\"node\"/></dgm:layoutNode>{arrow}</dgm:forEach>"
    );
    let two = data(&[("1", None), ("2", None)]);
    let shapes = draw(two, &root, 400.0, 200.0);
    let side = 159.75;
    let ring = [200.0 - side / 2.0, 100.0 - side / 2.0, side, side];
    assert_places(
        &shapes,
        &[
            ("node", [225.0, 50.0, 100.0, 100.0]),
            ("arrow", ring),
            ("node", [75.0, 50.0, 100.0, 100.0]),
            ("arrow", ring),
        ],
    );
    // Band, head angle, end, start and head width: each arrow leaves its
    // node where the circle does, at asin(2/3), and stops a head short of
    // the next.
    assert_eq!(shapes[1].geometry, "circularArrow");
    assert_eq!(
        shapes[1].guides,
        [2817, 171_887, 8_119_494, 2_508_619, 3286]
    );
}

#[test]
fn a_composite_places_by_edges_and_middles_and_centres_the_whole() {
    let part = |name: &str| {
        format!("<dgm:layoutNode name=\"{name}\"><dgm:shape type=\"rect\"/></dgm:layoutNode>")
    };
    let set = |name: &str, kind: &str, from: &str, fact: f64| {
        format!(
            "<dgm:constr type=\"{kind}\" for=\"ch\" forName=\"{name}\" refType=\"{from}\" fact=\"{fact}\"/>"
        )
    };
    // a: by its left and top. b: by its right and bottom. c: by its middle.
    let constraints = [
        set("a", "l", "w", 0.1),
        set("a", "w", "w", 0.5),
        set("a", "h", "h", 0.5),
        set("b", "r", "w", 1.0),
        set("b", "b", "h", 1.0),
        set("b", "w", "w", 0.25),
        set("b", "h", "h", 0.25),
        set("c", "ctrX", "w", 0.5),
        set("c", "ctrY", "h", 0.5),
        set("c", "w", "w", 0.2),
        set("c", "h", "h", 0.2),
    ]
    .concat();
    let root = format!(
        "<dgm:alg type=\"composite\"/><dgm:constrLst>{constraints}</dgm:constrLst>{}{}{}",
        part("a"),
        part("b"),
        part("c")
    );
    let shapes = draw(three(), &root, 400.0, 200.0);
    // Together they run from 40 to 400: 360 wide, so moved 20 to the left.
    assert_places(
        &shapes,
        &[
            ("a", [20.0, 0.0, 200.0, 100.0]),
            ("b", [280.0, 150.0, 100.0, 50.0]),
            ("c", [140.0, 80.0, 80.0, 40.0]),
        ],
    );
}

#[test]
fn a_hierarchy_centres_a_parent_over_its_children_and_fills_the_frame() {
    let shape = "<dgm:layoutNode name=\"box\"><dgm:alg type=\"tx\"/><dgm:shape type=\"rect\"/>\
                 <dgm:presOf/></dgm:layoutNode>";
    let tree = |name: &str, below: &str| {
        format!(
            "<dgm:forEach name=\"{name}s\" axis=\"ch\" ptType=\"node\">\
             <dgm:layoutNode name=\"{name}\"><dgm:alg type=\"hierRoot\"/>{shape}{below}\
             </dgm:layoutNode></dgm:forEach>"
        )
    };
    let kids = format!(
        "<dgm:layoutNode name=\"kids\"><dgm:alg type=\"hierChild\"/>{}</dgm:layoutNode>",
        tree("leaf", "")
    );
    let of_width = |kind: &str, name: &str, fact: f64| {
        format!(
            "<dgm:constr type=\"{kind}\" for=\"des\" forName=\"{name}\" refType=\"w\" fact=\"{fact}\"/>"
        )
    };
    let constraints = [
        of_width("w", "box", 0.25),
        of_width("h", "box", 0.125),
        of_width("sp", "tree", 0.05),
        of_width("sibSp", "kids", 0.1),
    ]
    .concat();
    let root = format!(
        "<dgm:alg type=\"hierChild\"/><dgm:constrLst>{constraints}</dgm:constrLst>{}",
        tree("tree", &kids)
    );
    let family = data(&[("A", None), ("B", Some(0)), ("C", Some(0))]);
    // In 480 wide: boxes of 120 by 60, 24 below the parent and 48 between
    // the children, 288 by 144 in all, which is enlarged by 5/3 to 480 by 240.
    let shapes = draw(family, &root, 480.0, 240.0);
    assert_places(
        &shapes,
        &[
            ("box", [140.0, 0.0, 200.0, 100.0]),
            ("box", [0.0, 140.0, 200.0, 100.0]),
            ("box", [280.0, 140.0, 200.0, 100.0]),
        ],
    );
}

#[test]
fn a_pyramid_widens_level_by_level() {
    let root = "<dgm:alg type=\"pyra\"><dgm:param type=\"linDir\" val=\"fromB\"/></dgm:alg>\
         <dgm:forEach name=\"levels\" axis=\"ch\" ptType=\"node\">\
         <dgm:layoutNode name=\"level\"><dgm:alg type=\"tx\"/><dgm:shape type=\"trapezoid\"/>\
         <dgm:presOf axis=\"desOrSelf\" ptType=\"node\"/></dgm:layoutNode></dgm:forEach>";
    let four = data(&[("1", None), ("2", None), ("3", None), ("4", None)]);
    let shapes = draw(four, root, 400.0, 200.0);
    assert_places(
        &shapes,
        &[
            ("level", [150.0, 0.0, 100.0, 50.0]),
            ("level", [100.0, 50.0, 200.0, 50.0]),
            ("level", [50.0, 100.0, 300.0, 50.0]),
            ("level", [0.0, 150.0, 400.0, 50.0]),
        ],
    );
    assert!(shapes.iter().all(|s| s.geometry == "trapezoid"));
}

/// Two nodes a quarter of the width, a connector of the same width between.
fn joined(parameters: &str) -> Vec<Shape> {
    let connector = format!(
        "<dgm:layoutNode name=\"arrow\"><dgm:alg type=\"conn\">{parameters}</dgm:alg>\
         <dgm:shape type=\"conn\"/><dgm:presOf axis=\"self\"/></dgm:layoutNode>"
    );
    let root = format!(
        "<dgm:alg type=\"lin\"/><dgm:constrLst>{}\
         <dgm:constr type=\"h\" for=\"ch\" ptType=\"sibTrans\" refType=\"w\" refFor=\"ch\" refPtType=\"sibTrans\" fact=\"0.5\"/>\
         </dgm:constrLst>{}",
        sized(0.25, 1.0, 1.0),
        boxes_and("box", &connector)
    );
    draw(data(&[("1", None), ("2", None)]), &root, 400.0, 200.0)
}

#[test]
fn a_block_arrow_spans_the_middle_of_the_way_between_two_shapes() {
    // The shapes' near edges are 100 apart; 23.5 stays clear at each end.
    let shapes = joined("");
    assert_places(
        &shapes,
        &[
            ("box", [50.0, 50.0, 100.0, 100.0]),
            ("arrow", [173.5, 75.0, 53.0, 50.0]),
            ("box", [250.0, 50.0, 100.0, 100.0]),
        ],
    );
    assert_eq!(shapes[1].geometry, "rightArrow");
}

#[test]
fn a_line_connector_runs_from_edge_to_edge() {
    let shapes = joined("<dgm:param type=\"dim\" val=\"1D\"/>");
    assert_places(
        &shapes,
        &[
            ("box", [50.0, 50.0, 100.0, 100.0]),
            ("arrow", [150.0, 100.0, 100.0, 0.0]),
            ("box", [250.0, 50.0, 100.0, 100.0]),
        ],
    );
    assert_eq!(shapes[1].geometry, "custom");
}

#[test]
fn a_text_shape_takes_the_nodes_below_as_indented_lines() {
    let root = format!(
        "<dgm:alg type=\"lin\"/>\
         <dgm:constrLst><dgm:constr type=\"primFontSz\" for=\"ch\" ptType=\"node\" val=\"65\"/></dgm:constrLst>{}",
        boxes("box")
    );
    let shapes = draw(
        data(&[("Head", None), ("Under", Some(0))]),
        &root,
        400.0,
        200.0,
    );
    assert_eq!(shapes.len(), 1);
    assert_eq!(shapes[0].levels, ["0", "1"]);
    let sizes = &shapes[0].sizes;
    assert!(sizes.len() == 2 && sizes.iter().all(|&s| s > 5.0 && s <= 65.0));

    // One letter in 400 by 200 takes the largest size allowed.
    let shapes = draw(data(&[("A", None)]), &root, 400.0, 200.0);
    assert_eq!(shapes[0].sizes, [65.0]);
}

#[test]
fn constraint_order_and_font_equalising() {
    let part = |name: &str| {
        format!("<dgm:layoutNode name=\"{name}\"><dgm:shape type=\"rect\"/></dgm:layoutNode>")
    };
    // `b` takes half of `a`, set above it. `c` is set from `d` before `d`
    // has a width of its own, so it takes half the width that holds `d`.
    // The last limit holds `a` to a quarter.
    let root = format!(
        "<dgm:alg type=\"composite\"/><dgm:constrLst>\
         <dgm:constr type=\"w\" for=\"ch\" forName=\"a\" refType=\"w\" fact=\"0.5\"/>\
         <dgm:constr type=\"w\" for=\"ch\" forName=\"b\" refType=\"w\" refFor=\"ch\" refForName=\"a\" fact=\"0.5\"/>\
         <dgm:constr type=\"w\" for=\"ch\" forName=\"c\" refType=\"w\" refFor=\"ch\" refForName=\"d\" fact=\"0.5\"/>\
         <dgm:constr type=\"w\" for=\"ch\" forName=\"d\" refType=\"w\" fact=\"0.1\"/>\
         <dgm:constr type=\"w\" for=\"ch\" forName=\"a\" refType=\"w\" op=\"lte\" fact=\"0.25\"/>\
         </dgm:constrLst>{}{}{}{}",
        part("a"),
        part("b"),
        part("c"),
        part("d")
    );
    let shapes = draw(three(), &root, 400.0, 200.0);
    let widths: Vec<f64> = shapes.iter().map(|s| s.place[2]).collect();
    for (got, want) in widths.iter().zip([100.0, 100.0, 200.0, 40.0]) {
        assert!((got - want).abs() < CLOSE, "{widths:?}");
    }

    let row = |equal: &str| {
        format!(
            "<dgm:alg type=\"lin\"/><dgm:constrLst>\
             <dgm:constr type=\"primFontSz\" for=\"des\" forName=\"box\" val=\"65\" {equal}/>\
             </dgm:constrLst>{}",
            boxes("box")
        )
    };
    let words = || {
        data(&[
            ("A", None),
            ("Considerably longer words than the first box holds", None),
        ])
    };
    let apart = draw(words(), &row(""), 400.0, 200.0);
    assert!(apart[0].sizes[0] > apart[1].sizes[0]);
    let together = draw(words(), &row("op=\"equ\""), 400.0, 200.0);
    assert_eq!(together[0].sizes, together[1].sizes);
    assert_eq!(together[0].sizes[0], apart[1].sizes[0]);
}

#[test]
fn a_loop_that_calls_itself_twice_down_a_long_chain_is_refused() {
    // Each step down the chain doubles the turns and makes no node, so only a
    // count of the turns ends it before the chain does.
    let layout = parse(&format!(
        "<dgm:layoutDef xmlns:dgm=\"{DGM}\" uniqueId=\"test\"><dgm:layoutNode name=\"root\">\
         <dgm:forEach name=\"down\" axis=\"ch\" ptType=\"node\"><dgm:forEach ref=\"down\"/>\
         <dgm:forEach ref=\"down\"/></dgm:forEach></dgm:layoutNode></dgm:layoutDef>"
    ));
    let chain: Vec<(&str, Option<usize>)> =
        (0..60).map(|at: usize| ("x", at.checked_sub(1))).collect();
    let theme = theme();
    let fonts = FontSet::new(Vec::new(), Arc::new(FontList::default()));
    let measure = Measure {
        theme: &theme,
        fonts: &fonts,
    };
    let diagram = Diagram::read(data(&chain), &layout, None, None).unwrap();
    assert!(matches!(
        diagram.drawing(400.0, 200.0, &measure),
        Err(DiagramError::TooLarge(_))
    ));
}

#[test]
fn text_on_a_shape_turned_over_is_turned_back_upright() {
    let layout = parse(&format!(
        "<dgm:layoutDef xmlns:dgm=\"{DGM}\" uniqueId=\"test\"><dgm:layoutNode name=\"root\">\
         <dgm:alg type=\"pyra\"><dgm:param type=\"linDir\" val=\"fromT\"/></dgm:alg>\
         <dgm:forEach name=\"f\" axis=\"ch\" ptType=\"node\"><dgm:layoutNode name=\"level\">\
         <dgm:alg type=\"tx\"/><dgm:shape type=\"trapezoid\"/><dgm:presOf axis=\"self\"/>\
         </dgm:layoutNode></dgm:forEach></dgm:layoutNode></dgm:layoutDef>"
    ));
    let theme = theme();
    let fonts = FontSet::new(Vec::new(), Arc::new(FontList::default()));
    let measure = Measure {
        theme: &theme,
        fonts: &fonts,
    };
    let bytes = Diagram::read(three(), &layout, None, None)
        .unwrap()
        .drawing(300.0, 300.0, &measure)
        .unwrap();
    let text = String::from_utf8(bytes).unwrap();
    // The shape is turned half round, and its text half round from it.
    assert!(text.contains("<a:xfrm rot=\"10800000\">"), "{text}");
    assert!(text.contains("<dsp:txXfrm rot=\"10800000\">"), "{text}");
}
