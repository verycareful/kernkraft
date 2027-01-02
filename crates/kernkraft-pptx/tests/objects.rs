// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Objects moved, grouped, ordered and taken away, and connectors following.
//! Places are in points and worked out by hand.

#![allow(clippy::unwrap_used)]

mod common;

use common::{shape, xfrm, Builder, Slide, RED};
use kernkraft_drawing::LinearRgba;
use kernkraft_pptx::{
    Cells, Changed, ColourChoice, Depth, Edge, EditSession, Emphasis, End, Join, List, MergeKind,
    NewEffects, NewFill, NewGeometry, NewLine, ObjectOp, Op, Paint, PictureChange, Shadow,
    ShapeKind, Sides, SlideId, SlideOp, State, StyleOptions, TableOp, TargetPart, TextAnchor,
    TextBoxChange, TextDirection, TextFit, TextPosition, TextRange, TextTarget, Tint, Tone,
};
use kernkraft_scene::Rgba;

const SLIDE: SlideId = SlideId(256);

fn boxed(id: u32, x: i64, y: i64, cx: i64, cy: i64, fill: &str) -> String {
    format!(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"Shape {id}\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr>\
         <p:spPr>{}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom>{fill}</p:spPr></p:sp>",
        xfrm(x, y, cx, cy)
    )
}

/// A group whose box is `outer` and whose children's space is `inner`.
fn group(id: u32, turn: &str, outer: [i64; 4], inner: [i64; 4], children: &str) -> String {
    let e = |v: i64| v * 12700;
    format!(
        "<p:grpSp><p:nvGrpSpPr><p:cNvPr id=\"{id}\" name=\"Group\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>\
         <p:grpSpPr><a:xfrm{turn}><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/>\
         <a:chOff x=\"{}\" y=\"{}\"/><a:chExt cx=\"{}\" cy=\"{}\"/></a:xfrm>{RED}</p:grpSpPr>{children}</p:grpSp>",
        e(outer[0]), e(outer[1]), e(outer[2]), e(outer[3]),
        e(inner[0]), e(inner[1]), e(inner[2]), e(inner[3]),
    )
}

fn session(shapes: &str) -> EditSession {
    EditSession::new(Builder::new(vec![Slide::with(shapes)]).open())
}

fn apply(edit: &mut EditSession, op: ObjectOp) -> Changed {
    edit.apply(Op::Object { slide: SLIDE, op }).unwrap()
}

/// The list of table styles, which an inserted table writes to; its tests are
/// in `table_style.rs`.
const STYLES: &str = "/ppt/tableStyles.xml";

fn xml(edit: &EditSession) -> String {
    edit.changed_parts()
        .filter(|(name, _)| name.as_str() != STYLES)
        .map(|(_, bytes)| String::from_utf8(bytes).unwrap())
        .collect()
}

/// The part of the slide from the element that names `id`.
fn from(slide: &str, id: u32) -> &str {
    let at = slide.find(&format!("cNvPr id=\"{id}\"")).unwrap();
    &slide[at..]
}

fn number(text: &str, element: &str, name: &str) -> i64 {
    let element = &text[text.find(element).unwrap()..];
    let value = &element[element.find(&format!(" {name}=\"")).unwrap() + name.len() + 3..];
    value[..value.find('"').unwrap()].parse().unwrap()
}

/// The box of object `id`, in points.
fn place(edit: &EditSession, id: u32) -> [i64; 4] {
    let slide = xml(edit);
    let at = from(&slide, id);
    [
        number(at, "<a:off", "x") / 12700,
        number(at, "<a:off", "y") / 12700,
        number(at, "<a:ext", "cx") / 12700,
        number(at, "<a:ext", "cy") / 12700,
    ]
}

/// The ids of the objects in the order they are drawn.
fn order(edit: &EditSession) -> Vec<u32> {
    xml(edit)
        .split("cNvPr id=\"")
        .skip(2)
        .map(|rest| rest[..rest.find('"').unwrap()].parse().unwrap())
        .collect()
}

#[test]
fn ungroup_keeps_every_corner_in_place() {
    // Scaled two to one across and turned a quarter: the child stands at
    // (120, 120, 60, 40) before the turn, its middle (150, 140) a step of
    // (-50, -10) from the group's, which a quarter turn makes (10, -50).
    let children = boxed(3, 10, 20, 30, 40, "<a:grpFill/>");
    let mut edit = session(&group(
        2,
        " rot=\"5400000\"",
        [100, 100, 200, 100],
        [0, 0, 100, 100],
        &children,
    ));
    let changed = apply(&mut edit, ObjectOp::Ungroup { shape: 2 });
    assert_eq!(changed.shapes, [3]);
    assert_eq!(place(&edit, 3), [180, 80, 60, 40]);
    let slide = xml(&edit);
    assert!(from(&slide, 3).contains("rot=\"5400000\""));
    assert!(!slide.contains("grpSp>"), "{slide}");
    // The group's fill goes with a child that was filled by it.
    assert!(from(&slide, 3).contains("FF0000"));
    assert!(!from(&slide, 3).contains("grpFill"));
}

#[test]
fn objects_are_grouped_where_they_stand() {
    let shapes =
        boxed(2, 10, 10, 20, 20, "") + &boxed(3, 50, 40, 20, 20, "") + &boxed(4, 0, 0, 5, 5, "");
    let mut edit = session(&shapes);
    let id = apply(&mut edit, ObjectOp::Group { shapes: vec![2, 3] }).shapes[0];
    assert_eq!(id, 5);
    assert_eq!(order(&edit), [5, 2, 3, 4]);
    assert_eq!(place(&edit, 5), [10, 10, 60, 50]);
    assert_eq!(number(from(&xml(&edit), 5), "<a:chOff", "x"), 127_000);
    // Twice as wide: the children keep their numbers and are drawn wider.
    let to = kernkraft_scene::Rect {
        x: 10.0,
        y: 10.0,
        width: 120.0,
        height: 50.0,
    };
    apply(&mut edit, ObjectOp::Resize { shape: id, to });
    assert_eq!(place(&edit, 3), [50, 40, 20, 20]);
    apply(&mut edit, ObjectOp::Ungroup { shape: id });
    assert_eq!(place(&edit, 2), [10, 10, 40, 20]);
    assert_eq!(place(&edit, 3), [90, 40, 40, 20]);
}

#[test]
fn a_child_is_moved_by_slide_points() {
    let children = boxed(3, 10, 10, 10, 10, "");
    let mut edit = session(&group(2, "", [0, 0, 200, 200], [0, 0, 100, 100], &children));
    let changed = apply(
        &mut edit,
        ObjectOp::Move {
            shapes: vec![3],
            by: (20.0, 6.0),
        },
    );
    assert_eq!(place(&edit, 3), [20, 13, 10, 10]);
    assert_eq!(changed.layers.len(), 1);
}

#[test]
fn objects_line_up_and_spread_out() {
    let shapes = boxed(2, 10, 10, 20, 20, "")
        + &boxed(3, 100, 40, 40, 20, "")
        + &boxed(4, 50, 90, 10, 20, "");
    let mut edit = session(&shapes);
    let all = vec![2, 3, 4];
    apply(
        &mut edit,
        ObjectOp::Distribute {
            shapes: all.clone(),
            across: true,
            to_slide: false,
        },
    );
    // From 10 to 140, 70 filled: two gaps of 30.
    assert_eq!(place(&edit, 4), [60, 90, 10, 20]);
    assert_eq!(place(&edit, 3), [100, 40, 40, 20]);
    apply(
        &mut edit,
        ObjectOp::Align {
            shapes: all,
            edge: Edge::Right,
            to_slide: false,
        },
    );
    assert_eq!([place(&edit, 2)[0], place(&edit, 4)[0]], [120, 130]);
    // One object alone is lined up with the slide, 720 by 540 points.
    apply(
        &mut edit,
        ObjectOp::Align {
            shapes: vec![2],
            edge: Edge::Bottom,
            to_slide: false,
        },
    );
    let height = edit.deck().size().1 as i64;
    assert_eq!(place(&edit, 2)[1], height - 20);
}

#[test]
fn drawing_order_changes() {
    let shapes = (2..6)
        .map(|id| boxed(id, 0, 0, 10, 10, ""))
        .collect::<String>();
    let mut edit = session(&shapes);
    for (ids, to, expected) in [
        (vec![2], Depth::Front, [3, 4, 5, 2]),
        (vec![5], Depth::Back, [5, 3, 4, 2]),
        (vec![3], Depth::Forward, [5, 4, 3, 2]),
        (vec![2], Depth::Backward, [5, 4, 2, 3]),
    ] {
        apply(&mut edit, ObjectOp::Order { shapes: ids, to });
        assert_eq!(order(&edit), expected, "{to:?}");
    }
}

fn connector(id: u32, start: (u32, u32), end: (u32, u32)) -> String {
    format!(
        "<p:cxnSp><p:nvCxnSpPr><p:cNvPr id=\"{id}\" name=\"Line\"/><p:cNvCxnSpPr>\
         <a:stCxn id=\"{}\" idx=\"{}\"/><a:endCxn id=\"{}\" idx=\"{}\"/></p:cNvCxnSpPr><p:nvPr/></p:nvCxnSpPr>\
         <p:spPr>{}<a:prstGeom prst=\"straightConnector1\"><a:avLst/></a:prstGeom></p:spPr></p:cxnSp>",
        start.0, start.1, end.0, end.1,
        xfrm(20, 10, 80, 0),
    )
}

