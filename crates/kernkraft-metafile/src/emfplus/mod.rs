// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! EMF+ ([MS-EMFPLUS]): GDI+'s records, carried in the comments of an EMF.
//! Where a picture has them they are what is drawn, and its GDI records
//! count only after `EmfPlusGetDC` (2.3.3.2).

mod objects;
mod read;
mod text;

use std::f64::consts::{PI, TAU};
use std::rc::Rc;

use kernkraft_scene::{
    BlendMode, Crop, FillRule, Paint, Path, Point, Rect, Rgba, Space, Stops, Stroke, Transform,
};

use crate::bytes::Bytes;
use crate::draw::arc_to;
use crate::gdi::{Gdi, MM_PER_INCH, POINTS_PER_INCH};
use crate::output::{affine, map_path, moving, size_of, then, Clip};
use crate::MetafileError;
use objects::{Brush, Object, Pen, Region};
use read::{argb, matrix, points, rect, Coding};

/// `EMF+`, the comment's identifier ([MS-EMF] 2.3.3.2).
pub(crate) const IDENTIFIER: u32 = 0x2B46_4D45;
/// The places of the object table (2.3.5.1).
const PLACES: usize = 64;
const SAVE_DEPTH: usize = 256;

/// Record flags.
const CONTINUED: u16 = 0x8000;
/// The brush of a fill is a colour in the record.
const IS_COLOUR: u16 = 0x8000;
const SHORTS: u16 = 0x4000;
/// Closed lines, or a transform applied after the world's.
const CLOSED: u16 = 0x2000;
const APPEND: u16 = 0x2000;
const WINDING: u16 = 0x2000;
const RELATIVE: u16 = 0x0800;

#[derive(Clone)]
struct State {
    world: Transform,
    unit: u32,
    scale: f64,
    clip: Clip,
}

pub(crate) struct Plus {
    state: State,
    saved: Vec<(u32, State)>,
    dpi: Point,
    objects: Vec<Option<Rc<Object>>>,
    /// An object still being put together: its type and place, and what of
    /// it there is.
    part: Option<(u16, Vec<u8>)>,
    most_bytes: usize,
}

/// Pixels in a `UnitType` (2.1.1.32) at `dpi` pixels to the inch.
fn unit_pixels(unit: u32, dpi: f64) -> f64 {
    match unit {
        3 => dpi / POINTS_PER_INCH,
        4 => dpi,
        5 => dpi / 300.0,
        6 => dpi / MM_PER_INCH,
        // World, display and pixel units.
        _ => 1.0,
    }
}

/// The parametric angle of the ray at `angle` radians from the centre of an
/// ellipse of radii `r`.
fn on_ellipse(angle: f64, r: Point) -> f64 {
    (r.0 * angle.sin()).atan2(r.1 * angle.cos())
}

/// An arc of the ellipse in `b`, `start` and `sweep` in degrees clockwise.
fn arc(path: &mut Path, b: Rect, start: f64, sweep: f64) {
    let r = (b.width.abs() / 2.0, b.height.abs() / 2.0);
    let centre = (b.x + b.width / 2.0, b.y + b.height / 2.0);
    let sweep = sweep.to_radians().clamp(-TAU, TAU);
    let from = on_ellipse(start.to_radians(), r);
    let to = on_ellipse(start.to_radians() + sweep, r);
    // The turn nearest the one asked for that ends where it does.
    let mut turn = to - from;
    while turn - sweep > PI {
        turn -= TAU;
    }
    while sweep - turn > PI {
        turn += TAU;
    }
    arc_to(path, centre, r, from, turn);
}

