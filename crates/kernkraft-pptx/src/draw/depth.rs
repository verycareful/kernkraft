// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A shape turned or given depth: `a:scene3d` (ECMA-376 Part 1, 20.1.4.1.26)
//! and `a:sp3d` (20.1.5.12). The front face and its text stay outlines: under
//! a parallel or oblique camera they are an affine picture of the flat shape,
//! and in perspective each point is projected and each letter placed by the
//! affine map at its own spot. The walls behind and the bands of a bevel are
//! flat polygons.

use kernkraft_drawing::{
    turned, Colour, DrawingError, Frame, Outline, Palette, PathFill, ShapeStyle,
};
use kernkraft_model3d::{
    bevel_width, camera_rotation, eye_distance, lit, offset, Bevel, LightRig, Material,
    OutlinePoint, PresetCamera, Rig, Rotation, Vec3,
};
use kernkraft_opc::{NodeId, XmlDoc};
use kernkraft_scene::{FillRule, Paint, Path, Rgba, Segment, Step, Transform};

use crate::xml;
use crate::PptxError;

use super::Canvas;

/// Chords to each curve of a wall. At 16, a quarter circle of 300 points
/// radius is within half a point of its chords.
const CHORDS: u32 = 16;
/// English Metric Units to a point (20.1.2.1).
const EMU_PER_POINT: f64 = 12_700.0;
/// Angles are written in sixty-thousandths of a degree (20.1.10.3).
pub(super) const ANGLE_UNITS: f64 = 60_000.0;
/// A shape with more corners than this stands without its bevel.
const MOST_BEVEL_CORNERS: usize = 4096;
/// Chords to each curve of a bevel's profile; a bevel is a few points wide.
const BEVEL_CHORDS: u32 = 8;
/// `a:bevelT`'s width and height where it says none (20.1.5.3), in points.
pub(super) const BEVEL_SIZE: f64 = 6.0;
/// Points either side of a spot that its affine map is taken from.
const NEARBY: f64 = 0.01;
/// Degrees: a field of view is less than this.
const HALF_TURN: f64 = 180.0;
const NOT_DRAWN: &str = "3-D effects are not drawn";

pub(super) struct Depth {
    rotation: Rotation,
    /// An oblique camera's shift on the canvas for each point of depth.
    shift: [f64; 2],
    /// Points from the front face to the back.
    extrusion: f64,
    wall: Option<Rgba>,
    material: Material,
    rig: Rig,
    /// How far the rig is turned about the view from where `dir="t"` has it,
    /// clockwise, in degrees.
    turn: f64,
    bevel: Option<TopBevel>,
    /// A perspective camera's distance from the shape, in points.
    eye: Option<f64>,
}

/// `a:bevelT`, in points.
struct TopBevel {
    profile: Bevel,
    width: f64,
    height: f64,
}

/// The degrees clockwise from the top of each `ST_LightRigDirection` (ECMA-376
/// Part 1, 20.1.10.33).
fn turn_of(direction: &str) -> Option<f64> {
    ["t", "tr", "r", "br", "b", "bl", "l", "tl"]
        .iter()
        .position(|&d| d == direction)
        .map(|at| at as f64 * 45.0)
}

/// `v` turned `degrees` anticlockwise about the view, on a canvas whose y
/// runs down.
fn unturned(v: Vec3, degrees: f64) -> Vec3 {
    let (sin, cos) = degrees.to_radians().sin_cos();
    Vec3::new(v.x * cos + v.y * sin, v.y * cos - v.x * sin, v.z)
}

pub(crate) fn rig(name: &str) -> Option<LightRig> {
    use LightRig as R;
    Some(match name {
        "threePt" => R::ThreePoint,
        "balanced" => R::Balanced,
        "soft" => R::Soft,
        "harsh" => R::Harsh,
        "flood" => R::Flood,
        "contrasting" => R::Contrasting,
        "morning" => R::Morning,
        "sunrise" => R::Sunrise,
        "sunset" => R::Sunset,
        "chilly" => R::Chilly,
        "freezing" => R::Freezing,
        "flat" => R::Flat,
        "twoPt" => R::TwoPoint,
        "glow" => R::Glow,
        "brightRoom" => R::BrightRoom,
        _ => return None,
    })
}