#[test]
fn a_connector_follows_both_ends() {
    // A rectangle's sites are its top, left, bottom and right middles.
    let shapes =
        boxed(2, 0, 0, 20, 20, "") + &boxed(3, 100, 0, 20, 20, "") + &connector(4, (2, 3), (3, 1));
    let mut edit = session(&shapes);
    apply(
        &mut edit,
        ObjectOp::Move {
            shapes: vec![3],
            by: (0.0, 50.0),
        },
    );
    assert_eq!(place(&edit, 4), [20, 10, 80, 50]);
    apply(
        &mut edit,
        ObjectOp::Move {
            shapes: vec![2],
            by: (200.0, 0.0),
        },
    );
    // From (220, 10) back to (100, 60).
    assert_eq!(place(&edit, 4), [100, 10, 120, 50]);
    assert!(from(&xml(&edit), 4).contains("flipH=\"1\""));
}

#[test]
fn what_names_a_deleted_object_goes_with_it() {
    let shapes =
        boxed(2, 0, 0, 20, 20, "") + &boxed(3, 100, 0, 20, 20, "") + &connector(4, (2, 3), (3, 1));
    let mut edit = session(&shapes);
    let changed = apply(&mut edit, ObjectOp::Delete { shapes: vec![3] });
    assert_eq!(order(&edit), [2, 4]);
    assert!(xml(&edit).contains("stCxn"));
    assert!(!xml(&edit).contains("endCxn"));
    assert_eq!(changed.layers.len(), 2);
}

#[test]
fn a_shape_is_renamed_turned_flipped_and_reshaped() {
    let mut edit = session(&boxed(2, 10, 10, 40, 20, ""));
    for op in [
        ObjectOp::Rename {
            shape: 2,
            name: "Arrow".to_owned(),
        },
        ObjectOp::SetAlt {
            shape: 2,
            title: String::new(),
            description: "An arrow".to_owned(),
        },
        ObjectOp::Rotate {
            shapes: vec![2],
            by: -90.0,
        },
        ObjectOp::Flip {
            shapes: vec![2],
            horizontal: false,
        },
        ObjectOp::SetGeometry {
            shape: 2,
            geometry: NewGeometry::Preset("rightArrow".to_owned()),
        },
        ObjectOp::SetAdjust {
            shape: 2,
            guide: "adj1".to_owned(),
            value: 25000,
        },
    ] {
        apply(&mut edit, op);
    }
    let slide = xml(&edit);
    for expected in [
        "name=\"Arrow\"",
        "descr=\"An arrow\"",
        "rot=\"16200000\"",
        "flipV=\"1\"",
        "prst=\"rightArrow\"",
        "name=\"adj1\" fmla=\"val 25000\"",
    ] {
        assert!(slide.contains(expected), "{expected} in {slide}");
    }
    let unknown = ObjectOp::SetGeometry {
        shape: 2,
        geometry: NewGeometry::Preset("nothing".to_owned()),
    };
    assert!(edit
        .apply(Op::Object {
            slide: SLIDE,
            op: unknown
        })
        .is_err());
}

#[test]
fn a_point_of_a_custom_outline_is_moved() {
    use kernkraft_scene::{Path, Segment};
    let mut edit = session(&boxed(2, 10, 10, 40, 20, ""));
    let path = Path {
        segments: vec![
            Segment::MoveTo((0.0, 0.0)),
            Segment::LineTo((40.0, 20.0)),
            Segment::Close,
        ],
    };
    apply(
        &mut edit,
        ObjectOp::SetGeometry {
            shape: 2,
            geometry: NewGeometry::Custom(path),
        },
    );
    apply(
        &mut edit,
        ObjectOp::MovePoint {
            shape: 2,
            path: 0,
            command: 1,
            point: 0,
            to: (10.0, 5.0),
        },
    );
    let slide = xml(&edit);
    assert!(
        slide.contains("<a:lnTo><a:pt x=\"127000\" y=\"63500\"/>"),
        "{slide}"
    );
}

/// Random changes to objects, all undone, give the slide's first bytes.
#[test]
fn random_object_changes_undone_give_the_first_model() {
    let shapes = (2..6)
        .map(|id| boxed(id, i64::from(id) * 30, 20, 20, 10, ""))
        .collect::<String>();
    let mut edit = session(&shapes);
    let mut state = 0x9E37_79B9_7F4A_7C15_u64;
    let mut below = |n: u64| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state % n
    };
    for _ in 0..600 {
        let id = 2 + below(14) as u32;
        let other = 2 + below(14) as u32;
        let at = rect(below(200) as f64, below(200) as f64, 30.0, 20.0);
        if below(20) == 0 {
            if let Ok(clip) = edit.copy(SLIDE, &[id]) {
                apply(
                    &mut edit,
                    ObjectOp::Paste {
                        data: clip.into(),
                        by: None,
                    },
                );
            }
            continue;
        }
        let op = match below(16) {
            13 => ObjectOp::InsertTable {
                rows: 2,
                columns: 2,
                at,
            },
            14 | 15 => ObjectOp::Table {
                shape: id,
                op: match below(5) {
                    0 => TableOp::MergeCells(region(0, 0, 2, 2)),
                    1 => TableOp::SplitCell {
                        row: below(2) as usize,
                        column: below(2) as usize,
                        rows: 2,
                        columns: 2,
                    },
                    2 => TableOp::InsertColumns { at: 1, count: 1 },
                    3 => TableOp::DeleteRows { at: 0, count: 1 },
                    _ => TableOp::Paste {
                        row: 0,
                        column: 0,
                        text: "x\ty".to_owned(),
                    },
                },
            },
            11 => ObjectOp::SetFill {
                shapes: vec![id],
                fill: NewFill::Solid {
                    colour: ColourChoice::Rgb(below(100) as u32),
                    transparency: 0.0,
                },
            },
            12 => ObjectOp::SetEffects {
                shapes: vec![id],
                effects: NewEffects::default(),
            },
            9 => ObjectOp::InsertShape {
                geometry: NewGeometry::Preset("rect".to_owned()),
                at,
            },
            10 => ObjectOp::Merge {
                shapes: vec![id, other],
                how: MergeKind::Union,
            },
            0 => ObjectOp::Move {
                shapes: vec![id],
                by: (below(9) as f64 - 4.0, 2.0),
            },
            1 => ObjectOp::Rotate {
                shapes: vec![id],
                by: below(360) as f64,
            },
            2 => ObjectOp::Flip {
                shapes: vec![id],
                horizontal: below(2) == 0,
            },
            3 => ObjectOp::Order {
                shapes: vec![id],
                to: [Depth::Front, Depth::Back, Depth::Forward, Depth::Backward][below(4) as usize],
            },
            4 => ObjectOp::Group {
                shapes: vec![id, other],
            },
            5 => ObjectOp::Ungroup { shape: id },
            6 if below(8) == 0 => ObjectOp::Delete { shapes: vec![id] },
            7 => {
                edit.undo();
                continue;
            }
            8 => {
                edit.redo();
                continue;
            }
            _ => ObjectOp::Align {
                shapes: vec![id],
                edge: Edge::Left,
                to_slide: true,
            },
        };
        // Objects that are not there, or cannot be grouped, are refused.
        let _ = edit.apply(Op::Object { slide: SLIDE, op });
    }
    assert!(edit.is_modified());
    while edit.undo().is_some() {}
    let first = Builder::new(vec![Slide::with(&shapes)]).bytes();
    let package =
        kernkraft_opc::Package::from_bytes(first, &kernkraft_opc::Limits::default()).unwrap();
    // A style list an undone table made is left unnamed, and a save drops it.
    for (name, bytes) in edit.changed_parts().filter(|(n, _)| n.as_str() != STYLES) {
        assert_eq!(bytes, package.part(name).unwrap().as_ref());
    }
}

fn rect(x: f64, y: f64, width: f64, height: f64) -> kernkraft_scene::Rect {
    kernkraft_scene::Rect {
        x,
        y,
        width,
        height,
    }
}

/// A picture of one colour, as the bytes of a PNG.
fn png() -> std::sync::Arc<[u8]> {
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(4, 2, image::Rgba([255, 0, 0, 255]))
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    bytes.into_inner().into()
}

#[test]
fn an_inserted_object_has_ids_unused_in_the_slide() {
    let children = boxed(9, 0, 0, 10, 10, "");
    let shapes =
        boxed(7, 0, 0, 10, 10, "") + &group(8, "", [0, 0, 10, 10], [0, 0, 10, 10], &children);
    let mut edit = session(&shapes);
    let at = rect(100.0, 100.0, 80.0, 40.0);
    let mut ids = Vec::new();
    for op in [
        ObjectOp::InsertShape {
            geometry: NewGeometry::Preset("ellipse".to_owned()),
            at,
        },
        ObjectOp::InsertTextBox { at },
        ObjectOp::InsertTable {
            rows: 2,
            columns: 3,
            at,
        },
        ObjectOp::InsertConnector {
            preset: "straightConnector1".to_owned(),
            from: End::At(0.0, 0.0),
            to: End::At(10.0, 10.0),
        },
        ObjectOp::InsertPicture { data: png(), at },
    ] {
        ids.extend(apply(&mut edit, op).shapes);
    }
    assert_eq!(ids, [10, 11, 12, 13, 14]);
    let slide = xml(&edit);
    assert_eq!(slide.matches("<a:gridCol ").count(), 3);
    assert_eq!(slide.matches("<a:tr ").count(), 2);
    assert_eq!(number(from(&slide, 12), "<a:gridCol", "w"), 338_667);
    for id in ids {
        assert_eq!(slide.matches(&format!("cNvPr id=\"{id}\"")).count(), 1);
    }
    // The slide still draws: the background and every object on it.
    let drawn = edit.deck_mut().layers(SLIDE).unwrap();
    assert_eq!(drawn.layers.len(), 8);
}

