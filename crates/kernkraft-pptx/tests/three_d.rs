// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The 3-D settings of a shape, edited: what `a:scene3d` (ECMA-376 Part 1,
//! 20.1.4.1.26) and `a:sp3d` (20.1.5.12) are written as, what is left alone and
//! what the panel is told.

#![allow(clippy::unwrap_used)]

mod common;

use common::{shape, xfrm, Builder, Slide, RED};
use kernkraft_pptx::{
    BevelChange, CameraChange, ColourChoice, DepthColour, EditSession, ObjectOp, Op, SlideId,
    ThreeDChange,
};

const SLIDE: SlideId = SlideId(256);
/// What PowerPoint writes beside a bevel or a depth on a shape that had no
/// scene: the camera straight on and its three point light from above.
const SCENE: &str = "<a:scene3d><a:camera prst=\"orthographicFront\"/>\
                     <a:lightRig rig=\"threePt\" dir=\"t\"/></a:scene3d>";

fn square(three: &str) -> String {
    let properties = format!("{}{RED}{three}", xfrm(100, 100, 100, 100));
    shape(2, "", &properties, "")
}

fn session(three: &str) -> EditSession {
    EditSession::new(Builder::new(vec![Slide::with(&square(three))]).open())
}

fn apply(edit: &mut EditSession, change: ThreeDChange) {
    let shapes = vec![2];
    edit.apply(Op::Object {
        slide: SLIDE,
        op: ObjectOp::SetThreeD { shapes, change },
    })
    .unwrap();
}

/// The `spPr` of the shape in the slide as it would be saved.
fn properties(edit: &EditSession) -> String {
    let slide: String = edit
        .changed_parts()
        .map(|(_, bytes)| String::from_utf8(bytes).unwrap())
        .collect();
    let start = slide.find("<p:spPr>").unwrap() + "<p:spPr>".len();
    let end = slide.find("</p:spPr>").unwrap();
    slide[start..end].to_owned()
}

/// What follows the fill in the shape's properties.
fn three(edit: &EditSession) -> String {
    let all = properties(edit);
    all.split_once(RED).unwrap().1.to_owned()
}

fn circle(width: f64, height: f64) -> BevelChange {
    BevelChange::Preset {
        preset: "circle".to_owned(),
        width,
        height,
    }
}

#[derive(Default)]
struct Set {
    bevel: Option<BevelChange>,
    depth: Option<f64>,
    depth_colour: Option<DepthColour>,
    material: Option<String>,
    camera: Option<CameraChange>,
    light: Option<String>,
}

impl From<Set> for ThreeDChange {
    fn from(set: Set) -> ThreeDChange {
        ThreeDChange::Set {
            bevel: set.bevel,
            depth: set.depth,
            depth_colour: set.depth_colour,
            material: set.material,
            camera: set.camera,
            light: set.light,
        }
    }
}

#[test]
fn a_bevel_on_a_flat_shape_brings_the_scene_powerpoint_writes() {
    let mut edit = session("");
    apply(
        &mut edit,
        Set {
            bevel: Some(circle(5.0, 3.0)),
            ..Set::default()
        }
        .into(),
    );
    // 5 and 3 points are 63500 and 38100 EMU.
    assert_eq!(
        three(&edit),
        format!("{SCENE}<a:sp3d><a:bevelT w=\"63500\" h=\"38100\" prst=\"circle\"/></a:sp3d>")
    );
}

#[test]
fn every_setting_is_written_where_the_schema_has_it() {
    let mut edit = session("");
    apply(
        &mut edit,
        Set {
            bevel: Some(circle(6.0, 6.0)),
            depth: Some(30.0),
            depth_colour: Some(DepthColour::Colour {
                colour: ColourChoice::Rgb(0x00_40_80),
            }),
            material: Some("metal".to_owned()),
            camera: Some(CameraChange {
                preset: "perspectiveRelaxed".to_owned(),
                rotation: Some([310.0, 0.0, -5.0]),
                field_of_view: Some(45.0),
            }),
            light: Some("balanced".to_owned()),
        }
        .into(),
    );
    // Angles are 60000ths of a degree, and -5 degrees is 355.
    assert_eq!(
        three(&edit),
        "<a:scene3d><a:camera prst=\"perspectiveRelaxed\" fov=\"2700000\">\
         <a:rot lat=\"18600000\" lon=\"0\" rev=\"21300000\"/></a:camera>\
         <a:lightRig rig=\"balanced\" dir=\"t\"/></a:scene3d>\
         <a:sp3d extrusionH=\"381000\" prstMaterial=\"metal\">\
         <a:bevelT w=\"76200\" h=\"76200\" prst=\"circle\"/>\
         <a:extrusionClr><a:srgbClr val=\"004080\"/></a:extrusionClr></a:sp3d>"
    );
}