pub(crate) fn material(name: &str) -> Option<Material> {
    use Material as M;
    Some(match name {
        "legacyMatte" => M::LegacyMatte,
        "legacyPlastic" => M::LegacyPlastic,
        "legacyMetal" => M::LegacyMetal,
        "matte" => M::Matte,
        "plastic" => M::Plastic,
        "metal" => M::Metal,
        "warmMatte" => M::WarmMatte,
        "translucentPowder" => M::TranslucentPowder,
        "powder" => M::Powder,
        "dkEdge" => M::DkEdge,
        "softEdge" => M::SoftEdge,
        "clear" => M::Clear,
        "flat" => M::Flat,
        "softmetal" => M::SoftMetal,
        _ => return None,
    })
}

pub(crate) fn bevel(name: &str) -> Option<Bevel> {
    use Bevel as B;
    Some(match name {
        "angle" => B::Angle,
        "artDeco" => B::ArtDeco,
        "circle" => B::Circle,
        "convex" => B::Convex,
        "coolSlant" => B::CoolSlant,
        "cross" => B::Cross,
        "divot" => B::Divot,
        "hardEdge" => B::HardEdge,
        "relaxedInset" => B::RelaxedInset,
        "riblet" => B::Riblet,
        "slope" => B::Slope,
        "softRound" => B::SoftRound,
        _ => return None,
    })
}

/// The preset of a `prstCamera` name, which is the variant's with a small first
/// letter.
pub(crate) fn preset(name: &str) -> Option<PresetCamera> {
    PresetCamera::ALL.iter().copied().find(|p| {
        let variant = format!("{p:?}");
        variant.len() == name.len() && variant.eq_ignore_ascii_case(name)
    })
}

/// Where an `a:camera` stands, in degrees.
pub(super) struct Stance {
    /// Latitude, longitude and revolution: its `rot`'s, else its preset's.
    pub(super) rotation: Option<[f64; 3]>,
    /// Of a perspective camera: its own field of view, else its preset's.
    pub(super) field_of_view: Option<f64>,
}

pub(super) fn stance(doc: &XmlDoc, camera: NodeId) -> Stance {
    let name = xml::attr(doc, camera, "prst").unwrap_or_default();
    let view = preset(name).map(PresetCamera::view);
    let turned = xml::a_child(doc, camera, "rot").map(|rot| {
        ["lat", "lon", "rev"].map(|angle| {
            xml::attr(doc, rot, angle)
                .and_then(|v| v.parse::<f64>().ok())
                .map_or(0.0, |v| v / ANGLE_UNITS)
        })
    });
    let field_of_view = view
        .filter(|_| name.starts_with("perspective"))
        .and_then(|view| {
            xml::attr(doc, camera, "fov")
                .and_then(|v| v.parse::<f64>().ok())
                .map(|v| v / ANGLE_UNITS)
                .filter(|&v| v > 0.0 && v < HALF_TURN)
                .or(view.fov)
        });
    Stance {
        rotation: turned.or_else(|| view.map(|v| [v.lat, v.lon, v.rev])),
        field_of_view,
    }
}