#[test]
fn a_new_connector_is_joined_at_its_sites() {
    let shapes = boxed(2, 0, 0, 20, 20, "") + &boxed(3, 100, 0, 20, 20, "");
    let mut edit = session(&shapes);
    let id = apply(
        &mut edit,
        ObjectOp::InsertConnector {
            preset: "straightConnector1".to_owned(),
            from: End::Site { shape: 2, site: 3 },
            to: End::Site { shape: 3, site: 1 },
        },
    )
    .shapes[0];
    assert_eq!(place(&edit, id), [20, 10, 80, 0]);
    assert!(from(&xml(&edit), id).contains("<a:stCxn id=\"2\" idx=\"3\""));
}

#[test]
fn pasting_the_same_picture_twice_stores_it_once() {
    let mut edit = session("");
    let at = rect(0.0, 0.0, 40.0, 20.0);
    for _ in 0..2 {
        apply(&mut edit, ObjectOp::InsertPicture { data: png(), at });
    }
    let slide = xml(&edit);
    let embeds: Vec<&str> = slide
        .split("r:embed=\"")
        .skip(1)
        .map(|rest| &rest[..rest.find('"').unwrap()])
        .collect();
    assert_eq!(embeds.len(), 2);
    assert_eq!(embeds[0], embeds[1]);
    // The same relationship means the same part.
    assert_eq!(edit.deck().media_parts(), 1);
}

/// Two squares of 20 points that share a quarter.
fn overlapping() -> EditSession {
    session(&(boxed(2, 0, 0, 20, 20, RED) + &boxed(3, 10, 10, 20, 20, "")))
}

#[test]
fn shapes_are_merged() {
    for (how, expected) in [
        (MergeKind::Union, vec![[0, 0, 30, 30]]),
        (MergeKind::Combine, vec![[0, 0, 30, 30]]),
        (MergeKind::Intersect, vec![[10, 10, 10, 10]]),
        (MergeKind::Subtract, vec![[0, 0, 20, 20]]),
        (
            MergeKind::Fragment,
            vec![[0, 0, 20, 20], [10, 10, 10, 10], [10, 10, 20, 20]],
        ),
    ] {
        let mut edit = overlapping();
        let ids = apply(
            &mut edit,
            ObjectOp::Merge {
                shapes: vec![2, 3],
                how,
            },
        )
        .shapes;
        assert_eq!(order(&edit), ids, "{how:?}");
        let mut places: Vec<_> = ids.iter().map(|&id| place(&edit, id)).collect();
        places.sort_unstable();
        assert_eq!(places, expected, "{how:?}");
        let slide = xml(&edit);
        assert_eq!(slide.matches("<a:custGeom>").count(), ids.len(), "{how:?}");
        // The first shape's fill stays.
        assert_eq!(slide.matches("FF0000").count(), ids.len(), "{how:?}");
    }
}

fn theme(name: &str) -> ColourChoice {
    ColourChoice::Theme(name.to_owned())
}

#[test]
fn fills_lines_and_effects_are_written_in_their_places() {
    let children = boxed(3, 0, 0, 10, 10, "");
    let mut edit = session(&group(2, "", [0, 0, 10, 10], [0, 0, 10, 10], &children));
    let fill = |fill| ObjectOp::SetFill {
        shapes: vec![2],
        fill,
    };
    // A group's fill goes to what it holds.
    apply(
        &mut edit,
        fill(NewFill::Solid {
            colour: theme("accent2"),
            transparency: 0.25,
        }),
    );
    apply(
        &mut edit,
        ObjectOp::SetLine {
            shapes: vec![3],
            line: NewLine {
                fill: Some(NewFill::Solid {
                    colour: ColourChoice::Rgb(0x00FF00),
                    transparency: 0.0,
                }),
                width: Some(3.0),
                dash: Some("dash".to_owned()),
                start: None,
                end: Some("triangle".to_owned()),
            },
        },
    );
    apply(
        &mut edit,
        ObjectOp::SetEffects {
            shapes: vec![3],
            effects: NewEffects {
                shadow: Some(Shadow {
                    colour: ColourChoice::Rgb(0),
                    transparency: 0.5,
                    blur: 4.0,
                    distance: 3.0,
                    direction: 45.0,
                }),
                ..NewEffects::default()
            },
        },
    );
    let slide = xml(&edit);
    let expected = "</a:prstGeom><a:solidFill><a:schemeClr val=\"accent2\"><a:alpha val=\"75000\"/></a:schemeClr></a:solidFill>\
        <a:ln w=\"38100\"><a:solidFill><a:srgbClr val=\"00FF00\"/></a:solidFill><a:prstDash val=\"dash\"/>\
        <a:tailEnd type=\"triangle\"/></a:ln><a:effectLst><a:outerShdw blurRad=\"50800\" dist=\"38100\" dir=\"2700000\" \
        algn=\"ctr\" rotWithShape=\"0\"><a:srgbClr val=\"000000\"><a:alpha val=\"50000\"/></a:srgbClr></a:outerShdw></a:effectLst></p:spPr>";
    assert!(slide.contains(expected), "{slide}");
    apply(
        &mut edit,
        fill(NewFill::Gradient {
            stops: vec![(0.0, theme("accent1")), (1.0, theme("accent2"))],
            angle: 90.0,
        }),
    );
    let slide = xml(&edit);
    assert!(slide.contains("<a:gs pos=\"100000\">"));
    assert!(slide.contains("<a:lin ang=\"5400000\" scaled=\"1\"/>"));
    assert!(!slide.contains("75000"));
    apply(&mut edit, fill(NewFill::None));
    assert!(xml(&edit).contains("</a:prstGeom><a:noFill/><a:ln"));
    apply(&mut edit, fill(NewFill::Inherited));
    assert!(xml(&edit).contains("</a:prstGeom><a:ln"));
}

/// A session with one picture of 400 by 200 dots, 72 by 36 points on the slide.
fn pictured() -> (EditSession, u32) {
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_fn(400, 200, |x, y| image::Rgba([x as u8, y as u8, 0, 255]))
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    let mut edit = session("");
    let id = apply(
        &mut edit,
        ObjectOp::InsertPicture {
            data: bytes.into_inner().into(),
            at: rect(0.0, 0.0, 72.0, 36.0),
        },
    )
    .shapes[0];
    (edit, id)
}

#[test]
fn a_picture_is_cropped_and_recoloured() {
    let (mut edit, id) = pictured();
    let picture = |change| ObjectOp::SetPicture { shape: id, change };
    let crop = |left| PictureChange::Crop {
        left,
        top: 0.0,
        right: 0.0,
        bottom: 0.0,
    };
    apply(&mut edit, picture(crop(0.25)));
    assert_eq!(place(&edit, id), [18, 0, 54, 36]);
    assert!(xml(&edit).contains("<a:srcRect l=\"25000\"/>"));
    apply(&mut edit, picture(crop(0.5)));
    assert_eq!(place(&edit, id), [36, 0, 36, 36]);
    apply(
        &mut edit,
        picture(PictureChange::Light {
            brightness: 0.2,
            contrast: -0.1,
        }),
    );
    apply(&mut edit, picture(PictureChange::Transparency(0.5)));
    apply(
        &mut edit,
        picture(PictureChange::Recolour(Some(Tone::Grayscale))),
    );
    let slide = xml(&edit);
    for expected in [
        "<a:lum bright=\"20000\" contrast=\"-10000\"/>",
        "<a:alphaModFix amt=\"50000\"/>",
        "<a:grayscl/>",
    ] {
        assert!(slide.contains(expected), "{expected} in {slide}");
    }
    apply(&mut edit, picture(PictureChange::Recolour(None)));
    assert!(!xml(&edit).contains("grayscl"));
}

#[test]
fn compressing_keeps_what_is_shown_at_the_resolution_asked() {
    let (mut edit, id) = pictured();
    apply(
        &mut edit,
        ObjectOp::SetPicture {
            shape: id,
            change: PictureChange::Crop {
                left: 0.5,
                top: 0.0,
                right: 0.0,
                bottom: 0.0,
            },
        },
    );
    apply(
        &mut edit,
        ObjectOp::CompressPictures {
            shapes: Vec::new(),
            dpi: 96,
        },
    );
    // Half an inch by half an inch at 96 dots.
    let data = edit.picture_data(SLIDE, id).unwrap();
    let small = image::load_from_memory(&data).unwrap();
    assert_eq!((small.width(), small.height()), (48, 48));
    assert!(!xml(&edit).contains("srcRect"));
    edit.undo().unwrap();
    let data = edit.picture_data(SLIDE, id).unwrap();
    assert_eq!(image::load_from_memory(&data).unwrap().width(), 400);
}

/// A session with one empty 3 by 3 table, 90 by 60 points, at (10, 10).
fn tabled() -> (EditSession, u32) {
    let mut edit = session("");
    let id = apply(
        &mut edit,
        ObjectOp::InsertTable {
            rows: 3,
            columns: 3,
            at: rect(10.0, 10.0, 90.0, 60.0),
        },
    )
    .shapes[0];
    (edit, id)
}

fn table(edit: &mut EditSession, shape: u32, op: TableOp) {
    apply(edit, ObjectOp::Table { shape, op });
}

fn region(row: usize, column: usize, rows: usize, columns: usize) -> Cells {
    Cells {
        row,
        column,
        rows,
        columns,
    }
}

/// The opening tag of each cell, row by row.
fn cells(edit: &EditSession) -> Vec<String> {
    xml(edit)
        .split("<a:tc")
        .skip(1)
        .filter(|rest| rest.starts_with([' ', '>']) && !rest.starts_with(" Pr"))
        .map(|rest| rest[..rest.find('>').unwrap()].trim().to_owned())
        .collect()
}