/// A contour, a bottom bevel, a turned light and an extension are not offered,
/// so an edit of something else leaves them as they are.
const KEPT: &str = "<a:scene3d><a:camera prst=\"isometricTopUp\" zoom=\"90000\"/>\
    <a:lightRig rig=\"soft\" dir=\"tl\"><a:rot lat=\"0\" lon=\"0\" rev=\"1200000\"/></a:lightRig></a:scene3d>\
    <a:sp3d contourW=\"12700\" prstMaterial=\"matte\"><a:bevelT/><a:bevelB w=\"25400\"/>\
    <a:contourClr><a:srgbClr val=\"00FF00\"/></a:contourClr></a:sp3d>";

#[test]
fn what_is_not_changed_stays() {
    let mut edit = session(KEPT);
    apply(
        &mut edit,
        Set {
            depth: Some(2.0),
            light: Some("flat".to_owned()),
            ..Set::default()
        }
        .into(),
    );
    assert_eq!(
        three(&edit),
        KEPT.replace("rig=\"soft\"", "rig=\"flat\"").replace(
            "prstMaterial=\"matte\"",
            "prstMaterial=\"matte\" extrusionH=\"25400\""
        )
    );
}

#[test]
fn a_new_camera_keeps_its_zoom_and_loses_the_old_turn() {
    let mut edit = session(
        "<a:scene3d><a:camera prst=\"perspectiveFront\" fov=\"2700000\" zoom=\"90000\">\
         <a:rot lat=\"600000\" lon=\"0\" rev=\"0\"/></a:camera>\
         <a:lightRig rig=\"threePt\" dir=\"t\"/></a:scene3d>",
    );
    apply(
        &mut edit,
        Set {
            camera: Some(CameraChange {
                preset: "isometricTopUp".to_owned(),
                rotation: None,
                field_of_view: None,
            }),
            ..Set::default()
        }
        .into(),
    );
    assert_eq!(
        three(&edit),
        "<a:scene3d><a:camera prst=\"isometricTopUp\" zoom=\"90000\"></a:camera>\
         <a:lightRig rig=\"threePt\" dir=\"t\"/></a:scene3d>"
    );
}

#[test]
fn taking_a_part_away_leaves_the_rest() {
    let mut edit = session(&format!(
        "{SCENE}<a:sp3d extrusionH=\"12700\" prstMaterial=\"metal\"><a:bevelT/>\
         <a:extrusionClr><a:srgbClr val=\"00FF00\"/></a:extrusionClr></a:sp3d>"
    ));
    apply(
        &mut edit,
        Set {
            bevel: Some(BevelChange::None),
            depth: Some(0.0),
            depth_colour: Some(DepthColour::Automatic),
            ..Set::default()
        }
        .into(),
    );
    assert_eq!(
        three(&edit),
        format!("{SCENE}<a:sp3d prstMaterial=\"metal\"></a:sp3d>")
    );
}

#[test]
fn the_last_part_taken_away_leaves_no_3_d_elements() {
    let mut edit = session(&format!("{SCENE}<a:sp3d><a:bevelT/></a:sp3d>"));
    apply(
        &mut edit,
        Set {
            bevel: Some(BevelChange::None),
            ..Set::default()
        }
        .into(),
    );
    assert_eq!(three(&edit), "");
}