impl Canvas<'_> {
    /// The theme's effect style a shape's `effectRef` names, which may hold
    /// 3-D settings of its own; they stand below the shape's.
    pub(super) fn styled_three_d(&self, style: Option<&ShapeStyle>) -> Option<(&XmlDoc, NodeId)> {
        let index = style?.effect.as_ref()?.index.checked_sub(1)?;
        let doc = &self.layout.master.theme_part.doc;
        let list = ["themeElements", "fmtScheme", "effectStyleLst"]
            .iter()
            .try_fold(doc.root(), |at, name| xml::a_child(doc, at, name))?;
        let found = doc.children(list).nth(usize::try_from(index).ok()?)?;
        Some((doc, found))
    }

    /// What the nearest of `levels` that says so asks in three dimensions, if
    /// it changes the picture. What of it is not drawn is reported.
    pub(super) fn depth(
        &self,
        levels: &[(&XmlDoc, NodeId)],
        palette: Palette<'_>,
    ) -> Result<Option<Depth>, PptxError> {
        let first = |name: &str| {
            levels
                .iter()
                .find_map(|&(doc, node)| Some((doc, xml::a_child(doc, node, name)?)))
        };
        let scene = first("scene3d");
        let solid = first("sp3d");
        let mut depth = Depth {
            rotation: Rotation::IDENTITY,
            shift: [0.0; 2],
            extrusion: 0.0,
            wall: None,
            material: Material::WarmMatte,
            rig: LightRig::ThreePoint.rig(),
            turn: 0.0,
            bevel: None,
            eye: None,
        };
        let mut unsized_perspective = false;
        let mut left_out = false;
        if let Some((doc, scene)) = scene {
            if let Some(camera) = xml::a_child(doc, scene, "camera") {
                let name = xml::attr(doc, camera, "prst").unwrap_or_default();
                // The legacy perspective presets have not been measured.
                let Some(view) = preset(name).map(PresetCamera::view) else {
                    self.report(NOT_DRAWN.to_owned());
                    return Ok(None);
                };
                let stance = stance(doc, camera);
                if name.starts_with("perspective") {
                    depth.eye = stance.field_of_view.map(eye_distance);
                    unsized_perspective = stance.field_of_view.is_none();
                }
                depth.shift = view.shift;
                if let Some([lat, lon, rev]) = stance.rotation {
                    depth.rotation = camera_rotation(lat, lon, rev);
                }
            }
            if let Some(light) = xml::a_child(doc, scene, "lightRig") {
                match xml::attr(doc, light, "rig").and_then(rig) {
                    Some(found) => depth.rig = found.rig(),
                    None => left_out = true,
                }
                match xml::attr(doc, light, "dir").and_then(turn_of) {
                    Some(turn) => depth.turn = turn,
                    None => left_out = true,
                }
                // Which way a rig's own angle turns it has not been measured.
                left_out |= xml::a_child(doc, light, "rot").is_some();
            }
        }
        if let Some((doc, solid)) = solid {
            depth.extrusion = xml::attr(doc, solid, "extrusionH")
                .and_then(|v| v.parse::<f64>().ok())
                .map_or(0.0, |v| (v / EMU_PER_POINT).max(0.0));
            if let Some(name) = xml::attr(doc, solid, "prstMaterial") {
                match material(name) {
                    Some(found) => {
                        depth.material = found;
                        // These change with the angle of view in a way that
                        // is not worked out here.
                        left_out |= matches!(
                            found,
                            Material::Clear
                                | Material::TranslucentPowder
                                | Material::Powder
                                | Material::DkEdge
                        );
                    }
                    None => left_out = true,
                }
            }
            if let Some(colour) = xml::a_child(doc, solid, "extrusionClr") {
                if let Some(colour) = Colour::inside(doc, colour)? {
                    depth.wall = Some(colour.resolve(&palette)?.to_rgba());
                }
            }
            if let Some(top) = xml::a_child(doc, solid, "bevelT") {
                let points = |name: &str| {
                    xml::attr(doc, top, name)
                        .and_then(|v| v.parse::<f64>().ok())
                        .map_or(BEVEL_SIZE, |v| (v / EMU_PER_POINT).max(0.0))
                };
                match bevel(xml::attr(doc, top, "prst").unwrap_or("circle")) {
                    Some(profile) => {
                        depth.bevel = Some(TopBevel {
                            profile,
                            width: points("w"),
                            height: points("h"),
                        });
                    }
                    None => left_out = true,
                }
            }
            // A bevel on the back shows only once the shape is turned.
            left_out |= (xml::a_child(doc, solid, "bevelB").is_some()
                && depth.rotation != Rotation::IDENTITY)
                || xml::attr(doc, solid, "contourW").is_some_and(|w| w != "0");
        }
        // Depth under `perspectiveFront` needs a field of view to be drawn.
        left_out |= unsized_perspective && depth.extrusion > 0.0;
        if left_out {
            self.report(NOT_DRAWN.to_owned());
        }
        let flat =
            depth.rotation == Rotation::IDENTITY && depth.extrusion == 0.0 && depth.bevel.is_none();
        Ok((!flat).then_some(depth))
    }
}