#[test]
fn merging_then_splitting_restores_the_grid() {
    let (mut edit, id) = tabled();
    let before = xml(&edit);
    table(&mut edit, id, TableOp::MergeCells(region(0, 0, 2, 2)));
    assert_eq!(
        cells(&edit)[..5],
        [
            "gridSpan=\"2\" rowSpan=\"2\"",
            "hMerge=\"1\" rowSpan=\"2\"",
            "",
            "gridSpan=\"2\" vMerge=\"1\"",
            "hMerge=\"1\" vMerge=\"1\"",
        ]
    );
    table(
        &mut edit,
        id,
        TableOp::SplitCell {
            row: 1,
            column: 1,
            rows: 1,
            columns: 1,
        },
    );
    assert_eq!(xml(&edit), before);
}

#[test]
fn rows_and_columns_come_and_go_across_a_merge() {
    let (mut edit, id) = tabled();
    table(&mut edit, id, TableOp::MergeCells(region(0, 0, 2, 2)));
    table(&mut edit, id, TableOp::InsertColumns { at: 1, count: 1 });
    assert_eq!(place(&edit, id), [10, 10, 120, 60]);
    assert_eq!(cells(&edit)[0], "gridSpan=\"3\" rowSpan=\"2\"");
    assert_eq!(cells(&edit).len(), 12);
    table(&mut edit, id, TableOp::InsertRows { at: 3, count: 2 });
    assert_eq!(place(&edit, id), [10, 10, 120, 100]);
    assert_eq!(cells(&edit).len(), 20);
    table(&mut edit, id, TableOp::DeleteColumns { at: 0, count: 2 });
    assert_eq!(cells(&edit)[0], "rowSpan=\"2\"");
    table(&mut edit, id, TableOp::DeleteRows { at: 1, count: 4 });
    assert_eq!(cells(&edit), ["", ""]);
    assert_eq!(place(&edit, id), [10, 10, 60, 20]);
    let all = ObjectOp::Table {
        shape: id,
        op: TableOp::DeleteRows { at: 0, count: 1 },
    };
    assert!(edit
        .apply(Op::Object {
            slide: SLIDE,
            op: all
        })
        .is_err());
}

#[test]
fn one_cell_is_split_in_two() {
    let (mut edit, id) = tabled();
    table(
        &mut edit,
        id,
        TableOp::SplitCell {
            row: 0,
            column: 0,
            rows: 1,
            columns: 2,
        },
    );
    let now = cells(&edit);
    assert_eq!(now.len(), 12);
    assert_eq!(now[..2], ["", ""]);
    assert_eq!(now[4..6], ["gridSpan=\"2\"", "hMerge=\"1\""]);
    // The column's width is shared, so the table keeps its own.
    assert_eq!(place(&edit, id), [10, 10, 90, 60]);
}

#[test]
fn a_table_takes_borders_fills_a_style_and_sizes() {
    let (mut edit, id) = tabled();
    let line = NewLine {
        width: Some(2.0),
        ..NewLine::default()
    };
    table(
        &mut edit,
        id,
        TableOp::SetBorders {
            cells: region(0, 0, 1, 1),
            sides: Sides {
                right: true,
                ..Sides::default()
            },
            line,
        },
    );
    // The edge is the neighbour's too.
    assert_eq!(xml(&edit).matches("<a:lnR w=\"25400\"").count(), 1);
    assert_eq!(xml(&edit).matches("<a:lnL w=\"25400\"").count(), 1);
    table(
        &mut edit,
        id,
        TableOp::SetCellFill {
            cells: region(2, 0, 1, 3),
            fill: NewFill::None,
        },
    );
    assert_eq!(
        xml(&edit).matches("<a:tcPr><a:noFill/></a:tcPr>").count(),
        3
    );
    table(
        &mut edit,
        id,
        TableOp::SetStyle {
            id: Some("{5940675A-B579-460E-94D1-54222C63F5DA}".to_owned()),
            options: StyleOptions {
                first_column: true,
                ..StyleOptions::default()
            },
        },
    );
    let slide = xml(&edit);
    assert!(slide.contains("<a:tableStyleId>{5940675A"), "{slide}");
    assert!(slide.contains("firstCol=\"1\""));
    assert!(!slide.contains("firstRow"));
    table(
        &mut edit,
        id,
        TableOp::ResizeRow {
            row: 0,
            height: 50.0,
        },
    );
    table(
        &mut edit,
        id,
        TableOp::ResizeColumn {
            column: 2,
            width: 60.0,
        },
    );
    assert_eq!(place(&edit, id), [10, 10, 120, 90]);
}

#[test]
fn cells_are_pasted_from_a_spreadsheet() {
    let (mut edit, id) = tabled();
    table(
        &mut edit,
        id,
        TableOp::Paste {
            row: 2,
            column: 2,
            text: "a\t\"b <1>\nc\"\r\nd\te\r\n".to_owned(),
        },
    );
    // Two more cells across and one row more than there were.
    assert_eq!(cells(&edit).len(), 16);
    let texts: Vec<String> = [(2, 2), (2, 3), (3, 2), (3, 3)]
        .into_iter()
        .map(|cell| {
            edit.paragraphs(TextTarget {
                slide: SLIDE,
                shape: id,
                cell: Some(cell),
            })
            .unwrap()
            .join("|")
        })
        .collect();
    assert_eq!(texts, ["a", "b <1>|c", "d", "e"]);
}

#[test]
fn guides_are_the_edges_and_middles_of_the_rest_and_the_slide() {
    let shapes = boxed(2, 10, 40, 20, 8, "") + &boxed(3, 100, 100, 30, 30, "");
    let edit = session(&shapes);
    let guides = edit.guides(SLIDE, &[3]).unwrap();
    let lines = |vertical| {
        guides
            .iter()
            .filter(|g| g.vertical == vertical)
            .map(|g| g.at.round() as i64)
            .collect::<Vec<_>>()
    };
    let (width, height) = edit.deck().size();
    let (width, height) = (width as i64, height as i64);
    assert_eq!(lines(true), [0, 10, 20, 30, width / 2, width]);
    assert_eq!(lines(false), [0, 40, 44, 48, height / 2, height]);
}

#[test]
fn objects_are_copied_with_their_joins() {
    let shapes =
        boxed(2, 0, 0, 20, 20, "") + &boxed(3, 100, 0, 20, 20, "") + &connector(4, (2, 3), (3, 1));
    let mut edit = session(&shapes);
    let clip = edit.copy(SLIDE, &[2, 4, 3]).unwrap();
    let made = apply(
        &mut edit,
        ObjectOp::Paste {
            data: clip.into(),
            by: None,
        },
    )
    .shapes;
    assert_eq!(made, [5, 6, 7]);
    // Beside the ones they were copied from.
    assert_eq!(place(&edit, 5), [18, 18, 20, 20]);
    assert_eq!(place(&edit, 6), [118, 18, 20, 20]);
    let slide = xml(&edit);
    assert!(from(&slide, 7).contains("<a:stCxn id=\"5\""), "{slide}");
    assert!(from(&slide, 7).contains("<a:endCxn id=\"6\""));
}

#[test]
fn a_child_of_a_group_is_pasted_where_it_stood() {
    let children = boxed(3, 10, 10, 10, 10, "");
    let shapes = group(2, "", [0, 0, 200, 200], [0, 0, 100, 100], &children);
    let mut edit = session(&shapes);
    let clip = edit.copy(SLIDE, &[3]).unwrap();
    let mut other = session("");
    let id = apply(
        &mut other,
        ObjectOp::Paste {
            data: clip.into(),
            by: None,
        },
    )
    .shapes[0];
    assert_eq!(place(&other, id), [20, 20, 20, 20]);
}

/// A deck whose slide has a chart with a workbook, and a box that links to the
/// web and to the slide itself.
fn charted() -> EditSession {
    let chart = "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"2\" name=\"Chart\"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr>\
        <p:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"127000\" cy=\"127000\"/></p:xfrm><a:graphic>\
        <a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/chart\">\
        <c:chart xmlns:c=\"http://schemas.openxmlformats.org/drawingml/2006/chart\" r:id=\"rId7\"/></a:graphicData></a:graphic></p:graphicFrame>";
    let linked = "<p:sp><p:nvSpPr><p:cNvPr id=\"3\" name=\"Links\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr/>\
        <p:txBody><a:bodyPr/><a:p><a:r><a:rPr><a:hlinkClick r:id=\"rId8\"/></a:rPr><a:t>web</a:t></a:r>\
        <a:r><a:rPr><a:hlinkClick r:id=\"rId9\" action=\"ppaction://hlinksldjump\"/></a:rPr><a:t>here</a:t></a:r></a:p></p:txBody></p:sp>";
    let mut slide = Slide::with(&format!("{chart}{linked}"));
    slide.rels = vec![
        ("rId7".into(), "chart".into(), "../charts/chart1.xml".into()),
        ("rId9".into(), "slide".into(), "slide1.xml".into()),
    ];
    let mut builder = Builder::new(vec![slide]);
    let relationships =
        "<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">";
    let office = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    builder.parts = vec![
        ("ppt/charts/chart1.xml".into(), b"<chart/>".to_vec()),
        (
            "ppt/charts/_rels/chart1.xml.rels".into(),
            format!("{relationships}<Relationship Id=\"rId1\" Type=\"{office}/package\" Target=\"../embeddings/book1.xlsx\"/></Relationships>").into_bytes(),
        ),
        ("ppt/embeddings/book1.xlsx".into(), b"WORKBOOK".to_vec()),
    ];
    let mut edit = EditSession::new(builder.open());
    // The web link is made here, as the builder writes no external ones.
    let target = TextTarget {
        slide: SLIDE,
        shape: 3,
        cell: None,
    };
    let at = |offset| kernkraft_pptx::TextPosition {
        paragraph: 0,
        offset,
    };
    edit.apply(Op::SetLink {
        range: kernkraft_pptx::TextRange {
            target,
            from: at(0),
            to: at(3),
        },
        link: Some(kernkraft_pptx::LinkTarget::Url(
            "https://example.org/".to_owned(),
        )),
    })
    .unwrap();
    edit
}

