// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A shape's 3-D settings, edited: `a:scene3d` (ECMA-376 Part 1, 20.1.4.1.26)
//! and `a:sp3d` (20.1.5.12). A setting that is not named stays as the file has
//! it, and so does what is not offered: a contour, a bottom bevel, how the
//! light is turned and extensions.

use kernkraft_opc::{NodeId, XmlDoc};

use super::{emu, paint, Tree, ANGLE_UNITS};
use crate::draw::depth;
use crate::edit::ColourChoice;
use crate::xml::{self, EMU_PER_POINT};
use crate::PptxError;

/// `ST_PositiveCoordinate`'s largest value (20.1.10.42), in EMU.
const LARGEST_LENGTH: f64 = 27_273_042_316_900.0;
/// Degrees: a field of view is at most this (`ST_FOVAngle`, 20.1.10.26).
const HALF_TURN: f64 = 180.0;
/// The children of `sp3d`, in their order (20.1.5.12).
const SOLID_ORDER: &[&[&str]] = &[
    &["bevelT"],
    &["bevelB"],
    &["extrusionClr"],
    &["contourClr"],
    &["extLst"],
];
/// The children of `scene3d`, in their order (20.1.4.1.26).
const SCENE_ORDER: &[&[&str]] = &[&["camera"], &["lightRig"], &["backdrop"], &["extLst"]];
/// The camera and light PowerPoint writes where a shape is given depth or a
/// bevel and says neither: straight on, three points from above.
const PLAIN_CAMERA: &str = "orthographicFront";
const PLAIN_RIG: &str = "threePt";
const PLAIN_DIRECTION: &str = "t";

#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum ThreeDChange {
    /// No 3-D at all: the object stands flat.
    Clear,
    /// Changes what is named and nothing else.
    Set {
        /// The top bevel.
        bevel: Option<BevelChange>,
        /// Points from the front face to the back; 0 is none.
        depth: Option<f64>,
        /// The colour of the walls.
        depth_colour: Option<DepthColour>,
        /// An `ST_PresetMaterialType` such as `metal`.
        material: Option<String>,
        camera: Option<CameraChange>,
        /// An `ST_LightRigType` such as `balanced`.
        light: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum BevelChange {
    None,
    /// An `ST_BevelPresetType` such as `circle`, its width and height in
    /// points.
    Preset {
        preset: String,
        width: f64,
        height: f64,
    },
}

#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum DepthColour {
    /// Takes the outline's colour, as a shape that says none does.
    Automatic,
    Colour {
        colour: ColourChoice,
    },
}

#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct CameraChange {
    /// An `ST_PresetCameraType` such as `isometricTopUp`.
    pub preset: String,
    /// Degrees of latitude, longitude and revolution in place of the preset's.
    pub rotation: Option<[f64; 3]>,
    /// Degrees, for a perspective; the preset's where none.
    pub field_of_view: Option<f64>,
}

/// The `scene3d` and `sp3d` an object takes from its placeholder, where it has
/// none of its own.
#[derive(Default)]
pub struct Inherited {
    pub scene: Option<(XmlDoc, NodeId)>,
    pub solid: Option<(XmlDoc, NodeId)>,
}

fn refused(what: &str, value: impl std::fmt::Display) -> PptxError {
    PptxError::BadValue(format!("{what} {value}"))
}

fn length(points: f64) -> Result<i64, PptxError> {
    if points.is_finite() && points >= 0.0 && points * EMU_PER_POINT <= LARGEST_LENGTH {
        Ok(emu(points))
    } else {
        Err(refused("a length of", points))
    }
}

fn angle(degrees: f64) -> Result<i64, PptxError> {
    if !degrees.is_finite() {
        return Err(refused("an angle of", degrees));
    }
    let turn = (360.0 * ANGLE_UNITS).round() as i64;
    Ok((degrees.rem_euclid(360.0) * ANGLE_UNITS).round() as i64 % turn)
}

impl ThreeDChange {
    /// Refuses a value the format or the drawing has no name or room for,
    /// before anything is changed.
    pub(super) fn check(&self) -> Result<(), PptxError> {
        let ThreeDChange::Set {
            bevel,
            depth: deep,
            depth_colour,
            material,
            camera,
            light,
        } = self
        else {
            return Ok(());
        };
        if let Some(BevelChange::Preset {
            preset,
            width,
            height,
        }) = bevel
        {
            depth::bevel(preset).ok_or_else(|| refused("a bevel named", preset))?;
            length(*width)?;
            length(*height)?;
        }
        if let Some(points) = deep {
            length(*points)?;
        }
        if let Some(DepthColour::Colour { colour }) = depth_colour {
            paint::colour(colour, 0.0)?;
        }
        if let Some(name) = material {
            depth::material(name).ok_or_else(|| refused("a material named", name))?;
        }
        if let Some(camera) = camera {
            depth::preset(&camera.preset)
                .ok_or_else(|| refused("a camera named", &camera.preset))?;
            for degrees in camera.rotation.iter().flatten() {
                angle(*degrees)?;
            }
            if let Some(view) = camera.field_of_view {
                if !(view > 0.0 && view < HALF_TURN) {
                    return Err(refused("a field of view of", view));
                }
            }
        }
        if let Some(name) = light {
            depth::rig(name).ok_or_else(|| refused("a light named", name))?;
        }
        Ok(())
    }
}