/// The solid colour that stands for a paint.
fn standing(paint: &Paint) -> Option<Rgba> {
    match paint {
        Paint::Solid(colour) => Some(*colour),
        Paint::Linear { stops, .. }
        | Paint::Radial { stops, .. }
        | Paint::Rect { stops, .. }
        | Paint::PathGradient { stops, .. } => stops.list.get(stops.list.len() / 2).map(|s| s.1),
        Paint::Pattern { foreground, .. } => Some(*foreground),
        Paint::Tile { .. } => None,
    }
}

/// Whether a ray from `p` to the right crosses the ring an odd number of times.
fn inside(ring: &[(f64, f64)], p: (f64, f64)) -> bool {
    ring.iter()
        .zip(ring.iter().cycle().skip(1))
        .filter(|(a, b)| {
            (a.1 > p.1) != (b.1 > p.1) && p.0 < a.0 + (p.1 - a.1) / (b.1 - a.1) * (b.0 - a.0)
        })
        .count()
        % 2
        == 1
}

/// A closed contour as points, clockwise on the canvas where it bounds the
/// shape and the other way where it bounds a hole.
fn contours(outline: &Outline) -> Vec<Vec<(f64, f64)>> {
    let mut found: Vec<Vec<(f64, f64)>> = Vec::new();
    for path in outline.paths.iter().filter(|p| p.fill != PathFill::None) {
        let mut points: Vec<(f64, f64)> = Vec::new();
        for segment in &path.path.segments {
            let from = points.last().copied().unwrap_or_default();
            let chords = (1..=CHORDS).map(|i| f64::from(i) / f64::from(CHORDS));
            let mix = |a: (f64, f64), b: (f64, f64), t: f64| {
                (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
            };
            match *segment {
                Segment::MoveTo(a) => {
                    found.push(std::mem::take(&mut points));
                    points.push(a);
                }
                Segment::LineTo(a) => points.push(a),
                Segment::QuadTo(c, to) => {
                    points.extend(chords.map(|t| mix(mix(from, c, t), mix(c, to, t), t)));
                }
                Segment::CubicTo(c, d, to) => points.extend(chords.map(|t| {
                    let (a, b, e) = (mix(from, c, t), mix(c, d, t), mix(d, to, t));
                    mix(mix(a, b, t), mix(b, e, t), t)
                })),
                Segment::Close => {}
            }
        }
        found.push(points);
    }
    for points in &mut found {
        points.dedup();
        if points.first() == points.last() {
            points.pop();
        }
    }
    found.retain(|points| points.len() > 2);
    let holes: Vec<bool> = found
        .iter()
        .enumerate()
        .map(|(i, points)| {
            let p = points[0];
            let around = found
                .iter()
                .enumerate()
                .filter(|&(j, other)| i != j && inside(other, p));
            around.count() % 2 == 1
        })
        .collect();
    for (points, hole) in found.iter_mut().zip(holes) {
        let area: f64 = points
            .iter()
            .zip(points.iter().cycle().skip(1))
            .map(|(a, b)| a.0 * b.1 - b.0 * a.1)
            .sum();
        if (area < 0.0) != hole {
            points.reverse();
        }
    }
    found
}

fn polygon(corners: &[(f64, f64)]) -> Vec<Segment> {
    let mut segments: Vec<Segment> = corners
        .iter()
        .enumerate()
        .map(|(i, &p)| match i {
            0 => Segment::MoveTo(p),
            _ => Segment::LineTo(p),
        })
        .collect();
    segments.push(Segment::Close);
    segments
}

impl Depth {
    fn centre(size: &Frame) -> (f64, f64) {
        (
            size.rect.x + size.rect.width / 2.0,
            size.rect.y + size.rect.height / 2.0,
        )
    }

    /// A point `z` in front of the flat shape, as turned about its middle.
    fn turn(&self, size: &Frame, p: (f64, f64), z: f64) -> Vec3 {
        let centre = Self::centre(size);
        self.rotation
            .apply(Vec3::new(p.0 - centre.0, p.1 - centre.1, z))
    }

    /// Where that point lands, and how near it is.
    fn project(&self, size: &Frame, p: (f64, f64), z: f64) -> ((f64, f64), f64) {
        let centre = Self::centre(size);
        let v = self.turn(size, p, z);
        // A shape that reaches the eye is held just short of it.
        let scale = self.eye.map_or(1.0, |eye| eye / (eye - v.z).max(NEARBY));
        let at = (
            centre.0 + (v.x - self.shift[0] * v.z) * scale,
            centre.1 + (v.y - self.shift[1] * v.z) * scale,
        );
        (at, v.z)
    }

    /// The affine map of the plane at `z` that agrees with the camera about
    /// `p`; all of it, where the camera has no perspective.
    fn local(&self, size: &Frame, p: (f64, f64), z: f64) -> Transform {
        let at = |x: f64, y: f64| self.project(size, (x, y), z).0;
        let (o, x, y) = (at(p.0, p.1), at(p.0 + NEARBY, p.1), at(p.0, p.1 + NEARBY));
        let (xx, xy) = ((x.0 - o.0) / NEARBY, (y.0 - o.0) / NEARBY);
        let (yx, yy) = ((x.1 - o.1) / NEARBY, (y.1 - o.1) / NEARBY);
        Transform {
            xx,
            xy,
            x0: o.0 - xx * p.0 - xy * p.1,
            yx,
            yy,
            y0: o.1 - yx * p.0 - yy * p.1,
        }
    }

    /// `path` on the front face, its curves cut into chords first.
    fn warped(&self, size: &Frame, path: &Path) -> Path {
        let z = self.rise();
        let to = |p: (f64, f64)| self.project(size, p, z).0;
        let mix =
            |a: (f64, f64), b: (f64, f64), t: f64| (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
        let chords = || (1..=CHORDS).map(|i| f64::from(i) / f64::from(CHORDS));
        let mut segments = Vec::new();
        let mut from = (0.0, 0.0);
        for segment in &path.segments {
            match *segment {
                Segment::MoveTo(a) => {
                    segments.push(Segment::MoveTo(to(a)));
                    from = a;
                }
                Segment::LineTo(a) => {
                    segments.push(Segment::LineTo(to(a)));
                    from = a;
                }
                Segment::QuadTo(c, end) => {
                    segments.extend(
                        chords()
                            .map(|t| Segment::LineTo(to(mix(mix(from, c, t), mix(c, end, t), t)))),
                    );
                    from = end;
                }
                Segment::CubicTo(c, d, end) => {
                    segments.extend(chords().map(|t| {
                        let (a, b, e) = (mix(from, c, t), mix(c, d, t), mix(d, end, t));
                        Segment::LineTo(to(mix(mix(a, b, t), mix(b, e, t), t)))
                    }));
                    from = end;
                }
                Segment::Close => segments.push(Segment::Close),
            }
        }
        Path { segments }
    }

    /// The front face's steps as the camera sees them.
    fn on_face(&self, size: &Frame, steps: Vec<Step>) -> Vec<Step> {
        if self.eye.is_none() {
            return turned(steps, &self.face(size));
        }
        let z = self.rise();
        let near = |p: (f64, f64)| self.local(size, p, z);
        let mut out = Vec::new();
        for step in steps {
            match step {
                Step::Fill { ref path, .. } | Step::Stroke { ref path, .. } => {
                    let bounds = path.segments.iter().find_map(|s| match *s {
                        Segment::MoveTo(p) => Some(p),
                        _ => None,
                    });
                    let warped = self.warped(size, path);
                    // The paint moves by the map at the path's start.
                    let map = near(bounds.unwrap_or(Self::centre(size)));
                    let mut moved = turned(vec![step], &map);
                    if let Some(Step::Fill { path, .. } | Step::Stroke { path, .. }) =
                        moved.first_mut()
                    {
                        *path = warped;
                    }
                    out.extend(moved);
                }
                Step::Glyphs {
                    face,
                    glyphs,
                    text,
                    paint,
                    transform,
                } => {
                    for glyph in glyphs {
                        let map = near(transform.apply((glyph.x, glyph.y)));
                        let one = Step::Glyphs {
                            face: face.clone(),
                            glyphs: vec![glyph],
                            text: text.clone(),
                            paint: paint.clone(),
                            transform,
                        };
                        out.extend(turned(vec![one], &map));
                    }
                }
                Step::Image { ref placement, .. } => {
                    let map = near(placement.apply((0.5, 0.5)));
                    out.extend(turned(vec![step], &map));
                }
                Step::Group {
                    steps,
                    opacity,
                    blend,
                    clip,
                    effects,
                } => out.push(Step::Group {
                    steps: self.on_face(size, steps),
                    opacity,
                    blend,
                    clip: clip.map(|path| self.warped(size, &path)),
                    effects,
                }),
            }
        }
        out
    }

    /// How far the front face stands in front of the walls.
    fn rise(&self) -> f64 {
        self.bevel.as_ref().map_or(0.0, |b| {
            let top = b.profile.profile(BEVEL_CHORDS).last().map_or(0.0, |p| p[0]);
            top * b.height
        })
    }

    pub(super) fn in_perspective(&self) -> bool {
        self.eye.is_some()
    }

    /// The flat shape's plane to the front face's, about its middle.
    pub(super) fn face(&self, size: &Frame) -> Transform {
        self.local(size, Self::centre(size), self.rise())
    }

    /// Whether a surface facing `normal` at `point`, both as turned, shows to
    /// the viewer.
    fn seen(&self, normal: Vec3, point: Vec3) -> bool {
        let towards = match self.eye {
            Some(eye) => Vec3::new(0.0, 0.0, eye) - point,
            None => Vec3::new(self.shift[0], self.shift[1], 1.0),
        };
        normal.dot(towards) > 0.0
    }

    /// From the shape towards the eye, in the shape's own space.
    fn towards_eye(&self) -> Vec3 {
        self.rotation
            .inverse()
            .apply(Vec3::new(self.shift[0], self.shift[1], 1.0))
    }

    fn shaded(&self, colour: Rgba, normal: Vec3) -> Rgba {
        let [r, g, b] = lit(
            [colour.r, colour.g, colour.b],
            self.material,
            &self.rig,
            // Turning the lights one way lights as turning the rest the other.
            unturned(normal, self.turn),
            unturned(self.towards_eye(), self.turn),
        );
        Rgba {
            r,
            g,
            b,
            a: colour.a,
        }
    }

    fn repaint(&self, paint: &mut Paint, normal: Vec3) {
        match paint {
            Paint::Solid(colour) => *colour = self.shaded(*colour, normal),
            Paint::Linear { stops, .. }
            | Paint::Radial { stops, .. }
            | Paint::Rect { stops, .. }
            | Paint::PathGradient { stops, .. } => {
                for stop in &mut stops.list {
                    stop.1 = self.shaded(stop.1, normal);
                }
            }
            Paint::Pattern {
                foreground,
                background,
                ..
            } => {
                *foreground = self.shaded(*foreground, normal);
                *background = self.shaded(*background, normal);
            }
            Paint::Tile { .. } => {}
        }
    }

    fn light(&self, steps: &mut [Step], normal: Vec3) {
        for step in steps {
            match step {
                Step::Fill { paint, .. }
                | Step::Stroke { paint, .. }
                | Step::Glyphs { paint, .. } => self.repaint(paint, normal),
                Step::Group { steps, .. } => self.light(steps, normal),
                Step::Image { .. } => {}
            }
        }
    }

    /// The bands of the bevel over the rim of the face, farthest first. `None`
    /// where the shape is too narrow somewhere for them.
    fn bands(&self, rings: &[Vec<(f64, f64)>], size: &Frame, colour: Rgba) -> Option<Vec<Step>> {
        let Some(bevel) = &self.bevel else {
            return Some(Vec::new());
        };
        let points = |ring: &[(f64, f64)]| -> Vec<OutlinePoint> {
            ring.iter()
                .map(|&(x, y)| OutlinePoint {
                    x,
                    y,
                    smooth: false,
                })
                .collect()
        };
        let outward = |ring: &[(f64, f64)]| {
            ring.iter()
                .zip(ring.iter().cycle().skip(1))
                .map(|(a, b)| a.0 * b.1 - b.0 * a.1)
                .sum::<f64>()
                > 0.0
        };
        let mut bands = Vec::new();
        for outer in rings.iter().filter(|r| outward(r)) {
            let outline = points(outer);
            let holes: Vec<_> = rings
                .iter()
                .filter(|r| !outward(r) && r.first().is_some_and(|&p| inside(outer, p)))
                .map(|r| points(r))
                .collect();
            // Moving an outline inwards checks every pair of its edges, once
            // for each chord of the profile.
            let corners = outline.len() + holes.iter().map(Vec::len).sum::<usize>();
            if corners > MOST_BEVEL_CORNERS {
                continue;
            }
            let width = bevel_width(&outline, bevel.width);
            let mut below: Option<(Vec<Vec<OutlinePoint>>, f64)> = None;
            for [rise, inset] in bevel.profile.profile(BEVEL_CHORDS) {
                let moved = offset(&outline, &holes, inset * width).ok()?;
                let mut now = vec![moved.outline];
                now.extend(moved.holes);
                let z = rise * bevel.height;
                if let Some((lower, under)) = &below {
                    for (from, to) in lower.iter().zip(&now) {
                        let next = |ring: &[OutlinePoint], i: usize| ring[(i + 1) % ring.len()];
                        for i in 0..from.len().min(to.len()) {
                            let (a, b) = (from[i], next(from, i));
                            let (c, d) = (next(to, i), to[i]);
                            let at = |p: OutlinePoint, z: f64| Vec3::new(p.x, p.y, z);
                            let along = at(b, *under) - at(a, *under);
                            let up = at(c, z) - at(a, *under);
                            let normal = along.cross(up);
                            let turned = self.rotation.apply(normal);
                            if !self.seen(turned, self.turn(size, (a.x, a.y), *under)) {
                                continue;
                            }
                            let corners = [(a, *under), (b, *under), (c, z), (d, z)]
                                .map(|(p, z)| self.project(size, (p.x, p.y), z));
                            let near = corners.iter().map(|c| c.1).sum::<f64>();
                            let step = Step::Fill {
                                path: Path {
                                    segments: polygon(&corners.map(|c| c.0)),
                                },
                                paint: Paint::Solid(self.shaded(colour, normal)),
                                rule: FillRule::NonZero,
                            };
                            bands.push((near, step));
                        }
                    }
                }
                below = Some((now, z));
            }
        }
        bands.sort_by(|a, b| a.0.total_cmp(&b.0));
        Some(bands.into_iter().map(|b| b.1).collect())
    }

    /// The shape of `steps`, of which the first `face` are its fill and line,
    /// as the camera sees it.
    pub(super) fn draw(
        &self,
        mut steps: Vec<Step>,
        face: usize,
        outline: &Outline,
        size: &Frame,
        left_out: &mut bool,
    ) -> Result<Vec<Step>, DrawingError> {
        let front = self.rotation.apply(Vec3::new(0.0, 0.0, 1.0));
        let fill = steps.iter().take(face).find_map(|step| match step {
            Step::Fill { paint, .. } => standing(paint),
            _ => None,
        });
        // PowerPoint's walls take the outline's colour where there is one.
        let line = steps.iter().take(face).find_map(|step| match step {
            Step::Stroke { paint, .. } => standing(paint),
            _ => None,
        });
        let side = self.wall.or(line).or(fill);
        let mut drawn = Vec::new();
        let rings = contours(outline);
        // Walls and bevels take a colour, which a picture's face does not give.
        *left_out |= (self.extrusion > 0.0
            && self.wall.or(fill).is_none()
            && !steps.iter().any(|s| matches!(s, Step::Stroke { .. })))
            || (self.bevel.is_some() && fill.is_none());
        if let (true, Some(colour)) = (self.extrusion > 0.0, side) {
            let mut walls = Vec::new();
            for ring in &rings {
                for (&a, &b) in ring.iter().zip(ring.iter().cycle().skip(1)) {
                    // Out of the solid from this edge, then as turned.
                    let out = Vec3::new(b.1 - a.1, a.0 - b.0, 0.0);
                    if !self.seen(self.rotation.apply(out), self.turn(size, a, 0.0)) {
                        continue;
                    }
                    let corners = [
                        (a, 0.0),
                        (a, -self.extrusion),
                        (b, -self.extrusion),
                        (b, 0.0),
                    ]
                    .map(|(p, z)| self.project(size, p, z));
                    let near = corners.iter().map(|c| c.1).sum::<f64>();
                    let mut points = corners.map(|c| c.0);
                    // All one way round, so that together they fill as one.
                    let twice: f64 = points
                        .iter()
                        .zip(points.iter().cycle().skip(1))
                        .map(|(p, q)| p.0 * q.1 - q.0 * p.1)
                        .sum();
                    if twice < 0.0 {
                        points.reverse();
                    }
                    walls.push((near, polygon(&points), self.shaded(colour, out)));
                }
            }
            walls.sort_by(|a, b| a.0.total_cmp(&b.0));
            // One sheet under them all, so that no seam shows between two.
            if let Some(&(_, _, middle)) = walls.get(walls.len() / 2) {
                drawn.push(Step::Fill {
                    path: Path {
                        segments: walls.iter().flat_map(|w| w.1.clone()).collect(),
                    },
                    paint: Paint::Solid(middle),
                    rule: FillRule::NonZero,
                });
            }
            drawn.extend(walls.into_iter().map(|(_, segments, colour)| Step::Fill {
                path: Path { segments },
                paint: Paint::Solid(colour),
                rule: FillRule::NonZero,
            }));
        }
        let middle = self.turn(size, Self::centre(size), self.rise());
        if self.seen(front, middle) {
            self.light(&mut steps, Vec3::new(0.0, 0.0, 1.0));
            let text = steps.split_off(face.min(steps.len()));
            drawn.extend(self.on_face(size, steps));
            if let Some(colour) = fill {
                match self.bands(&rings, size, colour) {
                    Some(bands) => drawn.extend(bands),
                    None => *left_out = true,
                }
            }
            drawn.extend(self.on_face(size, text));
        } else if let Some(colour) = fill {
            let segments = rings
                .iter()
                .flat_map(|ring| {
                    let back: Vec<_> = ring
                        .iter()
                        .map(|&p| self.project(size, p, -self.extrusion).0)
                        .collect();
                    polygon(&back)
                })
                .collect();
            drawn.push(Step::Fill {
                path: Path { segments },
                paint: Paint::Solid(self.shaded(colour, Vec3::new(0.0, 0.0, -1.0))),
                rule: FillRule::EvenOdd,
            });
        }
        Ok(drawn)
    }
}
