// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Putting a 3-D model on a slide and turning it. A change of view also
//! paints the stored picture again and fits the frame to what the model now
//! covers, so that a program that does not read models shows the same view.
//!
//! A new model is set up as PowerPoint sets one up: a metre across its
//! largest side, turning about its middle, seen from where its box's corners
//! fit a 45 degree field of view, under one ambient and three point lights.

use std::cell::RefCell;
use std::io::Cursor;

use image::{ImageFormat, RgbaImage};
use kernkraft_drawing::Frame;
use kernkraft_model3d::{read_glb, Affine, Model, ModelLimits};
use kernkraft_opc::{Name, NodeId, Relationship, Target, XmlDoc};
use kernkraft_scene::{Bitmap, Rect};

use super::objects::{plain_frame, Tree};
use super::{Changed, Drafts, EditSession};
use crate::deck::{Part, SlideId};
use crate::draw::model3d::{picture_of, size_of, LONGEST_SIDE, PIXELS_PER_POINT};
use crate::model3d::{ModelFrame, ANGLE_UNITS, EMU_PER_METRE, NAMESPACE};
use crate::shapes::{self, ShapeKind};
use crate::xml::{self, EMU_PER_POINT};
use crate::PptxError;

/// The relationship from a slide to a model's part.
const MODEL_RELATIONSHIP: &str =
    "http://schemas.microsoft.com/office/2017/06/relationships/model3d";
const MODEL_CONTENT: &str = "model/gltf-binary";
const COMPATIBILITY: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";
/// Half the field of view of a new model's camera, in degrees.
const HALF_FIELD: f64 = 22.5;
/// `meterPerModelUnit` is written as a ratio over this, as PowerPoint does; a
/// model too large for it takes the finer one.
const RATIO: f64 = 1e6;
const FINE_RATIO: f64 = 1e12;
/// The least numerator a ratio is written with.
const LEAST_NUMERATOR: f64 = 1e3;
/// The lights PowerPoint gives a model it inserts.
const LIGHTS: &str = "<am3d:ambientLight><am3d:clr><a:scrgbClr r=\"50000\" g=\"50000\" b=\"50000\"/></am3d:clr>\
    <am3d:illuminance n=\"500000\" d=\"1000000\"/></am3d:ambientLight>\
    <am3d:ptLight rad=\"0\"><am3d:clr><a:scrgbClr r=\"100000\" g=\"75000\" b=\"50000\"/></am3d:clr>\
    <am3d:intensity n=\"9765625\" d=\"1000000\"/><am3d:pos x=\"21959998\" y=\"70920001\" z=\"16344003\"/></am3d:ptLight>\
    <am3d:ptLight rad=\"0\"><am3d:clr><a:scrgbClr r=\"40000\" g=\"60000\" b=\"95000\"/></am3d:clr>\
    <am3d:intensity n=\"12250000\" d=\"1000000\"/><am3d:pos x=\"-37964106\" y=\"51130435\" z=\"57631972\"/></am3d:ptLight>\
    <am3d:ptLight rad=\"0\"><am3d:clr><a:scrgbClr r=\"86837\" g=\"72700\" b=\"100000\"/></am3d:clr>\
    <am3d:intensity n=\"3125000\" d=\"1000000\"/><am3d:pos x=\"-37739122\" y=\"58056624\" z=\"-34769649\"/></am3d:ptLight>";

/// The frame of a model inside alternate content, and the picture that stands
/// for it.
pub(super) fn wrapped_model(doc: &XmlDoc, node: NodeId) -> Option<(NodeId, Option<NodeId>)> {
    if doc.name(node).local != "AlternateContent" {
        return None;
    }
    let child = |of: NodeId, name: &str| doc.children(of).find(|&c| doc.name(c).local == name);
    let frame = child(child(node, "Choice")?, "graphicFrame")?;
    let data =
        xml::a_child(doc, frame, "graphic").and_then(|g| xml::a_child(doc, g, "graphicData"))?;
    xml::attr(doc, data, "uri").filter(|&u| u == NAMESPACE)?;
    let fallback = child(node, "Fallback").and_then(|f| doc.children(f).next());
    Some((frame, fallback))
}