fn holds(bytes: &[u8], text: &str) -> bool {
    bytes.windows(text.len()).any(|w| w == text.as_bytes())
}

#[test]
fn a_paste_brings_the_parts_it_needs() {
    let mut edit = charted();
    let clip = edit.copy(SLIDE, &[2, 3]).unwrap();
    assert!(holds(&clip, "WORKBOOK"));
    let mut other = session("");
    let made = apply(
        &mut other,
        ObjectOp::Paste {
            data: clip.into(),
            by: None,
        },
    )
    .shapes;
    assert_eq!(made.len(), 2);
    let slide = xml(&other);
    assert!(slide.contains("r:id=\"rId"), "{slide}");
    // The link to a slide of the other deck is dropped, the web's kept.
    assert_eq!(slide.matches("hlinkClick").count(), 1);
    // What was pasted can be copied again, with its chart and workbook.
    let again = other.copy(SLIDE, &made).unwrap();
    assert!(holds(&again, "WORKBOOK"));
    assert!(holds(&again, "https://example.org/"));
}

#[test]
fn a_chart_pasted_beside_itself_has_parts_of_its_own() {
    let mut edit = charted();
    let clip = edit.copy(SLIDE, &[2]).unwrap();
    apply(
        &mut edit,
        ObjectOp::Paste {
            data: clip.into(),
            by: None,
        },
    );
    let slide = xml(&edit);
    let ids: Vec<&str> = slide
        .split("<c:chart ")
        .skip(1)
        .map(|rest| &rest[rest.find("r:id=\"").unwrap() + 6..][..5])
        .collect();
    assert_eq!(ids.len(), 2);
    assert_ne!(ids[0], ids[1]);
}

#[test]
fn what_is_not_a_clipboard_is_refused() {
    let mut edit = charted();
    let clip = edit.copy(SLIDE, &[2, 3]).unwrap();
    for end in (0..clip.len()).step_by(7) {
        let cut = ObjectOp::Paste {
            data: clip[..end].to_vec().into(),
            by: None,
        };
        assert!(
            edit.apply(Op::Object {
                slide: SLIDE,
                op: cut
            })
            .is_err(),
            "{end}"
        );
    }
    assert_eq!(order(&edit), [2, 3]);
}

#[test]
fn a_paste_offset_stands_where_the_copy_stood_and_that_far_on_in_one_step() {
    let shapes = boxed(2, 100, 100, 50, 40, RED) + &boxed(3, 200, 150, 50, 40, RED);
    let mut edit = session(&shapes);
    let clip = edit.copy(SLIDE, &[2, 3]).unwrap();
    let made = apply(
        &mut edit,
        ObjectOp::Paste {
            data: clip.into(),
            by: Some((30.0, -10.0)),
        },
    )
    .shapes;
    assert_eq!(place(&edit, made[0]), [130, 90, 50, 40]);
    assert_eq!(place(&edit, made[1]), [230, 140, 50, 40]);
    // One step: one undo takes both the paste and the offset back.
    edit.undo().unwrap();
    assert!(!xml(&edit).contains(&format!("cNvPr id=\"{}\"", made[0])));
}

#[test]
fn objects_are_hidden_and_shown_again() {
    let mut edit = session(&(boxed(2, 100, 100, 50, 40, RED) + &boxed(3, 200, 150, 50, 40, RED)));
    let changed = apply(
        &mut edit,
        ObjectOp::SetHidden {
            shapes: vec![2, 3],
            hidden: true,
        },
    );
    let slide = xml(&edit);
    assert!(
        from(&slide, 2).starts_with("cNvPr id=\"2\" name=\"Shape 2\" hidden=\"1\""),
        "{slide}"
    );
    assert!(from(&slide, 3).contains("hidden=\"1\""));
    assert!(!changed.layers.is_empty());
    apply(
        &mut edit,
        ObjectOp::SetHidden {
            shapes: vec![2],
            hidden: false,
        },
    );
    let slide = xml(&edit);
    assert!(!from(&slide, 2)[..from(&slide, 2).find('>').unwrap()].contains("hidden"));
    assert!(from(&slide, 3).contains("hidden=\"1\""));
}

/// The attribute `name` of the `bodyPr` of object `id`.
fn body(edit: &EditSession, id: u32, name: &str) -> Option<String> {
    let slide = xml(edit);
    let at = from(&slide, id);
    let element = &at[at.find("<a:bodyPr").unwrap()..];
    let element = &element[..element.find('>').unwrap()];
    let value = &element[element.find(&format!(" {name}=\""))? + name.len() + 3..];
    Some(value[..value.find('"').unwrap()].to_owned())
}

#[test]
fn text_box_settings_are_written_to_the_body() {
    let mut edit = session(&boxed(2, 100, 100, 200, 100, RED));
    apply(
        &mut edit,
        ObjectOp::SetTextBox {
            shapes: vec![2],
            change: TextBoxChange {
                insets: Some([1.0, 2.0, 3.0, 4.0]),
                anchor: Some(TextAnchor::Bottom),
                wrap: Some(false),
                direction: Some(TextDirection::Vertical270),
                columns: Some(3),
                column_spacing: Some(6.0),
                fit: Some(TextFit::Grow),
                warp: None,
            },
        },
    );
    let attribute = |name| body(&edit, 2, name).unwrap();
    for (name, value) in [
        ("lIns", "12700"),
        ("tIns", "25400"),
        ("rIns", "38100"),
        ("bIns", "50800"),
        ("anchor", "b"),
        ("wrap", "none"),
        ("vert", "vert270"),
        ("numCol", "3"),
        ("spcCol", "76200"),
    ] {
        assert_eq!(attribute(name), value, "{name}");
    }
    assert!(from(&xml(&edit), 2).contains("spAutoFit"));
    // One fit takes the other's place, and what is not named stays.
    apply(
        &mut edit,
        ObjectOp::SetTextBox {
            shapes: vec![2],
            change: TextBoxChange {
                fit: Some(TextFit::None),
                ..TextBoxChange::default()
            },
        },
    );
    let slide = xml(&edit);
    assert!(!slide.contains("spAutoFit"), "{slide}");
    assert_eq!(slide.matches("noAutofit").count(), 1);
    assert_eq!(body(&edit, 2, "anchor").as_deref(), Some("b"));
}

#[test]
fn a_text_box_setting_out_of_range_changes_nothing() {
    let mut edit = session(&boxed(2, 100, 100, 200, 100, RED));
    for change in [
        TextBoxChange {
            columns: Some(0),
            ..TextBoxChange::default()
        },
        TextBoxChange {
            columns: Some(17),
            ..TextBoxChange::default()
        },
        TextBoxChange {
            insets: Some([0.0, -1.0, 0.0, 0.0]),
            ..TextBoxChange::default()
        },
    ] {
        assert!(edit
            .apply(Op::Object {
                slide: SLIDE,
                op: ObjectOp::SetTextBox {
                    shapes: vec![2],
                    change
                },
            })
            .is_err());
    }
    assert!(!xml(&edit).contains("txBody"));
}

fn details(edit: &mut EditSession, shape: u32) -> kernkraft_pptx::ObjectDetails {
    edit.deck_mut().object_details(SLIDE, shape).unwrap()
}

fn close(found: [f64; 2], wanted: [f64; 2]) -> bool {
    (found[0] - wanted[0]).abs() < 0.01 && (found[1] - wanted[1]).abs() < 0.01
}

#[test]
fn a_shape_says_what_it_shows() {
    let themed = "<a:solidFill><a:schemeClr val=\"accent1\"/></a:solidFill>\
                  <a:ln w=\"25400\"><a:solidFill><a:srgbClr val=\"00FF00\"/></a:solidFill>\
                  <a:prstDash val=\"sysDash\"/><a:tailEnd type=\"triangle\"/></a:ln>";
    let shape = boxed(2, 100, 100, 200, 100, themed).replace("prst=\"rect\"", "prst=\"roundRect\"");
    let mut edit = session(&shape);
    let found = details(&mut edit, 2);
    assert_eq!(
        (found.kind, found.name.as_str(), found.hidden),
        (ShapeKind::Shape, "Shape 2", false)
    );
    let bounds = found.bounds.unwrap();
    assert_eq!(
        [bounds.x, bounds.y, bounds.width, bounds.height],
        [100.0, 100.0, 200.0, 100.0]
    );
    let fill = found.fill.unwrap();
    assert!(fill.own);
    match fill.paint {
        Paint::Solid { colour } => assert_eq!(colour.theme, Some("accent1")),
        other => panic!("{other:?}"),
    }
    let line = found.line.unwrap();
    assert_eq!(
        (line.own, line.width, line.dash, line.start, line.end),
        (true, 2.0, "sysDash", "none", "triangle")
    );
    match line.paint {
        Paint::Solid { colour } => assert_eq!((colour.rgb, colour.theme), (0x00FF00, None)),
        other => panic!("{other:?}"),
    }
    // The corner is a sixth of the shorter side, on the top edge.
    let adjustments: Vec<(&str, i64)> = found
        .adjustments
        .iter()
        .map(|a| (a.name.as_str(), a.value))
        .collect();
    assert_eq!(adjustments, [("adj", 16667)]);
    assert!(
        close(found.handles[0].at, [16.667, 0.0]),
        "{:?}",
        found.handles
    );
    assert_eq!(found.handles[0].first.as_ref().unwrap().adjustment, "adj");
    let text = found.text_box.unwrap();
    assert_eq!(text.insets, [7.2, 3.6, 7.2, 3.6]);
    assert_eq!((text.anchor, text.fit), (TextAnchor::Top, TextFit::None));
}