/// A cardinal spline through `points` (GDI+ `DrawCurve`): `count` segments
/// from the point `first`.
fn curve(points: &[Point], tension: f64, first: usize, count: usize, closed: bool) -> Path {
    let mut path = Path::new();
    let n = points.len();
    if n < 2 {
        return path;
    }
    let at = |i: isize| {
        let i = if closed {
            i.rem_euclid(n as isize) as usize
        } else {
            i.clamp(0, n as isize - 1) as usize
        };
        points[i]
    };
    let first = first.min(n - 1);
    path.move_to(points[first]);
    let most = if closed { n } else { n - 1 - first };
    for i in first..first + count.min(most) {
        let i = i as isize;
        let (before, from, to, after) = (at(i - 1), at(i), at(i + 1), at(i + 2));
        let k = tension / 3.0;
        path.cubic_to(
            (
                from.0 + (to.0 - before.0) * k,
                from.1 + (to.1 - before.1) * k,
            ),
            (to.0 - (after.0 - from.0) * k, to.1 - (after.1 - from.1) * k),
            to,
        );
    }
    if closed {
        path.close();
    }
    path
}

fn mapped_stops(stops: &[(f64, Rgba)]) -> Stops {
    Stops {
        list: stops.to_vec(),
        space: Space::Srgb,
    }
}

impl Plus {
    pub fn new(most_bytes: usize) -> Plus {
        Plus {
            state: State {
                world: Transform::default(),
                unit: 2,
                scale: 1.0,
                clip: Clip::default(),
            },
            saved: Vec::new(),
            dpi: (96.0, 96.0),
            objects: vec![None; PLACES],
            part: None,
            most_bytes,
        }
    }

    /// Device pixels to a world unit of the page.
    fn page(&self) -> Point {
        (
            self.state.scale * unit_pixels(self.state.unit, self.dpi.0),
            self.state.scale * unit_pixels(self.state.unit, self.dpi.1),
        )
    }

    /// From world units to the picture.
    fn map(&self, gdi: &Gdi<'_>) -> Transform {
        let page = self.page();
        let page = affine(page.0, 0.0, 0.0, page.1, 0.0, 0.0);
        then(&then(&self.state.world, &page), &gdi.device)
    }

    fn object(&self, id: u32) -> Option<Rc<Object>> {
        self.objects.get(id as usize).cloned().flatten()
    }

    fn brush(&self, gdi: &mut Gdi<'_>, id: u32) -> Option<Brush> {
        match self.object(id).as_deref() {
            Some(Object::Brush(brush)) => Some(brush.clone()),
            _ => {
                gdi.out.skip("a fill with a brush never made");
                None
            }
        }
    }

    /// The paint of a brush, whose lengths are world units.
    fn paint(&self, gdi: &Gdi<'_>, brush: &Brush) -> Paint {
        let map = self.map(gdi);
        match brush {
            Brush::Solid(colour) => Paint::Solid(*colour),
            Brush::Hatch {
                rows,
                foreground,
                background,
            } => Paint::Pattern {
                rows: *rows,
                cell: gdi.pixel,
                foreground: *foreground,
                background: *background,
            },
            Brush::Texture {
                image,
                transform,
                mirror,
            } => {
                let size = affine(
                    f64::from(image.width),
                    0.0,
                    0.0,
                    f64::from(image.height),
                    0.0,
                    0.0,
                );
                Paint::Tile {
                    image: std::sync::Arc::clone(image),
                    placement: then(&then(&size, transform), &map),
                    mirror_x: mirror.0,
                    mirror_y: mirror.1,
                }
            }
            Brush::Linear {
                area,
                stops,
                transform,
            } => {
                let map = then(transform, &map);
                let from = map.apply((area.x, area.y));
                let to = map.apply((area.x + area.width, area.y));
                // The bands stay along the box's mapped side, so the line
                // of the gradient is square to that.
                let side = (map.xy, map.yy);
                let across = (-side.1, side.0);
                let square = across.0 * across.0 + across.1 * across.1;
                let along = ((to.0 - from.0) * across.0 + (to.1 - from.1) * across.1) / square;
                let to = if along.is_finite() {
                    (from.0 + across.0 * along, from.1 + across.1 * along)
                } else {
                    to
                };
                Paint::Linear {
                    from,
                    to,
                    stops: mapped_stops(stops),
                }
            }
            Brush::PathGradient {
                outline,
                centre,
                stops,
                transform,
            } => {
                let map = then(transform, &map);
                Paint::PathGradient {
                    outline: map_path(outline, &map),
                    centre: map.apply(*centre),
                    stops: mapped_stops(stops),
                }
            }
        }
    }