/// The `am3d:model3d` element of a model's frame.
fn element(doc: &XmlDoc, frame: NodeId) -> Option<NodeId> {
    let data =
        xml::a_child(doc, frame, "graphic").and_then(|g| xml::a_child(doc, g, "graphicData"))?;
    doc.children(data)
        .find(|&c| xml::local(doc, c) == "model3d")
}

fn child(doc: &XmlDoc, node: NodeId, name: &str) -> Option<NodeId> {
    doc.children(node).find(|&c| xml::local(doc, c) == name)
}

/// The model frame `shape` shows on `slide`, with its element and the top
/// level shape it is in.
fn model_of(slide: &Part, shape: u32) -> Result<(NodeId, u32), PptxError> {
    let doc = &slide.doc;
    let tree = shapes::tree(doc).ok_or(PptxError::NoShape(shape))?;
    let (node, top) = shapes::find_shown(doc, tree, shape).ok_or(PptxError::NoShape(shape))?;
    let node = element(doc, node)
        .ok_or_else(|| PptxError::Unsupported("a shape that is not a 3-D model".to_owned()))?;
    Ok((node, top))
}

fn emu(points: f64) -> i64 {
    (points * EMU_PER_POINT).round() as i64
}

fn metres(value: f64) -> i64 {
    (value * EMU_PER_METRE).round() as i64
}

/// The turns about x, y and z, in degrees, of the rotation in `m` (made as
/// z after y after x).
pub(crate) fn turns_of(m: &Affine) -> [f64; 3] {
    let r = m.0;
    let y = (-r[2][0]).clamp(-1.0, 1.0).asin();
    let (x, z) = if r[2][0].abs() < 1.0 - 1e-9 {
        (r[2][1].atan2(r[2][2]), r[1][0].atan2(r[0][0]))
    } else {
        // Looking straight along y, x and z turn about one line.
        ((-r[1][2]).atan2(r[1][1]), 0.0)
    };
    [x, y, z].map(|a| a.to_degrees().rem_euclid(360.0))
}

/// The turns after a drag: `about_up` degrees about the screen's vertical,
/// then `about_right` about its horizontal.
pub(crate) fn dragged(turns: [f64; 3], about_up: f64, about_right: f64) -> [f64; 3] {
    turns_of(
        &ModelFrame::turning([about_right, 0.0, 0.0])
            .after(&ModelFrame::turning([0.0, about_up, 0.0]))
            .after(&ModelFrame::turning(turns)),
    )
}

/// The size a model's stored picture has, PNG encoded.
pub(super) fn stored_picture(picture: Bitmap) -> Result<Vec<u8>, PptxError> {
    let image = RgbaImage::from_raw(picture.width, picture.height, picture.rgba)
        .ok_or_else(|| PptxError::BadValue("the model's picture".to_owned()))?;
    let mut out = Cursor::new(Vec::new());
    image
        .write_to(&mut out, ImageFormat::Png)
        .map_err(|e| PptxError::BadValue(format!("the model's picture: {e}")))?;
    Ok(out.into_inner())
}

fn unreadable(e: kernkraft_model3d::Error) -> PptxError {
    PptxError::BadValue(e.to_string())
}

fn paint(model: &Model, frame: &ModelFrame, size: (f64, f64)) -> Result<Vec<u8>, PptxError> {
    let picture =
        picture_of(model, frame, size, PIXELS_PER_POINT, LONGEST_SIDE, None).map_err(unreadable)?;
    stored_picture(picture)
}

/// How a new model is set up, from the box of its rest pose.
struct Setup {
    /// `meterPerModelUnit`.
    ratio: (u64, u64),
    /// `preTrans` and the camera's distance, in EMU.
    middle: [i64; 3],
    distance: i64,
}