#[test]
fn what_is_written_is_what_is_shown() {
    let mut edit = session(&boxed(2, 100, 100, 200, 100, ""));
    let found = details(&mut edit, 2);
    let fill = found.fill.unwrap();
    assert_eq!((fill.own, fill.paint), (false, Paint::None));
    apply(
        &mut edit,
        ObjectOp::SetTextBox {
            shapes: vec![2],
            change: TextBoxChange {
                anchor: Some(TextAnchor::Middle),
                direction: Some(TextDirection::Vertical),
                columns: Some(2),
                ..TextBoxChange::default()
            },
        },
    );
    apply(
        &mut edit,
        ObjectOp::SetAlt {
            shape: 2,
            title: "A chart".to_owned(),
            description: "Sales by month".to_owned(),
        },
    );
    apply(
        &mut edit,
        ObjectOp::SetHidden {
            shapes: vec![2],
            hidden: true,
        },
    );
    let found = details(&mut edit, 2);
    let text = found.text_box.unwrap();
    assert_eq!(
        (text.anchor, text.direction, text.columns),
        (TextAnchor::Middle, TextDirection::Vertical, 2)
    );
    assert_eq!(
        (
            found.title.as_str(),
            found.description.as_str(),
            found.hidden
        ),
        ("A chart", "Sales by month", true)
    );
}

#[test]
fn hidden_and_grouped_objects_are_listed_and_placed_on_the_slide() {
    let children = boxed(3, 10, 20, 30, 40, "<a:grpFill/>");
    let turned = group(
        2,
        " rot=\"5400000\"",
        [100, 100, 200, 100],
        [0, 0, 100, 100],
        &children,
    );
    let mut edit = session(&turned);
    apply(
        &mut edit,
        ObjectOp::SetHidden {
            shapes: vec![3],
            hidden: true,
        },
    );
    let listed: Vec<(u32, bool, Option<u32>)> = edit
        .deck()
        .objects(SLIDE)
        .unwrap()
        .iter()
        .map(|o| (o.shape, o.hidden, o.group))
        .collect();
    assert_eq!(listed, [(2, false, None), (3, true, Some(2))]);
    // As ungrouping places it, turned with its group.
    let bounds = details(&mut edit, 3).bounds.unwrap();
    assert_eq!(
        [
            bounds.x,
            bounds.y,
            bounds.width,
            bounds.height,
            bounds.rotation
        ],
        [180.0, 80.0, 60.0, 40.0, 90.0]
    );
}

#[test]
fn the_points_of_a_custom_outline_are_numbered_as_they_are_moved() {
    let outline = "<a:custGeom><a:pathLst><a:path w=\"100\" h=\"100\">\
                   <a:moveTo><a:pt x=\"0\" y=\"0\"/></a:moveTo>\
                   <a:lnTo><a:pt x=\"100\" y=\"50\"/></a:lnTo>\
                   <a:lnTo><a:pt x=\"0\" y=\"100\"/></a:lnTo><a:close/></a:path></a:pathLst></a:custGeom>";
    let shape = boxed(2, 100, 100, 200, 100, "")
        .replace("<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom>", outline);
    let mut edit = session(&shape);
    let at = |edit: &mut EditSession| -> Vec<(usize, usize, usize, [f64; 2])> {
        details(edit, 2)
            .points
            .iter()
            .map(|p| (p.path, p.command, p.point, p.at))
            .collect()
    };
    assert_eq!(
        at(&mut edit),
        [
            (0, 0, 0, [0.0, 0.0]),
            (0, 1, 0, [200.0, 50.0]),
            (0, 2, 0, [0.0, 100.0])
        ]
    );
    apply(
        &mut edit,
        ObjectOp::MovePoint {
            shape: 2,
            path: 0,
            command: 1,
            point: 0,
            to: (150.0, 25.0),
        },
    );
    assert_eq!(at(&mut edit)[1], (0, 1, 0, [150.0, 25.0]));
}

#[test]
fn a_table_says_its_size_and_merged_cells() {
    let mut edit = session("");
    let id = apply(
        &mut edit,
        ObjectOp::InsertTable {
            rows: 3,
            columns: 4,
            at: kernkraft_scene::Rect {
                x: 10.0,
                y: 10.0,
                width: 400.0,
                height: 120.0,
            },
        },
    )
    .shapes[0];
    apply(
        &mut edit,
        ObjectOp::Table {
            shape: id,
            op: TableOp::MergeCells(Cells {
                row: 0,
                column: 1,
                rows: 2,
                columns: 2,
            }),
        },
    );
    let table = details(&mut edit, id).table.unwrap();
    assert_eq!((table.rows, table.columns), (3, 4));
    let merged: Vec<(usize, usize, usize, usize)> = table
        .merged
        .iter()
        .map(|m| (m.row, m.column, m.rows, m.columns))
        .collect();
    assert_eq!(merged, [(0, 1, 2, 2)]);
    assert_eq!(table.column_widths, [100.0; 4]);
    assert_eq!(table.row_heights, [40.0; 3]);
}

#[test]
fn a_dragged_handle_is_written_as_an_adjustment_and_undone() {
    let mut edit = session(&boxed(2, 10, 10, 40, 20, ""));
    apply(
        &mut edit,
        ObjectOp::SetGeometry {
            shape: 2,
            geometry: NewGeometry::Preset("roundRect".to_owned()),
        },
    );
    // The handle of a 40 by 20 box stands at x = 20 * adj / 100000.
    apply(
        &mut edit,
        ObjectOp::DragHandle {
            shape: 2,
            handle: 0,
            to: (4.0, 0.0),
        },
    );
    assert!(xml(&edit).contains("name=\"adj\" fmla=\"val 20000\""));
    edit.undo().unwrap();
    assert!(!xml(&edit).contains("val 20000"));
    let missing = ObjectOp::DragHandle {
        shape: 2,
        handle: 5,
        to: (4.0, 0.0),
    };
    assert!(edit
        .apply(Op::Object {
            slide: SLIDE,
            op: missing
        })
        .is_err());
}

#[test]
fn a_custom_shape_keeps_its_own_values_when_dragged() {
    let shape = format!(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"2\" name=\"Own\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr>{}\
         <a:custGeom><a:gdLst><a:gd name=\"x\" fmla=\"*/ w a 100000\"/></a:gdLst>\
         <a:ahLst><a:ahXY gdRefX=\"a\" minX=\"0\" maxX=\"100000\"><a:pos x=\"x\" y=\"0\"/></a:ahXY></a:ahLst>\
         <a:pathLst/></a:custGeom></p:spPr></p:sp>",
        xfrm(10, 10, 40, 20)
    )
    .replace(
        "<a:custGeom>",
        "<a:custGeom><a:avLst><a:gd name=\"a\" fmla=\"val 10000\"/></a:avLst>",
    );
    let mut edit = session(&shape);
    apply(
        &mut edit,
        ObjectOp::DragHandle {
            shape: 2,
            handle: 0,
            to: (10.0, 0.0),
        },
    );
    assert!(xml(&edit).contains("name=\"a\" fmla=\"val 25000\""));
}

#[test]
fn shapes_slides_and_bullets_take_a_picture() {
    let words = boxed(2, 10, 10, 200, 100, RED).replace(
        "</p:spPr></p:sp>",
        "</p:spPr><p:txBody><a:bodyPr/><a:p><a:r><a:t>a</a:t></a:r></a:p></p:txBody></p:sp>",
    );
    let mut edit = session(&words);
    let written = |edit: &EditSession| -> String {
        edit.changed_parts()
            .filter(|(name, _)| name.as_str().starts_with("/ppt/slides/"))
            .map(|(_, bytes)| String::from_utf8_lossy(&bytes).into_owned())
            .collect()
    };
    apply(
        &mut edit,
        ObjectOp::SetPictureFill {
            shapes: vec![2],
            data: png(),
            tile: false,
        },
    );
    let slide = written(&edit);
    assert!(slide.contains("<a:blipFill"), "{slide}");
    assert!(slide.contains("<a:stretch"), "{slide}");
    assert!(
        !slide.contains("<a:solidFill"),
        "the old fill is gone: {slide}"
    );
    edit.apply(Op::Slides(SlideOp::SetPictureBackground {
        slides: vec![SLIDE],
        data: png(),
        tile: true,
    }))
    .unwrap();
    let slide = written(&edit);
    assert!(slide.contains("<p:bg><p:bgPr"), "{slide}");
    assert!(slide.contains("<a:tile"), "{slide}");
    let caret = TextPosition {
        paragraph: 0,
        offset: 0,
    };
    let range = TextRange::caret(
        TextTarget {
            slide: SLIDE,
            shape: 2,
            cell: None,
        },
        caret,
    );
    edit.apply(Op::SetList {
        range,
        list: List::Picture(png()),
    })
    .unwrap();
    assert!(written(&edit).contains("<a:buBlip"), "{}", written(&edit));
    assert_eq!(edit.selection_style(range).unwrap().bullet, State::On);
    assert!(edit.deck_mut().layers(SLIDE).is_ok());
    assert!(edit.deck().problems().is_empty());
    // Not a picture: refused, and nothing is changed.
    let before = written(&edit);
    assert!(edit
        .apply(Op::Object {
            slide: SLIDE,
            op: ObjectOp::SetPictureFill {
                shapes: vec![2],
                data: vec![0; 8].into(),
                tile: false,
            },
        })
        .is_err());
    assert_eq!(written(&edit), before);
}

