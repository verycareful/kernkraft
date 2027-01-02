// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A 3-D model on a slide: `am3d:model3d` ([MS-ODRAWXML] 2.31), a graphic
//! frame inside alternate content whose fallback is a picture of it.
//!
//! The model's units become metres by `meterPerModelUnit`, then `preTrans`,
//! the scale, the turns about x, y and z in that order, and `postTrans` are
//! made; lengths are EMU, of which a metre holds 36 000 000. The frame is the
//! size of what the model covers, with what the camera looks at in its
//! middle, and `viewportSz` is the side of the square that holds the camera's
//! vertical field of view. The order of the turns and the framing were
//! measured from PowerPoint's export, which they match to a pixel.

use kernkraft_drawing::{Colour, DrawingError, Palette};
use kernkraft_model3d::{slerp, Affine, Eye, Lens, Lighting, ModelLight, Vec3};
use kernkraft_opc::{NodeId, XmlDoc};

use crate::xml;

/// The namespace of the model and its frame.
pub const NAMESPACE: &str = "http://schemas.microsoft.com/office/drawing/2017/model3d";
/// EMU in a metre.
pub const EMU_PER_METRE: f64 = 36_000_000.0;
/// `ST_Angle` and `ST_FOVAngle` count sixty-thousandths of a degree.
pub const ANGLE_UNITS: f64 = 60_000.0;

/// What a slide says of one model.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelFrame {
    /// The relationship of the model's part.
    pub model: String,
    /// The relationship of the stored picture.
    pub picture: Option<String>,
    pub eye: Eye,
    pub lighting: Lighting,
    pub meter_per_unit: f64,
    pub pre: Vec3,
    pub scale: Vec3,
    /// The turns about x, y and z, in degrees.
    pub turns: [f64; 3],
    pub post: Vec3,
    /// The viewport's side in points; `None` for a window, whose side is the
    /// frame's height.
    pub viewport: Option<f64>,
    /// The embedded animation and how far into it, as a share, to draw the
    /// model when it does not move.
    pub poster: Option<(usize, f64)>,
}

fn any_child(doc: &XmlDoc, node: NodeId, name: &str) -> Option<NodeId> {
    doc.children(node).find(|&c| xml::local(doc, c) == name)
}

fn descendant(doc: &XmlDoc, node: NodeId, name: &str) -> Option<NodeId> {
    doc.children(node).find_map(|c| {
        if xml::local(doc, c) == name {
            Some(c)
        } else {
            descendant(doc, c, name)
        }
    })
}

fn emu(doc: &XmlDoc, node: NodeId, name: &str) -> f64 {
    xml::number::<i64>(doc, node, name).map_or(0.0, |v| v as f64 / EMU_PER_METRE)
}

/// A point (`x`, `y`, `z`) or vector (`dx`, `dy`, `dz`) of `a:CT_Point3D` and
/// `a:CT_Vector3D`, in metres.
fn metres(doc: &XmlDoc, node: NodeId, prefix: &str) -> Vec3 {
    let at = |axis: &str| emu(doc, node, &format!("{prefix}{axis}"));
    Vec3::new(at("x"), at("y"), at("z"))
}

/// `n` over `d`, of `CT_PositiveRatio` and `a:CT_Ratio`.
fn ratio(doc: &XmlDoc, node: NodeId) -> Option<f64> {
    let n: f64 = xml::number(doc, node, "n")?;
    let d: f64 = xml::number(doc, node, "d")?;
    (d != 0.0).then_some(n / d)
}

fn linear(doc: &XmlDoc, light: NodeId, palette: Palette<'_>) -> Result<[f64; 3], DrawingError> {
    let Some(holder) = any_child(doc, light, "clr") else {
        return Ok([1.0; 3]);
    };
    Ok(match Colour::inside(doc, holder)? {
        Some(colour) => {
            let c = colour.resolve(&palette)?;
            [c.r, c.g, c.b]
        }
        None => [1.0; 3],
    })
}