impl Setup {
    fn new(model: &Model) -> Result<Setup, PptxError> {
        let (low, high) = model
            .pose(None)
            .bounds()
            .ok_or_else(|| PptxError::BadValue("the model has nothing to show".to_owned()))?;
        let size = high - low;
        let largest = size.x.max(size.y).max(size.z);
        if !(largest > 0.0 && largest.is_finite()) {
            return Err(PptxError::BadValue("the model has no size".to_owned()));
        }
        let mut over = RATIO;
        if RATIO / largest < LEAST_NUMERATOR {
            over = FINE_RATIO;
        }
        let numerator = (over / largest).round().max(1.0);
        let unit = numerator / over;
        let middle = (low + high) * (-0.5 * unit);
        let reach = size.dot(size).sqrt() * unit / 2.0;
        Ok(Setup {
            ratio: (numerator as u64, over as u64),
            middle: [metres(middle.x), metres(middle.y), metres(middle.z)],
            distance: metres(reach / HALF_FIELD.to_radians().sin()),
        })
    }

    fn element(&self, model: &str, picture: &str, viewport: i64, extent: (i64, i64)) -> String {
        let (n, d) = self.ratio;
        let [x, y, z] = self.middle;
        let version = env!("CARGO_PKG_VERSION");
        format!(
            "<am3d:model3d r:embed=\"{model}\"><am3d:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{}\" cy=\"{}\"/></a:xfrm>\
             <a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></am3d:spPr>\
             <am3d:camera><am3d:pos x=\"0\" y=\"0\" z=\"{}\"/><am3d:up dx=\"0\" dy=\"{up}\" dz=\"0\"/>\
             <am3d:lookAt x=\"0\" y=\"0\" z=\"0\"/><am3d:perspective fov=\"{}\"/></am3d:camera>\
             <am3d:trans><am3d:meterPerModelUnit n=\"{n}\" d=\"{d}\"/><am3d:preTrans dx=\"{x}\" dy=\"{y}\" dz=\"{z}\"/>\
             <am3d:scale><am3d:sx n=\"1000000\" d=\"1000000\"/><am3d:sy n=\"1000000\" d=\"1000000\"/><am3d:sz n=\"1000000\" d=\"1000000\"/></am3d:scale>\
             <am3d:rot/><am3d:postTrans dx=\"0\" dy=\"0\" dz=\"0\"/></am3d:trans>\
             <am3d:raster rName=\"Kern\" rVer=\"{version}\"><am3d:blip r:embed=\"{picture}\"/></am3d:raster>\
             <am3d:objViewport viewportSz=\"{viewport}\"/>{LIGHTS}</am3d:model3d>",
            extent.0,
            extent.1,
            self.distance,
            (2.0 * HALF_FIELD * ANGLE_UNITS) as i64,
            up = metres(1.0),
        )
    }
}

/// The alternate content of a new model's frame and the picture that stands
/// for it.
fn frame_xml(id: u32, name: &str, element: &str, picture: &str) -> String {
    format!(
        "<mc:AlternateContent xmlns:mc=\"{COMPATIBILITY}\"><mc:Choice xmlns:am3d=\"{NAMESPACE}\" Requires=\"am3d\">\
         <p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"{id}\" name=\"{name}\"/>\
         <p:cNvGraphicFramePr><a:graphicFrameLocks noChangeAspect=\"1\"/></p:cNvGraphicFramePr><p:nvPr/></p:nvGraphicFramePr>\
         <p:xfrm/><a:graphic><a:graphicData uri=\"{NAMESPACE}\">{element}</a:graphicData></a:graphic></p:graphicFrame>\
         </mc:Choice><mc:Fallback><p:pic><p:nvPicPr><p:cNvPr id=\"{id}\" name=\"{name}\"/>\
         <p:cNvPicPr><a:picLocks noGrp=\"1\" noRot=\"1\" noChangeAspect=\"1\" noMove=\"1\" noResize=\"1\" noEditPoints=\"1\" \
         noAdjustHandles=\"1\" noChangeArrowheads=\"1\" noChangeShapeType=\"1\" noCrop=\"1\"/></p:cNvPicPr><p:nvPr/></p:nvPicPr>\
         <p:blipFill><a:blip r:embed=\"{picture}\"/><a:stretch><a:fillRect/></a:stretch></p:blipFill>\
         <p:spPr><a:xfrm/><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr></p:pic></mc:Fallback></mc:AlternateContent>"
    )
}