#[test]
fn a_text_box_is_warped_as_word_art_and_straightened_again() {
    let mut edit = session(&boxed(2, 100, 100, 200, 100, RED));
    let warp = |name: &str| ObjectOp::SetTextBox {
        shapes: vec![2],
        change: TextBoxChange {
            warp: Some(name.to_owned()),
            fit: Some(TextFit::None),
            ..TextBoxChange::default()
        },
    };
    let warped = |edit: &mut EditSession| {
        edit.deck_mut()
            .object_details(SLIDE, 2)
            .unwrap()
            .text_box
            .unwrap()
            .warp
    };
    apply(&mut edit, warp("textArchUp"));
    let slide = xml(&edit);
    let at = slide.find("<a:prstTxWarp prst=\"textArchUp\"").unwrap();
    assert!(at < slide.find("<a:noAutofit").unwrap(), "{slide}");
    assert_eq!(warped(&mut edit).as_deref(), Some("textArchUp"));
    apply(&mut edit, warp("textWave1"));
    assert_eq!(xml(&edit).matches("prstTxWarp ").count(), 1);
    apply(&mut edit, warp("textNoShape"));
    assert!(!xml(&edit).contains("prstTxWarp"));
    assert_eq!(warped(&mut edit), None);
    let before = xml(&edit);
    assert!(edit
        .apply(Op::Object {
            slide: SLIDE,
            op: warp("textSideways"),
        })
        .is_err());
    assert_eq!(xml(&edit), before);
}

#[test]
fn an_object_is_blurred_and_says_so() {
    let mut edit = session(&boxed(2, 100, 100, 200, 100, RED));
    apply(
        &mut edit,
        ObjectOp::SetEffects {
            shapes: vec![2],
            effects: NewEffects {
                blur: Some(5.0),
                soft_edge: Some(1.0),
                ..NewEffects::default()
            },
        },
    );
    let slide = xml(&edit);
    assert!(
        slide.contains("<a:effectLst><a:blur rad=\"63500\" grow=\"1\"/><a:softEdge"),
        "{slide}"
    );
    let found = edit.deck_mut().object_details(SLIDE, 2).unwrap();
    assert_eq!(found.effects.unwrap().blur, Some(5.0));
    assert!(edit
        .apply(Op::Object {
            slide: SLIDE,
            op: ObjectOp::SetEffects {
                shapes: vec![2],
                effects: NewEffects {
                    blur: Some(-1.0),
                    ..NewEffects::default()
                },
            },
        })
        .is_err());
}

#[test]
fn table_cells_take_margins_an_anchor_and_a_direction() {
    let (mut edit, shape) = tabled();
    let set = |margins| TableOp::SetCellText {
        cells: region(0, 0, 1, 2),
        margins,
        anchor: Some(TextAnchor::Middle),
        direction: Some(TextDirection::Vertical270),
    };
    table(&mut edit, shape, set(Some([1.0, 2.0, 3.0, 4.0])));
    let slide = xml(&edit);
    let written = "<a:tcPr marL=\"12700\" marT=\"25400\" marR=\"38100\" marB=\"50800\" \
                   anchor=\"ctr\" vert=\"vert270\"";
    assert_eq!(slide.matches(written).count(), 2, "{slide}");
    let before = slide;
    assert!(edit
        .apply(Op::Object {
            slide: SLIDE,
            op: ObjectOp::Table {
                shape,
                op: set(Some([0.0, -1.0, 0.0, 0.0])),
            },
        })
        .is_err());
    assert_eq!(xml(&edit), before);
}

#[test]
fn points_are_added_to_and_taken_from_a_custom_outline() {
    use kernkraft_scene::{Path, Segment};
    let mut edit = session(&boxed(2, 10, 10, 40, 20, ""));
    let path = Path {
        segments: vec![
            Segment::MoveTo((0.0, 0.0)),
            Segment::LineTo((40.0, 0.0)),
            Segment::CubicTo((40.0, 8.0), (40.0, 16.0), (40.0, 20.0)),
            Segment::Close,
        ],
    };
    apply(
        &mut edit,
        ObjectOp::SetGeometry {
            shape: 2,
            geometry: NewGeometry::Custom(path),
        },
    );
    let points = |edit: &mut EditSession| {
        edit.deck_mut()
            .object_details(SLIDE, 2)
            .unwrap()
            .points
            .into_iter()
            .map(|p| (p.command, p.point, p.at))
            .collect::<Vec<_>>()
    };
    let add = |command| ObjectOp::AddPoint {
        shape: 2,
        path: 0,
        command,
    };
    // The straight side is halved, and so is the closing one.
    apply(&mut edit, add(1));
    assert_eq!(points(&mut edit)[1], (1, 0, [20.0, 0.0]));
    apply(&mut edit, add(4));
    assert_eq!(*points(&mut edit).last().unwrap(), (4, 0, [20.0, 10.0]));
    // The curve becomes two that trace it: from (40,0) through (40,8),
    // (40,16) to (40,20), its middle is at y = 11.5.
    apply(&mut edit, add(3));
    let found = points(&mut edit);
    assert!(found.contains(&(3, 2, [40.0, 11.5])), "{found:?}");
    assert!(found.contains(&(4, 2, [40.0, 20.0])), "{found:?}");
    let remove = |command| ObjectOp::RemovePoint {
        shape: 2,
        path: 0,
        command,
    };
    apply(&mut edit, remove(1));
    assert_eq!(points(&mut edit)[1], (1, 0, [40.0, 0.0]));
    // Without its start the outline starts at the next point.
    apply(&mut edit, remove(0));
    assert_eq!(points(&mut edit)[0], (0, 0, [40.0, 0.0]));
    assert!(xml(&edit).contains("<a:moveTo><a:pt x=\"508000\" y=\"0\"/>"));
    // Two points are the least an outline keeps.
    for _ in 0..4 {
        let _ = edit.apply(Op::Object {
            slide: SLIDE,
            op: remove(1),
        });
    }
    assert_eq!(
        points(&mut edit).iter().filter(|p| p.1 == 0).count(),
        2,
        "{}",
        xml(&edit)
    );
}

#[test]
fn a_bevel_from_the_theme_s_effect_style_is_drawn_and_reported() {
    // The test theme's second effect style holds a bevel.
    let styled = |index: u32| {
        let style = format!(
            "<p:style><a:lnRef idx=\"0\"/><a:fillRef idx=\"0\"/><a:effectRef idx=\"{index}\"/>\
             <a:fontRef idx=\"minor\"/></p:style></p:sp>"
        );
        let shape = boxed(2, 100, 100, 200, 100, RED)
            .replace("</p:spPr></p:sp>", &format!("</p:spPr>{style}"));
        let mut edit = session(&shape);
        let bevel = edit
            .deck_mut()
            .object_details(SLIDE, 2)
            .unwrap()
            .three_d
            .and_then(|t| t.bevel)
            .map(|b| (b.width, b.height));
        let drawn = edit.deck_mut().layers(SLIDE).unwrap();
        let steps: usize = drawn.layers.iter().map(|l| l.scene.steps.len()).sum();
        (bevel, steps)
    };
    let (none, flat) = styled(1);
    let (some, raised) = styled(2);
    assert_eq!(none, None);
    assert_eq!(some, Some((10.0, 5.0)));
    assert!(raised > flat, "{raised} against {flat}");
}

#[test]
fn a_light_rig_turned_by_its_direction_lights_from_that_side() {
    // A raised square seen head on: its bevel's left and right sides take
    // their light from where the rig says it comes from.
    let lit = |direction: &str| {
        let three_d = format!(
            "<a:scene3d><a:camera prst=\"orthographicFront\"/><a:lightRig rig=\"threePt\" dir=\"{direction}\"/></a:scene3d>\
             <a:sp3d><a:bevelT w=\"254000\" h=\"127000\"/></a:sp3d>"
        );
        let shape = boxed(2, 100, 100, 100, 100, RED)
            .replace("</p:spPr></p:sp>", &format!("{three_d}</p:spPr></p:sp>"));
        let mut edit = session(&shape);
        let drawn = edit.deck_mut().layers(SLIDE).unwrap();
        let mut shades = Vec::new();
        for step in &drawn.layers.last().unwrap().scene.steps {
            if let kernkraft_scene::Step::Fill {
                paint: kernkraft_scene::Paint::Solid(colour),
                ..
            } = step
            {
                shades.push((colour.r, colour.g, colour.b));
            }
        }
        shades
    };
    assert_ne!(lit("t"), lit("l"));
    assert_ne!(lit("l"), lit("r"));
    assert_ne!(lit("tl"), lit("t"));
}

#[test]
fn connection_sites_are_told_and_a_preset_becomes_a_freeform() {
    let shape = boxed(2, 10, 10, 100, 60, RED);
    let other = boxed(3, 300, 200, 100, 60, RED);
    let mut edit = session(&format!("{shape}{other}{}", connector(4, (2, 3), (3, 1))));
    let details = |edit: &mut EditSession| edit.deck_mut().object_details(SLIDE, 2).unwrap();
    let sites = details(&mut edit).connections;
    // A rectangle joins at the middle of each side, numbered anticlockwise
    // from the top.
    assert_eq!(
        details(&mut edit).connections,
        [[50.0, 0.0], [0.0, 30.0], [50.0, 60.0], [100.0, 30.0]]
    );
    assert!(details(&mut edit).points.is_empty());
    apply(&mut edit, ObjectOp::MakeFreeform { shape: 2 });
    let slide = xml(&edit);
    assert!(slide.contains("<a:custGeom>"), "{slide}");
    // Only the other shape and the line are presets now.
    assert_eq!(slide.matches("<a:prstGeom").count(), 2, "{slide}");
    let corners: Vec<[f64; 2]> = details(&mut edit).points.iter().map(|p| p.at).collect();
    assert_eq!(
        corners,
        [[0.0, 0.0], [100.0, 0.0], [100.0, 60.0], [0.0, 60.0]]
    );
    // The sites stay, so a connector joined to one still has where to go.
    assert_eq!(details(&mut edit).connections, sites);
    apply(
        &mut edit,
        ObjectOp::MovePoint {
            shape: 2,
            path: 0,
            command: 1,
            point: 0,
            to: (130.0, 10.0),
        },
    );
}