/// A light of the model, where it is on.
fn light(
    doc: &XmlDoc,
    node: NodeId,
    palette: Palette<'_>,
) -> Result<Option<ModelLight>, DrawingError> {
    if xml::flag(doc, node, "enabled") == Some(false) {
        return Ok(None);
    }
    let colour = linear(doc, node, palette)?;
    let position = any_child(doc, node, "pos").map_or_else(Vec3::default, |p| metres(doc, p, ""));
    let look_at = any_child(doc, node, "lookAt").map_or_else(Vec3::default, |p| metres(doc, p, ""));
    let strength = |name: &str| {
        any_child(doc, node, name)
            .and_then(|n| ratio(doc, n))
            .unwrap_or(0.0)
    };
    Ok(match xml::local(doc, node) {
        "ptLight" => Some(ModelLight::Point {
            position,
            colour,
            intensity: strength("intensity"),
        }),
        "spotLight" => Some(ModelLight::Spot {
            position,
            look_at,
            angle: xml::number::<f64>(doc, node, "spotAng")
                .map_or(std::f64::consts::PI, |v| (v / ANGLE_UNITS).to_radians()),
            colour,
            intensity: strength("intensity"),
        }),
        "dirLight" => Some(ModelLight::Directional {
            towards: position - look_at,
            colour,
            illuminance: strength("illuminance"),
        }),
        _ => None,
    })
}

impl ModelFrame {
    /// From an `am3d:model3d` element. `None` where it names no model or has
    /// no camera.
    pub fn read(
        doc: &XmlDoc,
        node: NodeId,
        palette: Palette<'_>,
    ) -> Result<Option<ModelFrame>, DrawingError> {
        let (Some(model), Some(camera)) = (
            xml::related(doc, node, "embed"),
            any_child(doc, node, "camera"),
        ) else {
            return Ok(None);
        };
        let point = |name: &str| any_child(doc, camera, name).map(|p| metres(doc, p, ""));
        let up = any_child(doc, camera, "up").map(|p| metres(doc, p, "d"));
        let lens = match any_child(doc, camera, "orthographic") {
            Some(o) => Lens::Orthographic {
                unit: any_child(doc, o, "sz")
                    .and_then(|s| ratio(doc, s))
                    .unwrap_or(1.0),
            },
            None => Lens::Perspective {
                fov: any_child(doc, camera, "perspective")
                    .and_then(|p| xml::number::<f64>(doc, p, "fov"))
                    .map(|v| v / ANGLE_UNITS)
                    .filter(|&v| v > 0.0 && v < 180.0)
                    .map_or(std::f64::consts::FRAC_PI_4, f64::to_radians),
            },
        };
        let eye = Eye {
            position: point("pos").unwrap_or(Vec3::new(0.0, 0.0, 1.0)),
            up: up.unwrap_or(Vec3::new(0.0, 1.0, 0.0)),
            look_at: point("lookAt").unwrap_or_default(),
            lens,
        };
        let trans = any_child(doc, node, "trans");
        let part = |name: &str| trans.and_then(|t| any_child(doc, t, name));
        let scale = part("scale").map_or(Vec3::new(1.0, 1.0, 1.0), |s| {
            let axis = |name: &str| {
                any_child(doc, s, name)
                    .and_then(|n| ratio(doc, n))
                    .unwrap_or(1.0)
            };
            Vec3::new(axis("sx"), axis("sy"), axis("sz"))
        });
        let turns = part("rot").map_or([0.0; 3], |r| {
            ["ax", "ay", "az"].map(|name| xml::degrees(doc, r, name).unwrap_or(0.0))
        });
        let mut lighting = Lighting::default();
        for child in doc.children(node) {
            if xml::local(doc, child) == "ambientLight" {
                if xml::flag(doc, child, "enabled") == Some(false) {
                    continue;
                }
                let strength = any_child(doc, child, "illuminance")
                    .and_then(|n| ratio(doc, n))
                    .unwrap_or(0.0);
                lighting.ambient = linear(doc, child, palette)?.map(|c| c * strength);
            } else {
                lighting.lights.extend(light(doc, child, palette)?);
            }
        }
        let poster = descendant(doc, node, "posterFrame").map(|p| {
            let id = xml::number(doc, p, "animId").unwrap_or(0);
            let share = xml::number::<f64>(doc, p, "frame").unwrap_or(0.0) / 100_000.0;
            (id, share.clamp(0.0, 1.0))
        });
        Ok(Some(ModelFrame {
            model: model.to_owned(),
            picture: any_child(doc, node, "raster")
                .and_then(|r| any_child(doc, r, "blip"))
                .and_then(|b| xml::related(doc, b, "embed"))
                .map(str::to_owned),
            eye,
            lighting,
            meter_per_unit: part("meterPerModelUnit")
                .and_then(|m| ratio(doc, m))
                .unwrap_or(1.0),
            pre: part("preTrans").map_or_else(Vec3::default, |p| metres(doc, p, "d")),
            scale,
            turns,
            post: part("postTrans").map_or_else(Vec3::default, |p| metres(doc, p, "d")),
            viewport: any_child(doc, node, "objViewport")
                .and_then(|v| xml::points(doc, v, "viewportSz")),
            poster,
        }))
    }

