// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A shape turned or given depth: `a:scene3d` (ECMA-376 Part 1, 20.1.4.1.26)
//! and `a:sp3d` (20.1.5.12) under a parallel or oblique camera. There the
//! front face is an affine picture of the flat shape, so it and its text stay
//! outlines; the walls behind it are flat polygons.

use kernkraft_drawing::{turned, Colour, DrawingError, Frame, Outline, Palette, PathFill};
use kernkraft_model3d::{
    camera_rotation, lit, LightRig, Material, PresetCamera, Rig, Rotation, Vec3,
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
const ANGLE_UNITS: f64 = 60_000.0;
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
}

fn rig(name: &str) -> Option<LightRig> {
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

fn material(name: &str) -> Option<Material> {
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

/// The preset of a `prstCamera` name, which is the variant's with a small first
/// letter.
fn preset(name: &str) -> Option<PresetCamera> {
    PresetCamera::ALL.iter().copied().find(|p| {
        let variant = format!("{p:?}");
        variant.len() == name.len() && variant.eq_ignore_ascii_case(name)
    })
}

impl Canvas<'_> {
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
        };
        let mut left_out = false;
        if let Some((doc, scene)) = scene {
            if let Some(camera) = xml::a_child(doc, scene, "camera") {
                let name = xml::attr(doc, camera, "prst").unwrap_or_default();
                let view = preset(name).map(PresetCamera::view);
                let rot = xml::a_child(doc, camera, "rot");
                // A perspective is not an affine picture of the shape.
                if name.contains("erspective") || view.is_none() {
                    self.report(NOT_DRAWN.to_owned());
                    return Ok(None);
                }
                if let Some(view) = view {
                    depth.shift = view.shift;
                    depth.rotation = camera_rotation(view.lat, view.lon, view.rev);
                }
                if let Some(rot) = rot {
                    let angle = |name: &str| {
                        xml::attr(doc, rot, name)
                            .and_then(|v| v.parse::<f64>().ok())
                            .map_or(0.0, |v| v / ANGLE_UNITS)
                    };
                    depth.rotation = camera_rotation(angle("lat"), angle("lon"), angle("rev"));
                }
            }
            if let Some(light) = xml::a_child(doc, scene, "lightRig") {
                match xml::attr(doc, light, "rig").and_then(rig) {
                    Some(found) => depth.rig = found.rig(),
                    None => left_out = true,
                }
                // Only the rig as it stands has been measured.
                left_out |= xml::attr(doc, light, "dir") != Some("t")
                    || xml::a_child(doc, light, "rot").is_some();
            }
        }
        if let Some((doc, solid)) = solid {
            depth.extrusion = xml::attr(doc, solid, "extrusionH")
                .and_then(|v| v.parse::<f64>().ok())
                .map_or(0.0, |v| (v / EMU_PER_POINT).max(0.0));
            if let Some(name) = xml::attr(doc, solid, "prstMaterial") {
                match material(name) {
                    Some(found) => depth.material = found,
                    None => left_out = true,
                }
            }
            if let Some(colour) = xml::a_child(doc, solid, "extrusionClr") {
                if let Some(colour) = Colour::inside(doc, colour)? {
                    depth.wall = Some(colour.resolve(&palette)?.to_rgba());
                }
            }
            left_out |= ["bevelT", "bevelB"]
                .iter()
                .any(|n| xml::a_child(doc, solid, n).is_some())
                || xml::attr(doc, solid, "contourW").is_some_and(|w| w != "0");
        }
        if left_out {
            self.report(NOT_DRAWN.to_owned());
        }
        let flat = depth.rotation == Rotation::IDENTITY && depth.extrusion == 0.0;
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
            let around = found.iter().enumerate().filter(|&(j, other)| {
                let crossings = other
                    .iter()
                    .zip(other.iter().cycle().skip(1))
                    .filter(|(a, b)| {
                        (a.1 > p.1) != (b.1 > p.1)
                            && p.0 < a.0 + (p.1 - a.1) / (b.1 - a.1) * (b.0 - a.0)
                    })
                    .count();
                i != j && crossings % 2 == 1
            });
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
    /// Where a point `z` in front of the flat shape lands, and how near it is.
    fn project(&self, size: &Frame, p: (f64, f64), z: f64) -> ((f64, f64), f64) {
        let centre = (
            size.rect.x + size.rect.width / 2.0,
            size.rect.y + size.rect.height / 2.0,
        );
        let v = self
            .rotation
            .apply(Vec3::new(p.0 - centre.0, p.1 - centre.1, z));
        let at = (
            centre.0 + v.x - self.shift[0] * v.z,
            centre.1 + v.y - self.shift[1] * v.z,
        );
        (at, v.z)
    }

    /// The flat shape's plane to the front face's.
    pub(super) fn face(&self, size: &Frame) -> Transform {
        let (o, _) = self.project(size, (0.0, 0.0), 0.0);
        let (x, _) = self.project(size, (1.0, 0.0), 0.0);
        let (y, _) = self.project(size, (0.0, 1.0), 0.0);
        Transform {
            xx: x.0 - o.0,
            xy: y.0 - o.0,
            x0: o.0,
            yx: x.1 - o.1,
            yy: y.1 - o.1,
            y0: o.1,
        }
    }

    /// Whether a surface facing `normal`, as turned, shows to the viewer.
    fn seen(&self, normal: Vec3) -> bool {
        normal.dot(Vec3::new(self.shift[0], self.shift[1], 1.0)) > 0.0
    }

    fn shaded(&self, colour: Rgba, normal: Vec3) -> Rgba {
        let [r, g, b] = lit(
            [colour.r, colour.g, colour.b],
            self.material,
            &self.rig,
            normal,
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

    /// The shape of `steps`, of which the first `face` are its fill and line,
    /// as the camera sees it.
    pub(super) fn draw(
        &self,
        mut steps: Vec<Step>,
        face: usize,
        outline: &Outline,
        size: &Frame,
    ) -> Result<Vec<Step>, DrawingError> {
        let front = self.rotation.apply(Vec3::new(0.0, 0.0, 1.0));
        let fill = steps.iter().take(face).find_map(|step| match step {
            Step::Fill { paint, .. } => standing(paint),
            _ => None,
        });
        let mut drawn = Vec::new();
        let rings = contours(outline);
        if let (true, Some(colour)) = (self.extrusion > 0.0, self.wall.or(fill)) {
            let mut walls = Vec::new();
            for ring in &rings {
                for (&a, &b) in ring.iter().zip(ring.iter().cycle().skip(1)) {
                    // Out of the solid from this edge, then as turned.
                    let out = self.rotation.apply(Vec3::new(b.1 - a.1, a.0 - b.0, 0.0));
                    if !self.seen(out) {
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
        if self.seen(front) {
            self.light(&mut steps, front);
            drawn.extend(turned(steps, &self.face(size)));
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
                paint: Paint::Solid(self.shaded(colour, front * -1.0)),
                rule: FillRule::EvenOdd,
            });
        }
        Ok(drawn)
    }
}