#[test]
fn clearing_takes_the_3_d_away_and_undo_brings_it_back() {
    let mut edit = session(KEPT);
    apply(&mut edit, ThreeDChange::Clear);
    assert_eq!(three(&edit), "");
    edit.undo().unwrap();
    let slide: String = edit
        .changed_parts()
        .map(|(_, bytes)| String::from_utf8(bytes).unwrap())
        .collect();
    assert!(slide.is_empty() || slide.contains(KEPT), "{slide}");
}

#[test]
fn a_change_of_nothing_writes_nothing() {
    let mut edit = session("");
    apply(&mut edit, Set::default().into());
    assert_eq!(edit.changed_parts().count(), 0);
}

#[test]
fn values_outside_the_lists_and_ranges_are_refused() {
    let bad = [
        Set {
            bevel: Some(BevelChange::Preset {
                preset: "round".to_owned(),
                width: 6.0,
                height: 6.0,
            }),
            ..Set::default()
        },
        Set {
            bevel: Some(circle(-1.0, 6.0)),
            ..Set::default()
        },
        Set {
            depth: Some(f64::NAN),
            ..Set::default()
        },
        Set {
            material: Some("wood".to_owned()),
            ..Set::default()
        },
        Set {
            light: Some("legacyFlat1".to_owned()),
            ..Set::default()
        },
        Set {
            camera: Some(CameraChange {
                preset: "legacyPerspectiveFront".to_owned(),
                rotation: None,
                field_of_view: None,
            }),
            ..Set::default()
        },
        Set {
            camera: Some(CameraChange {
                preset: "perspectiveFront".to_owned(),
                rotation: None,
                field_of_view: Some(180.0),
            }),
            ..Set::default()
        },
    ];
    for set in bad {
        let mut edit = session("");
        let refused = edit.apply(Op::Object {
            slide: SLIDE,
            op: ObjectOp::SetThreeD {
                shapes: vec![2],
                change: set.into(),
            },
        });
        assert!(refused.is_err());
        assert_eq!(edit.changed_parts().count(), 0);
    }
}

#[test]
fn the_panel_is_told_what_the_shape_says() {
    let mut edit = session(
        "<a:scene3d><a:camera prst=\"perspectiveFront\" fov=\"2700000\">\
         <a:rot lat=\"600000\" lon=\"1200000\" rev=\"0\"/></a:camera>\
         <a:lightRig rig=\"balanced\" dir=\"t\"/></a:scene3d>\
         <a:sp3d extrusionH=\"381000\" prstMaterial=\"metal\"><a:bevelT w=\"63500\"/>\
         <a:extrusionClr><a:schemeClr val=\"accent1\"/></a:extrusionClr></a:sp3d>",
    );
    let details = edit
        .deck_mut()
        .object_details(SLIDE, 2)
        .unwrap()
        .three_d
        .unwrap();
    assert!(details.own);
    let bevel = details.bevel.unwrap();
    // The height it does not say is 6 points (20.1.5.3).
    assert_eq!(
        (bevel.preset.as_str(), bevel.width, bevel.height),
        ("circle", 5.0, 6.0)
    );
    assert!((details.depth - 30.0).abs() < 1e-9);
    assert_eq!(details.depth_colour.unwrap().theme, Some("accent1"));
    assert_eq!(details.material.as_deref(), Some("metal"));
    assert_eq!(details.light.as_deref(), Some("balanced"));
    let camera = details.camera.unwrap();
    assert_eq!(camera.preset, "perspectiveFront");
    assert_eq!(camera.rotation, Some([10.0, 20.0, 0.0]));
    assert_eq!(camera.field_of_view, Some(45.0));
}

/// The turn and field of view the panel is told the camera stands at.
fn stands(camera: &str) -> (Option<[f64; 3]>, Option<f64>) {
    let mut edit = session(&format!(
        "<a:scene3d>{camera}<a:lightRig rig=\"threePt\" dir=\"t\"/></a:scene3d>"
    ));
    let details = edit.deck_mut().object_details(SLIDE, 2).unwrap();
    let camera = details.three_d.unwrap().camera.unwrap();
    (camera.effective_rotation, camera.effective_field_of_view)
}