    /// The turns as a map, about x first.
    pub fn turning(turns: [f64; 3]) -> Affine {
        let [x, y, z] = turns.map(|a| a.to_radians() / 2.0);
        let about = |half: f64, axis: usize| {
            let mut q = [0.0, 0.0, 0.0, half.cos()];
            q[axis] = half.sin();
            Affine::rotation(q)
        };
        about(z, 2).after(&about(y, 1)).after(&about(x, 0))
    }

    /// From the model's own units to metres in the scene.
    pub fn place(&self) -> Affine {
        let unit = self.meter_per_unit;
        Affine::translation(self.post)
            .after(&Self::turning(self.turns))
            .after(&Affine::scaling(self.scale))
            .after(&Affine::translation(self.pre))
            .after(&Affine::scaling(Vec3::new(unit, unit, unit)))
    }
}

/// The `am3d:model3d` element of a model's frame.
pub(crate) fn element(doc: &XmlDoc, frame: NodeId) -> Option<NodeId> {
    let data =
        xml::a_child(doc, frame, "graphic").and_then(|g| xml::a_child(doc, g, "graphicData"))?;
    doc.children(data)
        .find(|&c| xml::local(doc, c) == "model3d")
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

/// The model `t` of the way from how `a` sees it to how `b` does: turned by
/// the shortest way, everything else in a straight line.
pub(crate) fn between(a: &ModelFrame, b: &ModelFrame, t: f64) -> ModelFrame {
    let number = |a: f64, b: f64| a + (b - a) * t;
    let vector = |a: Vec3, b: Vec3| a + (b - a) * t;
    let quaternion = |frame: &ModelFrame| ModelFrame::turning(frame.turns).quaternion();
    let lens = match (a.eye.lens, b.eye.lens) {
        (Lens::Perspective { fov: p }, Lens::Perspective { fov: q }) => {
            Lens::Perspective { fov: number(p, q) }
        }
        (Lens::Orthographic { unit: p }, Lens::Orthographic { unit: q }) => {
            Lens::Orthographic { unit: number(p, q) }
        }
        (_, lens) => lens,
    };
    ModelFrame {
        turns: turns_of(&Affine::rotation(slerp(quaternion(a), quaternion(b), t))),
        eye: Eye {
            position: vector(a.eye.position, b.eye.position),
            up: vector(a.eye.up, b.eye.up),
            look_at: vector(a.eye.look_at, b.eye.look_at),
            lens,
        },
        meter_per_unit: number(a.meter_per_unit, b.meter_per_unit),
        pre: vector(a.pre, b.pre),
        scale: vector(a.scale, b.scale),
        post: vector(a.post, b.post),
        viewport: a
            .viewport
            .zip(b.viewport)
            .map(|(p, q)| number(p, q))
            .or(b.viewport),
        ..b.clone()
    }
}