    fn fill_with(
        &self,
        gdi: &mut Gdi<'_>,
        path: &Path,
        brush: &Brush,
        rule: FillRule,
    ) -> Result<(), MetafileError> {
        let paint = self.paint(gdi, brush);
        let path = map_path(path, &self.map(gdi));
        gdi.out.fill(&self.state.clip, path, paint, rule)
    }

    /// Fills a path of world units with the brush a fill record names.
    fn fill(
        &self,
        gdi: &mut Gdi<'_>,
        flags: u16,
        brush: u32,
        path: &Path,
        rule: FillRule,
    ) -> Result<(), MetafileError> {
        let brush = if flags & IS_COLOUR != 0 {
            let [b, g, r, a] = brush.to_le_bytes();
            Some(Brush::Solid(Rgba { r, g, b, a }))
        } else {
            self.brush(gdi, brush)
        };
        match brush {
            Some(brush) => self.fill_with(gdi, path, &brush, rule),
            None => Ok(()),
        }
    }

    fn line(&self, gdi: &Gdi<'_>, pen: &Pen) -> (Paint, Stroke) {
        let width = if pen.unit == 0 {
            pen.width * size_of(&self.map(gdi))
        } else {
            pen.width * unit_pixels(pen.unit, self.dpi.0) * gdi.pixel
        };
        let stroke = Stroke {
            width: width.abs().max(gdi.pixel),
            cap: pen.cap,
            join: pen.join,
            dash: pen.dash.clone(),
            head: pen.head,
            tail: pen.tail,
            ..Stroke::default()
        };
        (self.paint(gdi, &pen.brush), stroke)
    }

    /// Strokes a path of world units with the pen in place `id`.
    fn stroke(&self, gdi: &mut Gdi<'_>, id: u16, path: &Path) -> Result<(), MetafileError> {
        let object = self.object(u32::from(id & 0xFF));
        let Some(Object::Pen(pen)) = object.as_deref() else {
            gdi.out.skip("a line with a pen never made");
            return Ok(());
        };
        let (paint, stroke) = self.line(gdi, pen);
        let path = map_path(path, &self.map(gdi));
        gdi.out.stroke(&self.state.clip, path, paint, stroke)
    }

    /// The points of a record, whose count is at `at` and which follow it.
    fn points_at(
        data: Bytes<'_>,
        at: usize,
        from: usize,
        flags: u16,
    ) -> Result<Vec<Point>, MetafileError> {
        let count = data.u32(at)? as usize;
        let coding = Coding::of(flags & SHORTS != 0, flags & RELATIVE != 0);
        Ok(points(data, from, count, coding)?.0)
    }

    fn rects(data: Bytes<'_>, at: usize, flags: u16) -> Result<Vec<Path>, MetafileError> {
        let short = flags & SHORTS != 0;
        let size = if short { 8 } else { 16 };
        let count = data.count(data.u32(at)? as usize, at + 4, size)?;
        (0..count)
            .map(|i| Ok(Path::rect(rect(data, at + 4 + size * i, short)?)))
            .collect()
    }