/// Whether anything in `doc` still names the relationship `id`.
fn names(doc: &XmlDoc, node: NodeId, id: &str) -> bool {
    ["embed", "link", "id"]
        .iter()
        .any(|name| xml::related(doc, node, name) == Some(id))
        || doc.children(node).any(|c| names(doc, c, id))
}

impl Tree<'_> {
    /// Keeps the stored size of the model itself, and its viewport, with its
    /// frame.
    pub(super) fn follow_model(
        &mut self,
        choice: NodeId,
        before: Option<Frame>,
        after: Frame,
    ) -> Result<(), PptxError> {
        let Some(model) = element(self.doc, choice) else {
            return Ok(());
        };
        if let Some(extent) = child(self.doc, model, "spPr")
            .and_then(|p| xml::a_child(self.doc, p, "xfrm"))
            .and_then(|x| xml::a_child(self.doc, x, "ext"))
        {
            self.set(extent, "cx", emu(after.rect.width).max(0))?;
            self.set(extent, "cy", emu(after.rect.height).max(0))?;
        }
        let Some(before) = before.filter(|b| b.rect.width > 0.0 && b.rect.height > 0.0) else {
            return Ok(());
        };
        let grown =
            (after.rect.width / before.rect.width * after.rect.height / before.rect.height).sqrt();
        if (grown - 1.0).abs() < 1e-9 || !grown.is_finite() {
            return Ok(());
        }
        if let Some(viewport) = child(self.doc, model, "objViewport") {
            if let Some(size) = xml::number::<i64>(self.doc, viewport, "viewportSz") {
                self.set(viewport, "viewportSz", (size as f64 * grown).round() as i64)?;
            }
        }
        Ok(())
    }
}

impl EditSession {
    /// What a model's element says, its colours under the slide's theme.
    fn read_model(
        &mut self,
        slide: SlideId,
        doc: &XmlDoc,
        element: NodeId,
    ) -> Result<ModelFrame, PptxError> {
        let problems = RefCell::new(Vec::new());
        self.deck
            .with_canvas(slide, &problems, |canvas, _| {
                Ok(ModelFrame::read(doc, element, canvas.palette())?)
            })?
            .ok_or_else(|| PptxError::BadValue("the model names no model or camera".to_owned()))
    }