#[test]
fn vector_pictures_are_inserted_and_drawn() {
    let svg: std::sync::Arc<[u8]> =
        b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"40\" height=\"20\">\
        <rect width=\"40\" height=\"20\" fill=\"#0000ff\"/></svg>"
            .to_vec()
            .into();
    // A placeable header, a standard header and the record that ends it.
    let mut wmf = vec![
        0xD7, 0xCD, 0xC6, 0x9A, 0, 0, 0, 0, 0, 0, 100, 0, 50, 0, 0xA0, 5, 0, 0, 0, 0,
    ];
    wmf.extend(
        wmf.chunks(2)
            .fold(0u16, |sum, w| sum ^ u16::from_le_bytes([w[0], w[1]]))
            .to_le_bytes(),
    );
    wmf.extend([1, 0, 9, 0, 0, 3, 12, 0, 0, 0, 0, 0, 3, 0, 0, 0, 0, 0]);
    wmf.extend([3, 0, 0, 0, 0, 0]);
    let mut edit = session("");
    let insert = |edit: &mut EditSession, data: std::sync::Arc<[u8]>| {
        apply(
            edit,
            ObjectOp::InsertPicture {
                data,
                at: rect(10.0, 10.0, 80.0, 40.0),
            },
        );
    };
    insert(&mut edit, svg);
    let slide = xml(&edit);
    assert!(slide.contains("svgBlip"), "{slide}");
    // The picture drawn is the PNG made of the SVG, which is blue all over.
    let drawn = edit
        .deck_mut()
        .export_picture(
            SLIDE,
            960,
            kernkraft_scene::PictureFormat::Png,
            &kernkraft_fs::NoProgress,
        )
        .unwrap();
    let drawn = image::load_from_memory(&drawn).unwrap().to_rgba8();
    let scale = 960.0 / edit.deck().size().0;
    let middle = |at: f64| (at * scale) as u32;
    assert_eq!(
        drawn.get_pixel(middle(50.0), middle(30.0)).0,
        [0, 0, 255, 255]
    );
    let before = edit.deck_mut().layers(SLIDE).unwrap().layers.len();
    insert(&mut edit, wmf.into());
    assert!(edit.deck().problems().is_empty());
    assert_eq!(
        edit.deck_mut().layers(SLIDE).unwrap().layers.len(),
        before + 1
    );
    assert!(edit
        .apply(Op::Object {
            slide: SLIDE,
            op: ObjectOp::InsertPicture {
                data: b"<html></html>".to_vec().into(),
                at: rect(0.0, 0.0, 10.0, 10.0),
            },
        })
        .is_err());
}

/// Each drawing step's colour, the glyphs' with where their letters stand.
fn painted(steps: &[kernkraft_scene::Step], out: &mut Vec<(&'static str, [u8; 3], Vec<f64>)>) {
    use kernkraft_scene::{Paint, Step};
    let colour = |paint: &Paint| match paint {
        Paint::Solid(c) => [c.r, c.g, c.b],
        _ => [1, 2, 3],
    };
    for step in steps {
        match step {
            Step::Fill { paint, .. } => out.push(("fill", colour(paint), Vec::new())),
            Step::Stroke { paint, .. } => out.push(("line", colour(paint), Vec::new())),
            Step::Glyphs { paint, glyphs, .. } => {
                out.push(("text", colour(paint), glyphs.iter().map(|g| g.x).collect()))
            }
            Step::Group { steps, .. } => painted(steps, out),
            Step::Image { .. } => {}
        }
    }
}

#[test]
fn an_emphasis_recolours_and_restyles_a_shape_as_the_show_has_it() {
    let line = "<a:ln w=\"12700\"><a:solidFill><a:srgbClr val=\"00FF00\"/></a:solidFill></a:ln>";
    let words = shape(
        2,
        "",
        &format!("{}{RED}{line}", xfrm(10, 10, 300, 80)),
        "Wide words",
    );
    let mut edit = session(&words);
    let drawn = |edit: &mut EditSession, emphasis: &Emphasis| {
        let layer = edit
            .deck_mut()
            .emphasised_layer(SLIDE, 2, TargetPart::Shape, emphasis)
            .unwrap();
        let mut out = Vec::new();
        painted(&layer.steps, &mut out);
        out
    };
    let of = |all: &[(&str, [u8; 3], Vec<f64>)], kind: &str| {
        let found = all.iter().find(|s| s.0 == kind).unwrap();
        (found.1, found.2.clone())
    };
    let plain = drawn(&mut edit, &Emphasis::default());
    assert_eq!(of(&plain, "fill").0, [255, 0, 0]);
    let tint = |attribute: &str, progress: f64| Tint {
        attribute: attribute.to_owned(),
        from: None,
        to: Some(LinearRgba::from_rgba(Rgba::opaque(0, 0, 255))),
        shift: [0.0; 3],
        progress,
    };
    let half = drawn(
        &mut edit,
        &Emphasis {
            tints: vec![tint("fillcolor", 0.5)],
            ..Emphasis::default()
        },
    );
    assert_eq!(of(&half, "fill").0, [128, 0, 128]);
    assert_eq!(of(&half, "line").0, [0, 255, 0]);
    assert_eq!(of(&half, "text"), of(&plain, "text"));
    let others = drawn(
        &mut edit,
        &Emphasis {
            tints: vec![tint("stroke.color", 1.0), tint("style.color", 1.0)],
            styles: [("style.fontWeight".to_owned(), "bold".to_owned())].into(),
        },
    );
    assert_eq!(of(&others, "fill").0, [255, 0, 0]);
    assert_eq!(of(&others, "line").0, [0, 0, 255]);
    assert_eq!(of(&others, "text").0, [0, 0, 255]);
    // Bold letters stand further apart.
    assert!(of(&others, "text").1.last() > of(&plain, "text").1.last());
    // A hue turned half way round from the shape's own.
    let turned = drawn(
        &mut edit,
        &Emphasis {
            tints: vec![Tint {
                to: None,
                shift: [180.0, 0.0, 0.0],
                ..tint("fillcolor", 1.0)
            }],
            ..Emphasis::default()
        },
    );
    assert_eq!(of(&turned, "fill").0, [0, 255, 255]);
}

#[test]
fn a_connector_end_is_dragged_off_one_site_and_onto_another() {
    // A rectangle's sites are its top, left, bottom and right middles.
    let shapes =
        boxed(2, 0, 0, 20, 20, "") + &boxed(3, 100, 0, 20, 20, "") + &connector(4, (2, 3), (3, 1));
    let mut edit = session(&shapes);
    let drag = |from, to| ObjectOp::SetConnectorEnds { shape: 4, from, to };
    // Its last end let go at a point: the first stays joined.
    let changed = apply(&mut edit, drag(None, Some(End::At(60.0, 80.0))));
    assert_eq!(changed.layers.len(), 1);
    assert_eq!(place(&edit, 4), [20, 10, 40, 70]);
    let slide = xml(&edit);
    assert!(from(&slide, 4).contains("<a:stCxn id=\"2\" idx=\"3\""));
    assert!(!from(&slide, 4).contains("endCxn"));
    // The first end onto the top of box 3, and the last back onto its left.
    apply(&mut edit, drag(Some(End::Site { shape: 3, site: 0 }), None));
    apply(&mut edit, drag(None, Some(End::Site { shape: 2, site: 2 })));
    // From (110, 0) back and down to (10, 20).
    assert_eq!(place(&edit, 4), [10, 0, 100, 20]);
    let slide = xml(&edit);
    let drawn = from(&slide, 4);
    assert!(drawn.contains("flipH=\"1\"") && !drawn.contains("flipV"));
    let (first, last) = (drawn.find("stCxn").unwrap(), drawn.find("endCxn").unwrap());
    assert!(first < last);
    let found = details(&mut edit, 4).connector.unwrap();
    assert!(close(found.ends[0], [110.0, 0.0]) && close(found.ends[1], [10.0, 20.0]));
    assert_eq!(found.from, Some(Join { shape: 3, site: 0 }));
    assert_eq!(found.to, Some(Join { shape: 2, site: 2 }));
    assert_eq!(details(&mut edit, 2).connector, None);
}

#[test]
fn what_cannot_be_dragged_is_refused() {
    let shapes =
        boxed(2, 0, 0, 20, 20, "") + &boxed(3, 100, 0, 20, 20, "") + &connector(4, (2, 3), (3, 1));
    let mut edit = session(&shapes);
    let point = Some(End::At(5.0, 5.0));
    let refused = [
        (2, point, None),
        (4, None, None),
        (4, Some(End::Site { shape: 4, site: 0 }), None),
        (4, None, Some(End::Site { shape: 9, site: 0 })),
        (4, None, Some(End::Site { shape: 3, site: 40 })),
    ];
    for (shape, from, to) in refused {
        let op = ObjectOp::SetConnectorEnds { shape, from, to };
        let done = edit.apply(Op::Object { slide: SLIDE, op });
        assert!(done.is_err(), "{shape} {from:?} {to:?}");
    }
    // Nothing of a refused drag stays.
    assert_eq!(edit.changed_parts().count(), 0);
}