    /// Cuts `clip` to what lies in the region.
    fn restrict(
        &self,
        gdi: &mut Gdi<'_>,
        clip: &mut Clip,
        region: &Region,
    ) -> Result<(), MetafileError> {
        let map = self.map(gdi);
        let outline = |region: &Region| match region {
            Region::Rect(r) => Some(map_path(&Path::rect(*r), &map)),
            Region::Path(p) => Some(map_path(p, &map)),
            _ => None,
        };
        match region {
            Region::Infinite => {}
            Region::Empty => clip.intersect(Path::rect(Rect {
                x: 0.0,
                y: 0.0,
                width: 0.0,
                height: 0.0,
            }))?,
            Region::Rect(_) | Region::Path(_) => {
                if let Some(path) = outline(region) {
                    clip.intersect(path)?;
                }
            }
            Region::Node(kind, left, right) => match (kind, outline(left), outline(right)) {
                // And.
                (1, _, _) => {
                    self.restrict(gdi, clip, left)?;
                    self.restrict(gdi, clip, right)?;
                }
                // Or of two shapes.
                (2, Some(a), Some(b)) => clip.intersect(Clip::union(&a, &b))?,
                // Exclude, and its mirror, complement.
                (4, _, Some(hole)) => {
                    self.restrict(gdi, clip, left)?;
                    clip.exclude(&hole, gdi.out.around())?;
                }
                (5, Some(hole), _) => {
                    self.restrict(gdi, clip, right)?;
                    clip.exclude(&hole, gdi.out.around())?;
                }
                _ => gdi.out.skip("a region joined in a way that is not drawn"),
            },
        }
        Ok(())
    }

    /// Changes the clip as `mode` (`CombineMode`, 2.1.1.4) says.
    fn combine(
        &mut self,
        gdi: &mut Gdi<'_>,
        mode: u16,
        region: &Region,
    ) -> Result<(), MetafileError> {
        // The path is copied and mapped for every record that names it.
        if let Region::Path(path) = region {
            gdi.out.count(path.segments.len())?;
        }
        let mut clip = self.state.clip.clone();
        match mode {
            // Replace and intersect.
            0 | 1 => {
                if mode == 0 {
                    clip.reset();
                }
                self.restrict(gdi, &mut clip, region)?;
            }
            // Exclude.
            4 => match region {
                Region::Rect(r) => {
                    let hole = map_path(&Path::rect(*r), &self.map(gdi));
                    clip.exclude(&hole, gdi.out.around())?;
                }
                Region::Path(p) => {
                    let hole = map_path(p, &self.map(gdi));
                    clip.exclude(&hole, gdi.out.around())?;
                }
                _ => gdi.out.skip("a clip cut by a joined region"),
            },
            _ => gdi.out.skip("a clip joined or exclusive-or'ed"),
        }
        self.state.clip = clip;
        Ok(())
    }

    fn save(&mut self, id: u32) -> Result<(), MetafileError> {
        if self.saved.len() >= SAVE_DEPTH {
            return Err(MetafileError::TooLarge("saved states"));
        }
        self.saved.push((id, self.state.clone()));
        Ok(())
    }

    fn restore(&mut self, gdi: &mut Gdi<'_>, id: u32) {
        match self.saved.iter().rposition(|(saved, _)| *saved == id) {
            Some(index) => {
                self.saved.truncate(index + 1);
                if let Some((_, state)) = self.saved.pop() {
                    self.state = state;
                }
            }
            None => gdi.out.skip("a restore of a state never saved"),
        }
    }

    fn transform(&mut self, by: Transform, flags: u16) {
        self.state.world = if flags & APPEND != 0 {
            then(&self.state.world, &by)
        } else {
            then(&by, &self.state.world)
        };
    }

    /// `EmfPlusObject` (2.3.5.1), perhaps one of several that make up one
    /// object.
    fn make(
        &mut self,
        gdi: &mut Gdi<'_>,
        flags: u16,
        data: Bytes<'_>,
    ) -> Result<(), MetafileError> {
        let name = flags & !CONTINUED;
        let part = self.part.take().filter(|(of, _)| *of == name);
        let continued = flags & CONTINUED != 0;
        if !continued && part.is_none() {
            return self.place(gdi, name, data);
        }
        let mut all = part.map(|(_, all)| all).unwrap_or_default();
        // Each piece but the last says how long the whole is.
        let (total, chunk) = if continued {
            (Some(data.u32(0)? as usize), data.from(4)?)
        } else {
            (None, data)
        };
        if all.len() + chunk.len() > self.most_bytes {
            return Err(MetafileError::TooLarge("bytes"));
        }
        all.extend_from_slice(chunk.0);
        if total.is_some_and(|total| all.len() < total) {
            self.part = Some((name, all));
            Ok(())
        } else {
            self.place(gdi, name, Bytes(&all))
        }
    }