#[test]
fn a_preset_view_is_reported_with_the_angles_it_stands_for() {
    // The preset values are those measured from PowerPoint's own export
    // (`kernkraft-model3d/src/preset.rs`); a parallel preset has no field of
    // view, whatever the file says.
    assert_eq!(
        stands("<a:camera prst=\"isometricTopUp\" fov=\"2700000\"/>"),
        (Some([324.6, 314.7, 60.2]), None)
    );
    assert_eq!(
        stands("<a:camera prst=\"perspectiveAbove\"/>"),
        (Some([339.6, 0.0, 0.0]), Some(44.7))
    );
    // The camera's own field of view and turn come before the preset's.
    assert_eq!(
        stands(
            "<a:camera prst=\"perspectiveAbove\" fov=\"2700000\">\
             <a:rot lat=\"600000\" lon=\"1200000\" rev=\"0\"/></a:camera>"
        ),
        (Some([10.0, 20.0, 0.0]), Some(45.0))
    );
    // Not measured, so nothing is claimed for it.
    assert_eq!(
        stands("<a:camera prst=\"legacyPerspectiveFront\"/>"),
        (None, None)
    );
}

#[test]
fn a_flat_shape_reports_no_3_d() {
    assert_eq!(
        session("")
            .deck_mut()
            .object_details(SLIDE, 2)
            .unwrap()
            .three_d,
        None
    );
}

/// A placeholder whose layout gives it a bevel.
fn inheriting() -> EditSession {
    let ph = "<p:ph type=\"body\" idx=\"1\"/>";
    let layout = shape(
        2,
        ph,
        &format!(
            "{}{RED}{SCENE}<a:sp3d prstMaterial=\"metal\"><a:bevelT/></a:sp3d>",
            xfrm(100, 100, 100, 100)
        ),
        "",
    );
    let mut builder = Builder::new(vec![Slide::with(&shape(2, ph, RED, ""))]);
    builder.layout = layout;
    EditSession::new(builder.open())
}

#[test]
fn an_inherited_3_d_setting_is_kept_when_another_is_changed() {
    let mut edit = inheriting();
    apply(
        &mut edit,
        Set {
            depth: Some(1.0),
            ..Set::default()
        }
        .into(),
    );
    assert_eq!(
        three(&edit),
        format!("{SCENE}<a:sp3d prstMaterial=\"metal\" extrusionH=\"12700\"><a:bevelT/></a:sp3d>")
    );
}

#[test]
fn clearing_an_inherited_3_d_setting_writes_a_flat_one_over_it() {
    let mut edit = inheriting();
    assert!(
        !edit
            .deck_mut()
            .object_details(SLIDE, 2)
            .unwrap()
            .three_d
            .unwrap()
            .own
    );
    apply(&mut edit, ThreeDChange::Clear);
    assert_eq!(three(&edit), format!("{SCENE}<a:sp3d/>"));
}

#[test]
fn an_app_names_the_change_in_json() {
    let op: ObjectOp = serde_json::from_str(
        r#"{"type":"setThreeD","shapes":[2],"change":{"type":"set",
            "bevel":{"type":"preset","preset":"angle","width":4,"height":2},
            "depthColour":{"type":"colour","colour":{"theme":"accent2"}},
            "camera":{"preset":"isometricTopUp"}}}"#,
    )
    .unwrap();
    let mut edit = session("");
    edit.apply(Op::Object { slide: SLIDE, op }).unwrap();
    assert_eq!(
        three(&edit),
        "<a:scene3d><a:camera prst=\"isometricTopUp\"/><a:lightRig rig=\"threePt\" dir=\"t\"/></a:scene3d>\
         <a:sp3d><a:bevelT w=\"50800\" h=\"25400\" prst=\"angle\"/>\
         <a:extrusionClr><a:schemeClr val=\"accent2\"/></a:extrusionClr></a:sp3d>"
    );
    let cleared: ObjectOp =
        serde_json::from_str(r#"{"type":"setThreeD","shapes":[2],"change":{"type":"clear"}}"#)
            .unwrap();
    edit.apply(Op::Object {
        slide: SLIDE,
        op: cleared,
    })
    .unwrap();
    assert_eq!(three(&edit), "");
}
