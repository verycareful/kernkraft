// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! What the GDI drawing records draw: shapes with the pen and brush, regions
//! and bitmaps.

use std::f64::consts::TAU;
use std::sync::Arc;

use kernkraft_scene::{
    Bitmap, BlendMode, Cap, Crop, Dash, FillRule, Join, Paint, Path, Point, Rect, Rgba, Stroke,
    Transform,
};

use crate::gdi::{Box4, Brush, Gdi};
use crate::output::{affine, map_path, size_of, then};
use crate::MetafileError;

/// Raster operations ([MS-WMF] 2.1.1.31).
pub(crate) const SRC_COPY: u32 = 0x00CC_0020;
const PAT_COPY: u32 = 0x00F0_0021;
const BLACKNESS: u32 = 0x0000_0042;
const WHITENESS: u32 = 0x00FF_0062;
const DST_COPY: u32 = 0x00AA_0029;
const SRC_AND: u32 = 0x0088_00C6;
const SRC_PAINT: u32 = 0x00EE_0086;
const SRC_INVERT: u32 = 0x0066_0046;
/// The binary raster operation that leaves the picture as it is.
const R2_NOP: u32 = 11;
const R2_COPY_PEN: u32 = 13;

/// The dashes of the cosmetic pen styles in device pixels, and of the
/// geometric ones in pen widths, as GDI draws them.
const COSMETIC: [&[(f64, f64)]; 4] = [
    &[(18.0, 6.0)],
    &[(3.0, 3.0)],
    &[(9.0, 6.0), (3.0, 6.0)],
    &[(9.0, 3.0), (3.0, 3.0), (3.0, 3.0)],
];
const GEOMETRIC: [&[(f64, f64)]; 4] = [
    &[(3.0, 1.0)],
    &[(1.0, 1.0)],
    &[(3.0, 1.0), (1.0, 1.0)],
    &[(3.0, 1.0), (1.0, 1.0), (1.0, 1.0)],
];

/// The 8 by 8 rows of the six hatch styles ([MS-WMF] 2.1.1.12).
pub(crate) const HATCHES: [[u8; 8]; 6] = [
    [0, 0, 0, 0xFF, 0, 0, 0, 0],
    [0x08; 8],
    [0x80, 0x40, 0x20, 0x10, 0x08, 0x04, 0x02, 0x01],
    [0x01, 0x02, 0x04, 0x08, 0x10, 0x20, 0x40, 0x80],
    [0x08, 0x08, 0x08, 0xFF, 0x08, 0x08, 0x08, 0x08],
    [0x81, 0x42, 0x24, 0x18, 0x18, 0x24, 0x42, 0x81],
];

/// How an arc is closed.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Arc3 {
    Open,
    Chord,
    Pie,
}

/// Adds the arc of the ellipse of centre `c` and radii `r` from angle `from`
/// through `sweep`, both in radians, clockwise as `y` runs down. The path
/// goes to the arc's start by a line, or a move when it is empty.
pub(crate) fn arc_to(path: &mut Path, c: Point, r: Point, from: f64, sweep: f64) {
    let sweep = sweep.clamp(-TAU, TAU);
    let pieces = (sweep.abs() / (TAU / 4.0)).ceil().max(1.0);
    let step = sweep / pieces;
    // The control points' distance that fits a cubic to an arc of `step`.
    let k = 4.0 / 3.0 * (step / 4.0).tan();
    let at = |a: f64| (c.0 + r.0 * a.cos(), c.1 + r.1 * a.sin());
    let along = |a: f64| (-r.0 * a.sin() * k, r.1 * a.cos() * k);
    let start = at(from);
    if path.segments.is_empty() {
        path.move_to(start);
    } else {
        path.line_to(start);
    }
    for piece in 0..pieces as u32 {
        let a = from + step * f64::from(piece);
        let (p, q) = (at(a), at(a + step));
        let (dp, dq) = (along(a), along(a + step));
        path.cubic_to((p.0 + dp.0, p.1 + dp.1), (q.0 - dq.0, q.1 - dq.1), q);
    }
}

fn level(b: Box4) -> Rect {
    Rect {
        x: b[0].min(b[2]),
        y: b[1].min(b[3]),
        width: (b[2] - b[0]).abs(),
        height: (b[3] - b[1]).abs(),
    }
}