    fn place(
        &mut self,
        gdi: &mut Gdi<'_>,
        name: u16,
        data: Bytes<'_>,
    ) -> Result<(), MetafileError> {
        let object = objects::read(name >> 8 & 0x7F, data, &mut gdi.out)?;
        let place = self
            .objects
            .get_mut(usize::from(name & 0xFF))
            .ok_or(MetafileError::ObjectTable)?;
        *place = object.map(Rc::new);
        Ok(())
    }

    /// Plays the records of one comment.
    pub fn play(&mut self, gdi: &mut Gdi<'_>, mut records: Bytes<'_>) -> Result<(), MetafileError> {
        while records.len() >= 12 {
            let kind = records.u16(0)?;
            let flags = records.u16(2)?;
            let size = records.u32(4)? as usize;
            let length = records.u32(8)? as usize;
            if size < 12 || !size.is_multiple_of(4) || length > size - 12 {
                return Err(MetafileError::BadRecord(u32::from(kind)));
            }
            let data = Bytes(records.slice(12, length)?);
            records = records.from(size)?;
            // GDI records draw from `EmfPlusGetDC` to the next EMF+ one.
            gdi.silent = false;
            gdi.flush()?;
            gdi.silent = kind != 0x4004;
            self.one(gdi, kind, flags, data)?;
        }
        Ok(())
    }