impl Tree<'_> {
    fn element(&mut self, name: &str, attributes: &[(&str, &str)]) -> Result<NodeId, PptxError> {
        let node = self.build_one(&format!("<a:{name}/>"))?;
        for (local, value) in attributes {
            self.set(node, local, value)?;
        }
        Ok(node)
    }

    /// The object's own `name`, else a copy of the one it inherits.
    fn own_or_inherited(
        &mut self,
        properties: NodeId,
        name: &str,
        inherited: Option<&(XmlDoc, NodeId)>,
    ) -> Result<Option<NodeId>, PptxError> {
        if let Some(own) = xml::a_child(self.doc, properties, name) {
            return Ok(Some(own));
        }
        let Some((from, node)) = inherited else {
            return Ok(None);
        };
        let copy = self.doc.import(from, *node);
        self.put(properties, paint::SHAPE_ORDER, name, Some(copy))?;
        Ok(Some(copy))
    }

    /// Built as one, so that its parts take the slide's own namespace.
    fn plain_scene(&mut self) -> Result<NodeId, PptxError> {
        self.build_one(&format!(
            "<a:scene3d><a:camera prst=\"{PLAIN_CAMERA}\"/>\
             <a:lightRig rig=\"{PLAIN_RIG}\" dir=\"{PLAIN_DIRECTION}\"/></a:scene3d>"
        ))
    }

    /// Whether the object's own scene says what no scene does.
    fn is_plain(&self, scene: NodeId) -> bool {
        let doc = &*self.doc;
        doc.children(scene).all(|child| {
            let is = |name, value| xml::attr(doc, child, name) == Some(value);
            doc.children(child).next().is_none()
                && match xml::local(doc, child) {
                    "camera" => {
                        is("prst", PLAIN_CAMERA)
                            && xml::attr(doc, child, "fov").is_none()
                            && xml::attr(doc, child, "zoom").is_none()
                    }
                    "lightRig" => is("rig", PLAIN_RIG) && is("dir", PLAIN_DIRECTION),
                    _ => false,
                }
        })
    }

    /// Whether an `sp3d` says nothing.
    fn says_nothing(&self, solid: NodeId) -> bool {
        self.doc.children(solid).next().is_none()
            && ["z", "extrusionH", "contourW", "prstMaterial"]
                .iter()
                .all(|name| xml::attr(self.doc, solid, name).is_none())
    }

    /// Makes `change` on the shape properties `properties`, and says whether
    /// anything was written.
    pub(super) fn three_d(
        &mut self,
        properties: NodeId,
        change: &ThreeDChange,
        inherited: &Inherited,
    ) -> Result<bool, PptxError> {
        match change {
            ThreeDChange::Clear => self.clear_three_d(properties, inherited),
            ThreeDChange::Set {
                bevel,
                depth,
                depth_colour,
                material,
                camera,
                light,
            } => {
                let solid_named = bevel.is_some()
                    || depth.is_some()
                    || depth_colour.is_some()
                    || material.is_some();
                let scene_named = camera.is_some() || light.is_some();
                if !solid_named && !scene_named {
                    return Ok(false);
                }
                let had =
                    |tree: &Tree<'_>, name| xml::a_child(tree.doc, properties, name).is_some();
                let had_any = had(self, "scene3d") || had(self, "sp3d");
                let mut solid =
                    self.own_or_inherited(properties, "sp3d", inherited.solid.as_ref())?;
                if solid_named {
                    let node = match solid {
                        Some(node) => node,
                        None => {
                            let node = self.element("sp3d", &[])?;
                            self.put(properties, paint::SHAPE_ORDER, "sp3d", Some(node))?;
                            node
                        }
                    };
                    self.solid(node, bevel, *depth, depth_colour, material.as_deref())?;
                    solid = Some(node);
                    // A solid that says nothing stands only to cover the one
                    // inherited.
                    if self.says_nothing(node) && inherited.solid.is_none() {
                        self.doc.remove(node)?;
                        solid = None;
                    }
                }
                let mut scene =
                    self.own_or_inherited(properties, "scene3d", inherited.scene.as_ref())?;
                if scene.is_none() && (scene_named || solid.is_some()) {
                    let node = self.plain_scene()?;
                    self.put(properties, paint::SHAPE_ORDER, "scene3d", Some(node))?;
                    scene = Some(node);
                }
                if let Some(scene) = scene {
                    self.scene(scene, camera.as_ref(), light.as_deref())?;
                    let needless =
                        solid.is_none() && inherited.scene.is_none() && self.is_plain(scene);
                    if needless {
                        self.doc.remove(scene)?;
                    }
                }
                Ok(had_any || had(self, "scene3d") || had(self, "sp3d"))
            }
        }
    }

    fn clear_three_d(
        &mut self,
        properties: NodeId,
        inherited: &Inherited,
    ) -> Result<bool, PptxError> {
        let own: Vec<NodeId> = ["scene3d", "sp3d"]
            .iter()
            .filter_map(|name| xml::a_child(self.doc, properties, name))
            .collect();
        let mut written = !own.is_empty();
        for node in own {
            self.doc.remove(node)?;
        }
        if inherited.scene.is_some() {
            let scene = self.plain_scene()?;
            self.put(properties, paint::SHAPE_ORDER, "scene3d", Some(scene))?;
            written = true;
        }
        if inherited.solid.is_some() {
            let solid = self.element("sp3d", &[])?;
            self.put(properties, paint::SHAPE_ORDER, "sp3d", Some(solid))?;
            written = true;
        }
        Ok(written)
    }

    fn solid(
        &mut self,
        solid: NodeId,
        bevel: &Option<BevelChange>,
        depth: Option<f64>,
        depth_colour: &Option<DepthColour>,
        material: Option<&str>,
    ) -> Result<(), PptxError> {
        match depth {
            Some(points) if points > 0.0 => {
                self.set(solid, "extrusionH", length(points)?.to_string())?;
            }
            Some(_) => self.doc.remove_attr(solid, None, "extrusionH"),
            None => {}
        }
        if let Some(name) = material {
            self.set(solid, "prstMaterial", name)?;
        }
        if let Some(bevel) = bevel {
            let node = match bevel {
                BevelChange::None => None,
                BevelChange::Preset {
                    preset,
                    width,
                    height,
                } => {
                    let (width, height) =
                        (length(*width)?.to_string(), length(*height)?.to_string());
                    let attributes = [("w", &*width), ("h", &*height), ("prst", preset)];
                    Some(self.element("bevelT", &attributes)?)
                }
            };
            self.put(solid, SOLID_ORDER, "bevelT", node)?;
        }
        if let Some(colour) = depth_colour {
            let node = match colour {
                DepthColour::Automatic => None,
                DepthColour::Colour { colour } => Some(self.build_one(&format!(
                    "<a:extrusionClr>{}</a:extrusionClr>",
                    paint::colour(colour, 0.0)?
                ))?),
            };
            self.put(solid, SOLID_ORDER, "extrusionClr", node)?;
        }
        Ok(())
    }

    fn scene(
        &mut self,
        scene: NodeId,
        camera: Option<&CameraChange>,
        light: Option<&str>,
    ) -> Result<(), PptxError> {
        if let Some(camera) = camera {
            let node = match xml::a_child(self.doc, scene, "camera") {
                Some(node) => node,
                None => {
                    let node = self.element("camera", &[])?;
                    self.put(scene, SCENE_ORDER, "camera", Some(node))?;
                    node
                }
            };
            self.set(node, "prst", &camera.preset)?;
            match camera.field_of_view {
                Some(view) => self.set(node, "fov", angle(view)?.to_string())?,
                None => self.doc.remove_attr(node, None, "fov"),
            }
            if let Some(old) = xml::a_child(self.doc, node, "rot") {
                self.doc.remove(old)?;
            }
            if let Some([lat, lon, rev]) = camera.rotation {
                let turns = [angle(lat)?, angle(lon)?, angle(rev)?].map(|v| v.to_string());
                let attributes = [
                    ("lat", &*turns[0]),
                    ("lon", &*turns[1]),
                    ("rev", &*turns[2]),
                ];
                let rot = self.element("rot", &attributes)?;
                self.append(node, rot)?;
            }
        }
        if let Some(rig) = light {
            let node = match xml::a_child(self.doc, scene, "lightRig") {
                Some(node) => node,
                None => {
                    let node =
                        self.element("lightRig", &[("rig", rig), ("dir", PLAIN_DIRECTION)])?;
                    self.put(scene, SCENE_ORDER, "lightRig", Some(node))?;
                    node
                }
            };
            self.set(node, "rig", rig)?;
        }
        Ok(())
    }
}