/// A rectangle with its corners rounded by ellipses `width` by `height`.
fn rounded(r: Rect, width: f64, height: f64) -> Path {
    let rx = (width.abs() / 2.0).min(r.width / 2.0);
    let ry = (height.abs() / 2.0).min(r.height / 2.0);
    if rx <= 0.0 || ry <= 0.0 {
        return Path::rect(r);
    }
    let quarter = TAU / 4.0;
    let (left, top) = (r.x + rx, r.y + ry);
    let (right, bottom) = (r.x + r.width - rx, r.y + r.height - ry);
    let mut path = Path::new();
    for (centre, turn) in [
        ((right, top), 3.0),
        ((right, bottom), 0.0),
        ((left, bottom), 1.0),
        ((left, top), 2.0),
    ] {
        arc_to(&mut path, centre, (rx, ry), turn * quarter, quarter);
    }
    path.close();
    path
}

/// A source picture of a blit: the bitmap and the part of it taken, as left,
/// top, width and height in its pixels.
pub(crate) struct Source {
    pub image: Arc<Bitmap>,
    pub part: Box4,
}

#[derive(Clone)]
struct Drawn {
    image: Arc<Bitmap>,
    placement: Transform,
    crop: Crop,
}

impl Drawn {
    fn fits(&self, other: &Drawn) -> bool {
        self.placement == other.placement
            && self.crop == other.crop
            && self.image.width == other.image.width
            && self.image.height == other.image.height
    }

    /// The picture, clear where `mask` is white.
    fn masked(mut self, mask: &Bitmap) -> Drawn {
        let mut image = (*self.image).clone();
        for (p, m) in image
            .rgba
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(mask.rgba.as_chunks::<4>().0.iter())
        {
            let light = (u32::from(m[0]) + u32::from(m[1]) + u32::from(m[2])) / 3;
            p[3] = 255 - light as u8;
        }
        self.image = Arc::new(image);
        self
    }
}

/// Blits that may be halves of a transparent picture: a mask ANDed and the
/// picture ORed over it, or the picture XORed, the mask ANDed and the
/// picture XORed again.
#[derive(Default)]
pub(crate) struct Pending {
    and: Option<Drawn>,
    xor: Option<Drawn>,
}