    fn one(
        &mut self,
        gdi: &mut Gdi<'_>,
        kind: u16,
        flags: u16,
        data: Bytes<'_>,
    ) -> Result<(), MetafileError> {
        let id = u32::from(flags & 0xFF);
        let short = flags & SHORTS != 0;
        match kind {
            0x4001 => {
                self.dpi = (f64::from(data.u32(8)?), f64::from(data.u32(12)?));
                if self.dpi.0 <= 0.0 || self.dpi.1 <= 0.0 {
                    return Err(MetafileError::NoExtent);
                }
            }
            // End of file, comment, get DC, and the settings of how edges,
            // texts and samples are smoothed and mixed.
            0x4002..=0x4004 | 0x401D..=0x4024 | 0x4039 | 0x403A => {}
            0x4008 => self.make(gdi, flags, data)?,
            0x4009 => {
                let colour = Brush::Solid(argb(data, 0)?);
                let path = map_path(&Path::rect(gdi.out.around()), &Transform::default());
                let paint = self.paint(gdi, &colour);
                gdi.out
                    .fill(&self.state.clip, path, paint, FillRule::NonZero)?;
            }
            0x400A => {
                for path in Plus::rects(data, 4, flags)? {
                    self.fill(gdi, flags, data.u32(0)?, &path, FillRule::NonZero)?;
                }
            }
            0x400B => {
                for path in Plus::rects(data, 0, flags)? {
                    self.stroke(gdi, flags, &path)?;
                }
            }
            0x400C => {
                let path = Path::polygon(&Plus::points_at(data, 4, 8, flags)?);
                self.fill(gdi, flags, data.u32(0)?, &path, FillRule::EvenOdd)?;
            }
            0x400D => {
                let points = Plus::points_at(data, 0, 4, flags)?;
                let mut path = Path::polygon(&points);
                if flags & CLOSED == 0 {
                    path.segments.pop();
                }
                self.stroke(gdi, flags, &path)?;
            }
            0x400E => {
                let path = Path::ellipse(rect(data, 4, short)?);
                self.fill(gdi, flags, data.u32(0)?, &path, FillRule::NonZero)?;
            }
            0x400F => self.stroke(gdi, flags, &Path::ellipse(rect(data, 0, short)?))?,
            0x4010 => {
                let b = rect(data, 12, short)?;
                let mut path = Path::new();
                path.move_to((b.x + b.width / 2.0, b.y + b.height / 2.0));
                arc(&mut path, b, data.f32(4)?, data.f32(8)?);
                path.close();
                self.fill(gdi, flags, data.u32(0)?, &path, FillRule::NonZero)?;
            }
            0x4011 | 0x4012 => {
                let b = rect(data, 8, short)?;
                let mut path = Path::new();
                if kind == 0x4011 {
                    path.move_to((b.x + b.width / 2.0, b.y + b.height / 2.0));
                }
                arc(&mut path, b, data.f32(0)?, data.f32(4)?);
                if kind == 0x4011 {
                    path.close();
                }
                self.stroke(gdi, flags, &path)?;
            }
            0x4013 => {
                let object = self.object(id);
                if let Some(Object::Region(region)) = object.as_deref() {
                    let mut clip = self.state.clip.clone();
                    self.restrict(gdi, &mut clip, region)?;
                    let outer = self.state.clip.clone();
                    self.state.clip = clip;
                    let all = Path::rect(gdi.out.around());
                    let map = self.map(gdi);
                    // The whole picture, taken back to world units.
                    let filled = match crate::output::inverse(&map) {
                        Some(back) => self.fill(
                            gdi,
                            flags,
                            data.u32(0)?,
                            &map_path(&all, &back),
                            FillRule::NonZero,
                        ),
                        None => Ok(()),
                    };
                    self.state.clip = outer;
                    filled?;
                } else {
                    gdi.out.skip("a fill of a region never made");
                }
            }
            0x4014 => {
                if let Some(Object::Path(path)) = self.object(id).as_deref() {
                    self.fill(gdi, flags, data.u32(0)?, path, FillRule::EvenOdd)?;
                } else {
                    gdi.out.skip("a fill of a path never made");
                }
            }
            0x4015 => {
                if let Some(Object::Path(path)) = self.object(id).as_deref() {
                    let pen = u16::try_from(data.u32(0)?).unwrap_or(u16::MAX);
                    self.stroke(gdi, pen, path)?;
                } else {
                    gdi.out.skip("a line along a path never made");
                }
            }
            0x4016 => {
                let points = Plus::points_at(data, 8, 12, flags)?;
                let path = curve(&points, data.f32(4)?, 0, points.len(), true);
                let rule = if flags & WINDING != 0 {
                    FillRule::NonZero
                } else {
                    FillRule::EvenOdd
                };
                self.fill(gdi, flags, data.u32(0)?, &path, rule)?;
            }
            0x4017 => {
                let points = Plus::points_at(data, 4, 8, flags)?;
                let path = curve(&points, data.f32(0)?, 0, points.len(), true);
                self.stroke(gdi, flags, &path)?;
            }
            0x4018 => {
                let points = Plus::points_at(data, 12, 16, flags & !RELATIVE)?;
                let (first, count) = (data.u32(4)? as usize, data.u32(8)? as usize);
                let path = curve(&points, data.f32(0)?, first, count, false);
                self.stroke(gdi, flags, &path)?;
            }
            0x4019 => {
                let points = Plus::points_at(data, 0, 4, flags)?;
                if let Some((&first, rest)) = points.split_first() {
                    let mut path = Path::new();
                    path.move_to(first);
                    for c in rest.as_chunks::<3>().0 {
                        path.cubic_to(c[0], c[1], c[2]);
                    }
                    self.stroke(gdi, flags, &path)?;
                }
            }
            0x401A | 0x401B => self.image(gdi, kind == 0x401B, flags, data)?,
            0x401C => self.string(gdi, flags, data)?,
            0x4025 => self.save(data.u32(0)?)?,
            0x4026 | 0x4029 => self.restore(gdi, data.u32(0)?),
            0x4027 => {
                let dest = rect(data, 0, false)?;
                let source = rect(data, 16, false)?;
                self.save(data.u32(32)?)?;
                if source.width != 0.0 && source.height != 0.0 {
                    let fit = affine(
                        dest.width / source.width,
                        0.0,
                        0.0,
                        dest.height / source.height,
                        0.0,
                        0.0,
                    );
                    let map = then(&moving(-source.x, -source.y), &fit);
                    self.transform(then(&map, &moving(dest.x, dest.y)), 0);
                }
            }
            0x4028 => self.save(data.u32(0)?)?,
            0x402A => self.state.world = matrix(data, 0)?,
            0x402B => self.state.world = Transform::default(),
            0x402C => self.transform(matrix(data, 0)?, flags),
            0x402D => self.transform(moving(data.f32(0)?, data.f32(4)?), flags),
            0x402E => {
                let by = affine(data.f32(0)?, 0.0, 0.0, data.f32(4)?, 0.0, 0.0);
                self.transform(by, flags);
            }
            0x402F => {
                let (sin, cos) = data.f32(0)?.to_radians().sin_cos();
                self.transform(affine(cos, sin, -sin, cos, 0.0, 0.0), flags);
            }
            0x4030 => {
                self.state.unit = id;
                self.state.scale = data.f32(0)?;
            }
            0x4031 => self.state.clip.reset(),
            0x4032 => {
                let region = Region::Rect(rect(data, 0, false)?);
                self.combine(gdi, flags >> 8 & 0xF, &region)?;
            }
            0x4033 => {
                if let Some(Object::Path(path)) = self.object(id).as_deref() {
                    self.combine(gdi, flags >> 8 & 0xF, &Region::Path(path.clone()))?;
                }
            }
            0x4034 => {
                if let Some(Object::Region(region)) = self.object(id).as_deref() {
                    self.combine(gdi, flags >> 8 & 0xF, region)?;
                }
            }
            0x4035 => {
                let (x, y) = (data.f32(0)?, data.f32(4)?);
                let map = self.map(gdi);
                let moved = self
                    .state
                    .clip
                    .moved(map.xx * x + map.xy * y, map.yx * x + map.yy * y);
                gdi.out.count(moved)?;
            }
            0x4036 => self.driver_string(gdi, flags, data)?,
            0x4037 => gdi.out.skip("a path stroked and filled at once"),
            0x4038 => gdi.out.skip("an effect on a bitmap"),
            kind => gdi.out.skip(format!("EMF+ record {kind:#06x}")),
        }
        Ok(())
    }