    /// Puts the model in `data` on the slide, as large as fits in `at` and in
    /// its middle.
    pub(super) fn insert_model(
        &mut self,
        drafts: &mut Drafts,
        changed: &mut Changed,
        slide: SlideId,
        data: &[u8],
        at: Rect,
    ) -> Result<(), PptxError> {
        if !(at.width > 0.0 && at.height > 0.0) {
            return Err(PptxError::BadValue("the model's box is empty".to_owned()));
        }
        let model = read_glb(data, &ModelLimits::default()).map_err(unreadable)?;
        let setup = Setup::new(&model)?;
        // The setup read back, with a viewport of one point, says how large a
        // share of it the model covers.
        let probe = frame_xml(
            0,
            "",
            &setup.element("rId1", "rId2", emu(1.0), (0, 0)),
            "rId2",
        );
        let frame = {
            let doc = XmlDoc::parse(
                format!("<w xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">{probe}</w>").into_bytes().into(),
                &Default::default(),
            )?;
            let held = doc
                .children(doc.root())
                .next()
                .and_then(|n| wrapped_model(&doc, n))
                .and_then(|w| element(&doc, w.0))
                .ok_or(PptxError::BadPosition)?;
            self.read_model(slide, &doc, held)?
        };
        let (wide, tall) = size_of(&model, &frame, 1.0)
            .ok_or_else(|| PptxError::BadValue("the model cannot be seen".to_owned()))?;
        let viewport = (at.width / wide).min(at.height / tall);
        let size = (wide * viewport, tall * viewport);
        let frame = ModelFrame {
            viewport: Some(viewport),
            ..frame
        };
        let picture = self
            .deck
            .add_media(&paint(&model, &frame, size)?, "png", "image/png")?;
        let part_name = self.deck.add_part("model3d", data, "glb", MODEL_CONTENT)?;
        let name = self.deck.slide_part(slide)?.clone();
        let part = self.draft_part(drafts, &name)?;
        let base = super::RELATIONSHIPS[usize::from(xml::is_strict(&part.doc))];
        let model_rel = super::relate(part, MODEL_RELATIONSHIP.to_owned(), Target::Part(part_name));
        let picture_rel = super::relate(part, format!("{base}/image"), Target::Part(picture));
        let element = setup.element(
            &model_rel,
            &picture_rel,
            emu(viewport),
            (emu(size.0), emu(size.1)),
        );
        let place = Rect {
            x: at.x + (at.width - size.0) / 2.0,
            y: at.y + (at.height - size.1) / 2.0,
            width: size.0,
            height: size.1,
        };
        let mut made = 0;
        self.on_tree(drafts, changed, slide, |tree| {
            let (id, name) = tree.next("3D Model");
            let node = tree.build_one(&frame_xml(id, &name, &element, &picture_rel))?;
            tree.add(node, ShapeKind::Frame, plain_frame(place))?;
            made = id;
            Ok(vec![id])
        })?;
        changed.shapes.push(made);
        Ok(())
    }

    /// Turns the model `shape` of `slide` as `turn` says from how it stands,
    /// paints its stored picture again and fits its frame about the same
    /// middle.
    pub(super) fn turn_model(
        &mut self,
        drafts: &mut Drafts,
        changed: &mut Changed,
        slide: SlideId,
        shape: u32,
        turn: impl FnOnce([f64; 3]) -> [f64; 3],
    ) -> Result<(), PptxError> {
        let name = self.deck.slide_part(slide)?.clone();
        let (frame, model_name) = {
            let part = self.draft_part(drafts, &name)?;
            let (node, _) = model_of(part, shape)?;
            let frame = self.read_model(slide, &part.doc, node)?;
            let target = part
                .target(&frame.model)
                .cloned()
                .ok_or_else(|| PptxError::BadValue("the model's part is missing".to_owned()))?;
            (frame, target)
        };
        let bytes = self.deck.package.part(&model_name)?.into_owned();
        let model = read_glb(&bytes, &ModelLimits::default()).map_err(unreadable)?;
        let frame = ModelFrame {
            turns: turn(frame.turns),
            ..frame
        };
        if frame.turns.iter().any(|t| !t.is_finite()) {
            return Err(PptxError::BadValue("a turn is not a number".to_owned()));
        }
        // What stands now, for the frame's middle and a window's height.
        let mut before = None;
        self.on_tree(drafts, changed, slide, |tree| {
            let found = tree.find(shape)?;
            before = Some((tree.local(&found)?, found.top));
            Ok(Vec::new())
        })?;
        let (held, top) = before.ok_or(PptxError::NoShape(shape))?;
        let size = match frame.viewport {
            Some(_) => size_of(&model, &frame, held.rect.height)
                .ok_or_else(|| PptxError::BadValue("the model cannot be seen".to_owned()))?,
            // A window keeps its size.
            None => (held.rect.width, held.rect.height),
        };
        let picture = self
            .deck
            .add_media(&paint(&model, &frame, size)?, "png", "image/png")?;
        let part = self.draft_part(drafts, &name)?;
        let base = super::RELATIONSHIPS[usize::from(xml::is_strict(&part.doc))];
        let new_rel = super::relate(part, format!("{base}/image"), Target::Part(picture));
        let after = Frame {
            rect: Rect {
                x: held.rect.x + (held.rect.width - size.0) / 2.0,
                y: held.rect.y + (held.rect.height - size.1) / 2.0,
                width: size.0,
                height: size.1,
            },
            ..held
        };
        let old_rel = frame.picture.clone();
        self.on_tree(drafts, changed, slide, |tree| {
            let found = tree.find(shape)?;
            let (choice, fallback) =
                wrapped_model(tree.doc, found.shape.node).ok_or_else(|| {
                    PptxError::Unsupported("a model outside alternate content".to_owned())
                })?;
            tree.write_frame(found.shape.node, ShapeKind::Frame, after)?;
            let element = element(tree.doc, choice).ok_or(PptxError::BadPosition)?;
            tree.set_turns(element, frame.turns)?;
            // The window of a new size would scale the viewport; a turn keeps
            // it.
            if let (Some(view), Some(viewport)) =
                (child(tree.doc, element, "objViewport"), frame.viewport)
            {
                tree.set(view, "viewportSz", emu(viewport))?;
            }
            tree.repaint(element, fallback, &new_rel)?;
            Ok(vec![top])
        })?;
        let part = self.draft_part(drafts, &name)?;
        if let Some(old) = old_rel.filter(|old| *old != new_rel) {
            if !names(&part.doc, part.doc.root(), &old) {
                part.rels.retain(|r: &Relationship| r.id != old);
            }
        }
        Ok(())
    }
}

impl Tree<'_> {
    fn set_turns(&mut self, model: NodeId, turns: [f64; 3]) -> Result<(), PptxError> {
        let trans = child(self.doc, model, "trans").ok_or(PptxError::BadPosition)?;
        let rot = match child(self.doc, trans, "rot") {
            Some(rot) => rot,
            None => {
                let rot = self.build_one(&format!("<am3d:rot xmlns:am3d=\"{NAMESPACE}\"/>"))?;
                // `rot` comes before `postTrans` and `extLst` (CT_Model3DTransform).
                let at = self
                    .doc
                    .children(trans)
                    .position(|c| matches!(xml::local(self.doc, c), "postTrans" | "extLst"))
                    .unwrap_or_else(|| self.doc.children(trans).count());
                self.doc.insert(trans, at, rot)?;
                rot
            }
        };
        for (name, turn) in ["ax", "ay", "az"].into_iter().zip(turns) {
            let value =
                (turn.rem_euclid(360.0) * ANGLE_UNITS).round() as i64 % (360 * ANGLE_UNITS as i64);
            if value == 0 {
                self.doc.remove_attr(rot, None, name);
            } else {
                self.set(rot, name, value)?;
            }
        }
        Ok(())
    }

    /// Points the model's stored picture, and what stands for it, at the
    /// relationship `picture`.
    fn repaint(
        &mut self,
        model: NodeId,
        fallback: Option<NodeId>,
        picture: &str,
    ) -> Result<(), PptxError> {
        let mut blips = Vec::new();
        if let Some(raster) = child(self.doc, model, "raster") {
            self.set(raster, "rName", "Kern")?;
            self.set(raster, "rVer", env!("CARGO_PKG_VERSION"))?;
            blips.extend(child(self.doc, raster, "blip"));
        }
        blips.extend(
            fallback
                .and_then(|f| child(self.doc, f, "blipFill"))
                .and_then(|b| xml::a_child(self.doc, b, "blip")),
        );
        let relationships = super::RELATIONSHIPS[usize::from(xml::is_strict(self.doc))];
        for blip in blips {
            let name = Name {
                namespace: Some(relationships),
                prefix: "r",
                local: "embed",
            };
            self.doc.set_attr(blip, name, picture)?;
        }
        Ok(())
    }
}