impl Gdi<'_> {
    /// Draws what waits for a second half that will not come.
    pub fn flush(&mut self) -> Result<(), MetafileError> {
        if self.pending.xor.take().is_some() {
            self.out.skip("an XOR of a bitmap");
        }
        if let Some(mask) = self.pending.and.take() {
            self.put(mask, 1.0, BlendMode::Multiply)?;
        }
        Ok(())
    }

    fn put(&mut self, d: Drawn, opacity: f64, blend: BlendMode) -> Result<(), MetafileError> {
        self.out
            .image(&self.dc.clip, d.image, d.placement, d.crop, opacity, blend)
    }

    fn brush_paint(&mut self, brush: &Brush) -> Option<Paint> {
        let pixel = self.pixel;
        match brush {
            Brush::Null => None,
            Brush::Solid(colour) => Some(Paint::Solid(self.colour(*colour))),
            Brush::Hatch(style, colour) => {
                let rows = match HATCHES.get(*style as usize) {
                    Some(rows) => *rows,
                    None => {
                        self.out.skip("an unknown hatch style, drawn as lines");
                        HATCHES[0]
                    }
                };
                let background = if self.dc.opaque {
                    self.colour(self.dc.bk_colour)
                } else {
                    Rgba {
                        a: 0,
                        ..Rgba::BLACK
                    }
                };
                Some(Paint::Pattern {
                    rows,
                    cell: pixel,
                    foreground: self.colour(*colour),
                    background,
                })
            }
            Brush::Pattern(image) => Some(Paint::Tile {
                placement: affine(
                    f64::from(image.width) * pixel,
                    0.0,
                    0.0,
                    f64::from(image.height) * pixel,
                    0.0,
                    0.0,
                ),
                image: Arc::clone(image),
                mirror_x: false,
                mirror_y: false,
            }),
        }
    }

    /// The selected pen as a line in the picture, or nothing for the null
    /// pen.
    fn pen(&mut self) -> Option<(Paint, Stroke)> {
        let pen = self.dc.pen.clone();
        let line = pen.style & 0xF;
        if line == 5 {
            return None;
        }
        let pixel = self.pixel;
        let width = (pen.width.abs() * size_of(&self.map())).max(pixel);
        let wide = width > pixel;
        let dash = match line {
            1..=4 => {
                let table = if wide { GEOMETRIC } else { COSMETIC };
                Dash::Custom(table[line as usize - 1].to_vec())
            }
            7 if !pen.dashes.is_empty() => {
                let unit = size_of(&self.map()) / width;
                let lengths: Vec<f64> = pen.dashes.iter().map(|d| (d * unit).max(0.0)).collect();
                Dash::Custom(
                    lengths
                        .chunks(2)
                        .map(|c| (c[0], c.get(1).copied().unwrap_or(c[0])))
                        .collect(),
                )
            }
            _ => Dash::Solid,
        };
        let cap = match pen.style & 0x0F00 {
            0x0100 => Cap::Square,
            0x0200 => Cap::Flat,
            _ => Cap::Round,
        };
        let join = match pen.style & 0xF000 {
            0x1000 => Join::Bevel,
            0x2000 => Join::Miter {
                limit: self.dc.miter,
            },
            _ => Join::Round,
        };
        let stroke = Stroke {
            width,
            cap,
            join,
            dash,
            ..Stroke::default()
        };
        Some((Paint::Solid(self.colour(pen.colour)), stroke))
    }

    /// Fills and strokes a path of the picture's space.
    pub fn draw(&mut self, path: Path, fill: bool, stroke: bool) -> Result<(), MetafileError> {
        if self.silent || path.segments.is_empty() {
            return Ok(());
        }
        self.flush()?;
        if self.dc.rop2 == R2_NOP {
            return Ok(());
        }
        if self.dc.rop2 != R2_COPY_PEN {
            self.out.skip("a binary raster operation, drawn as a copy");
        }
        let brush = self.dc.brush.clone();
        if let Some(paint) = self.brush_paint(&brush).filter(|_| fill) {
            self.out
                .fill(&self.dc.clip, path.clone(), paint, self.dc.rule)?;
        }
        if let Some((paint, line)) = self.pen().filter(|_| stroke) {
            self.out.stroke(&self.dc.clip, path, paint, line)?;
        }
        Ok(())
    }

    /// A shape in logical units: drawn, or added to the open path.
    pub fn shape(&mut self, path: Path, fill: bool, stroke: bool) -> Result<(), MetafileError> {
        let path = map_path(&path, &self.map());
        if self.bracket {
            self.path.segments.extend(path.segments);
            Ok(())
        } else {
            self.draw(path, fill, stroke)
        }
    }

    pub fn rectangle(&mut self, b: Box4) -> Result<(), MetafileError> {
        self.shape(Path::rect(level(b)), true, true)
    }

    pub fn ellipse(&mut self, b: Box4) -> Result<(), MetafileError> {
        self.shape(Path::ellipse(level(b)), true, true)
    }

    pub fn round_rectangle(&mut self, b: Box4, corner: Point) -> Result<(), MetafileError> {
        self.shape(rounded(level(b), corner.0, corner.1), true, true)
    }

    /// The angles of an arc of the box `b` between the radials to `start` and
    /// `end`, as start and sweep.
    fn radials(&self, b: Box4, start: Point, end: Point) -> (Point, Point, f64, f64) {
        let r = level(b);
        let radii = (r.width / 2.0, r.height / 2.0);
        let centre = (r.x + radii.0, r.y + radii.1);
        let angle = |p: Point| {
            ((p.1 - centre.1) / radii.1.max(f64::MIN_POSITIVE))
                .atan2((p.0 - centre.0) / radii.0.max(f64::MIN_POSITIVE))
        };
        let from = angle(start);
        let mut sweep = angle(end) - from;
        // Anticlockwise on the screen is falling angles, `y` running down.
        if self.dc.clockwise {
            if sweep <= 0.0 {
                sweep += TAU;
            }
        } else if sweep >= 0.0 {
            sweep -= TAU;
        }
        (centre, radii, from, sweep)
    }

    pub fn arc(
        &mut self,
        b: Box4,
        start: Point,
        end: Point,
        kind: Arc3,
    ) -> Result<(), MetafileError> {
        let (centre, radii, from, sweep) = self.radials(b, start, end);
        let mut path = Path::new();
        if kind == Arc3::Pie {
            path.move_to(centre);
        }
        arc_to(&mut path, centre, radii, from, sweep);
        if kind != Arc3::Open {
            path.close();
        }
        self.shape(path, kind != Arc3::Open, true)
    }

    /// `ArcTo`: a line from the position to the arc, then the arc.
    pub fn arc_from(&mut self, b: Box4, start: Point, end: Point) -> Result<(), MetafileError> {
        let (centre, radii, from, sweep) = self.radials(b, start, end);
        self.arc_from_position(centre, radii, from, sweep)
    }

    /// Starts the figure at the current position unless the open path is
    /// already there.
    fn pen_down(&mut self, path: &mut Path) {
        let at = self.map().apply(self.dc.position);
        let end = self.path.segments.last().and_then(|s| match *s {
            kernkraft_scene::Segment::MoveTo(p) | kernkraft_scene::Segment::LineTo(p) => Some(p),
            kernkraft_scene::Segment::QuadTo(_, p) => Some(p),
            kernkraft_scene::Segment::CubicTo(_, _, p) => Some(p),
            kernkraft_scene::Segment::Close => None,
        });
        if !self.bracket || end != Some(at) {
            path.move_to(self.dc.position);
        }
    }

    fn extend(&mut self, path: Path, position: Point) -> Result<(), MetafileError> {
        let mut mapped = map_path(&path, &self.map());
        self.dc.position = position;
        if self.bracket {
            self.path.segments.append(&mut mapped.segments);
            Ok(())
        } else {
            self.draw(mapped, false, true)
        }
    }

    /// Lines from the current position through `points`.
    pub fn lines_to(&mut self, points: &[Point]) -> Result<(), MetafileError> {
        let Some(&last) = points.last() else {
            return Ok(());
        };
        let mut path = Path::new();
        self.pen_down(&mut path);
        for &p in points {
            path.line_to(p);
        }
        self.extend(path, last)
    }

    /// Curves from the current position, three points each.
    pub fn curves_to(&mut self, points: &[Point]) -> Result<(), MetafileError> {
        let mut path = Path::new();
        self.pen_down(&mut path);
        let mut last = self.dc.position;
        for c in points.as_chunks::<3>().0 {
            path.cubic_to(c[0], c[1], c[2]);
            last = c[2];
        }
        self.extend(path, last)
    }

    pub fn arc_from_position(
        &mut self,
        centre: Point,
        radii: Point,
        from: f64,
        sweep: f64,
    ) -> Result<(), MetafileError> {
        let mut path = Path::new();
        self.pen_down(&mut path);
        arc_to(&mut path, centre, radii, from, sweep);
        let a = from + sweep;
        let end = (centre.0 + radii.0 * a.cos(), centre.1 + radii.1 * a.sin());
        self.extend(path, end)
    }

    pub fn move_to(&mut self, to: Point) {
        self.dc.position = to;
        if self.bracket {
            let at = self.map().apply(to);
            self.path.move_to(at);
        }
    }

    pub fn close_figure(&mut self) {
        if self.bracket {
            self.path.close();
        }
    }

    pub fn polygons(&mut self, all: &[Vec<Point>]) -> Result<(), MetafileError> {
        let mut path = Path::new();
        for points in all.iter().filter(|p| p.len() > 1) {
            path.segments.extend(Path::polygon(points).segments);
        }
        self.shape(path, true, true)
    }

    /// Open lines, or curves of three points after the first.
    pub fn open(&mut self, points: &[Point], curved: bool) -> Result<(), MetafileError> {
        let Some((&first, rest)) = points.split_first() else {
            return Ok(());
        };
        let mut path = Path::new();
        path.move_to(first);
        if curved {
            for c in rest.as_chunks::<3>().0 {
                path.cubic_to(c[0], c[1], c[2]);
            }
        } else {
            for &p in rest {
                path.line_to(p);
            }
        }
        self.shape(path, false, true)
    }

    /// The boxes of a region, in logical units, as one path of the picture.
    pub fn region(&self, boxes: &[Box4]) -> Path {
        let mut path = Path::new();
        for &b in boxes {
            path.segments.extend(Path::rect(level(b)).segments);
        }
        map_path(&path, &self.map())
    }

    pub fn fill_region(&mut self, boxes: &[Box4], brush: &Brush) -> Result<(), MetafileError> {
        if self.silent {
            return Ok(());
        }
        self.flush()?;
        // With nothing to paint no path is built: only what is filled is
        // counted against the limits.
        if let Some(paint) = self.brush_paint(brush) {
            let path = self.region(boxes);
            self.out
                .fill(&self.dc.clip, path, paint, FillRule::NonZero)?;
        }
        Ok(())
    }

    /// Draws `b` of the destination, in logical units, by the raster
    /// operation `rop`.
    pub fn blit(
        &mut self,
        b: Box4,
        source: Option<Source>,
        rop: u32,
        opacity: f64,
    ) -> Result<(), MetafileError> {
        if self.silent {
            return Ok(());
        }
        let brush = match rop {
            PAT_COPY => Some(self.dc.brush.clone()),
            BLACKNESS => Some(Brush::Solid(0)),
            WHITENESS => Some(Brush::Solid(0x00FF_FFFF)),
            DST_COPY => return Ok(()),
            _ => None,
        };
        if let Some(brush) = brush {
            return self.fill_region(&[b], &brush);
        }
        let Some(Source { image, mut part }) = source else {
            self.out.skip(format!("raster operation {rop:#010X}"));
            return Ok(());
        };
        let [x, y, x1, y1] = b;
        let (mut x, mut w) = (x, x1 - x);
        let (mut y, mut h) = (y, y1 - y);
        // A source taken backwards mirrors the destination.
        if part[2] < 0.0 {
            part = [part[0] + part[2], part[1], -part[2], part[3]];
            (x, w) = (x + w, -w);
        }
        if part[3] < 0.0 {
            part = [part[0], part[1] + part[3], part[2], -part[3]];
            (y, h) = (y + h, -h);
        }
        let (across, down) = (f64::from(image.width), f64::from(image.height));
        if part[2] == 0.0 || part[3] == 0.0 || w == 0.0 || h == 0.0 {
            return Ok(());
        }
        let drawn = Drawn {
            placement: then(&affine(w, 0.0, 0.0, h, x, y), &self.map()),
            crop: Crop {
                left: part[0] / across,
                top: part[1] / down,
                right: 1.0 - (part[0] + part[2]) / across,
                bottom: 1.0 - (part[1] + part[3]) / down,
            },
            image,
        };
        match rop {
            SRC_COPY => {
                self.flush()?;
                self.put(drawn, opacity, BlendMode::Normal)
            }
            SRC_AND => {
                let first = self.pending.xor.as_ref();
                if self.pending.and.is_none() && first.is_some_and(|x| x.fits(&drawn)) {
                    self.pending.and = Some(drawn);
                    return Ok(());
                }
                self.flush()?;
                self.pending.and = Some(drawn);
                Ok(())
            }
            SRC_PAINT => match self.pending.and.take() {
                Some(mask) if mask.fits(&drawn) && self.pending.xor.is_none() => {
                    self.put(drawn.masked(&mask.image), opacity, BlendMode::Normal)
                }
                other => {
                    self.pending.and = other;
                    self.flush()?;
                    self.put(drawn, opacity, BlendMode::Screen)
                }
            },
            SRC_INVERT => match (self.pending.xor.take(), self.pending.and.take()) {
                (Some(first), Some(mask)) if first.fits(&drawn) && mask.fits(&drawn) => {
                    self.put(drawn.masked(&mask.image), opacity, BlendMode::Normal)
                }
                (xor, and) => {
                    self.pending = Pending { xor, and };
                    self.flush()?;
                    self.pending.xor = Some(drawn);
                    Ok(())
                }
            },
            _ => {
                self.out.skip(format!("raster operation {rop:#010X}"));
                Ok(())
            }
        }
    }
}