    /// `EmfPlusDrawImage` and `DrawImagePoints` (2.3.4.8, 2.3.4.9).
    fn image(
        &mut self,
        gdi: &mut Gdi<'_>,
        three: bool,
        flags: u16,
        data: Bytes<'_>,
    ) -> Result<(), MetafileError> {
        let object = self.object(u32::from(flags & 0xFF));
        let Some(Object::Image(image)) = object.as_deref() else {
            return Ok(());
        };
        let source = rect(data, 8, false)?;
        // From the unit square to the place in world units.
        let place = if three {
            if data.u32(24)? != 3 {
                return Err(MetafileError::BadRecord(0x401B));
            }
            let points = Plus::points_at(data, 24, 28, flags)?;
            let [a, b, c] =
                <[Point; 3]>::try_from(points).map_err(|_| MetafileError::BadRecord(0x401B))?;
            affine(b.0 - a.0, b.1 - a.1, c.0 - a.0, c.1 - a.1, a.0, a.1)
        } else {
            let to = rect(data, 24, flags & SHORTS != 0)?;
            affine(to.width, 0.0, 0.0, to.height, to.x, to.y)
        };
        let (across, down) = (f64::from(image.width), f64::from(image.height));
        if source.width == 0.0 || source.height == 0.0 {
            return Ok(());
        }
        let crop = Crop {
            left: source.x / across,
            top: source.y / down,
            right: 1.0 - (source.x + source.width) / across,
            bottom: 1.0 - (source.y + source.height) / down,
        };
        let placement = then(&place, &self.map(gdi));
        gdi.out.image(
            &self.state.clip,
            std::sync::Arc::clone(image),
            placement,
            crop,
            1.0,
            BlendMode::Normal,
        )
    }
}
