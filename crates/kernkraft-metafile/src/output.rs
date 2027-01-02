// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! What the players draw into: the steps so far, each under its clip, what
//! was left out, and the running totals held to the limits.

use std::collections::BTreeMap;
use std::rc::Rc;

use kernkraft_scene::{
    BlendMode, Dash, FillRule, Glyph, Paint, Path, Point, Rect, Segment, Step, Stroke, Transform,
};

use std::sync::Arc;

use crate::{Limits, MetafileError, Picture, Skipped};

/// The most clips that lie one inside another: each is a picture of its own
/// when painted.
const CLIP_DEPTH: usize = 16;
/// How far outside the picture a point may lie, in picture sizes. Metafiles
/// draw backgrounds past their edges; a point much further off only costs
/// time to flatten and dash.
const REACH: f64 = 64.0;
/// The most repeats of a dash pattern along one path.
const MOST_DASHES: f64 = 20_000.0;
/// The most dashes of all lines of a picture.
const MOST_ALL_DASHES: f64 = 1_000_000.0;
/// What one glyph counts against the segment limit: about the segments of a
/// Latin letter's outline.
const GLYPH_SEGMENTS: usize = 32;

/// The map that applies `first`, then `next`.
pub(crate) fn then(first: &Transform, next: &Transform) -> Transform {
    Transform {
        xx: next.xx * first.xx + next.xy * first.yx,
        xy: next.xx * first.xy + next.xy * first.yy,
        x0: next.xx * first.x0 + next.xy * first.y0 + next.x0,
        yx: next.yx * first.xx + next.yy * first.yx,
        yy: next.yx * first.xy + next.yy * first.yy,
        y0: next.yx * first.x0 + next.yy * first.y0 + next.y0,
    }
}

pub(crate) fn affine(xx: f64, yx: f64, xy: f64, yy: f64, x0: f64, y0: f64) -> Transform {
    Transform {
        xx,
        xy,
        x0,
        yx,
        yy,
        y0,
    }
}

pub(crate) fn moving(x: f64, y: f64) -> Transform {
    affine(1.0, 0.0, 0.0, 1.0, x, y)
}

/// How much a map lengthens a line, over all directions.
pub(crate) fn size_of(map: &Transform) -> f64 {
    (map.xx * map.yy - map.xy * map.yx).abs().sqrt()
}

pub(crate) fn map_path(path: &Path, map: &Transform) -> Path {
    each_point(path, |p| map.apply(p))
}

fn each_point(path: &Path, mut to: impl FnMut(Point) -> Point) -> Path {
    let segments = path
        .segments
        .iter()
        .map(|segment| match *segment {
            Segment::MoveTo(a) => Segment::MoveTo(to(a)),
            Segment::LineTo(a) => Segment::LineTo(to(a)),
            Segment::QuadTo(a, b) => Segment::QuadTo(to(a), to(b)),
            Segment::CubicTo(a, b, c) => Segment::CubicTo(to(a), to(b), to(c)),
            Segment::Close => Segment::Close,
        })
        .collect();
    Path { segments }
}

fn points(segment: &Segment) -> impl Iterator<Item = Point> {
    let (all, count) = match *segment {
        Segment::MoveTo(a) | Segment::LineTo(a) => ([a, a, a], 1),
        Segment::QuadTo(a, b) => ([a, b, b], 2),
        Segment::CubicTo(a, b, c) => ([a, b, c], 3),
        Segment::Close => ([(0.0, 0.0); 3], 0),
    };
    all.into_iter().take(count)
}

/// The length of the lines through every point, control points included.
fn length(path: &Path) -> f64 {
    let mut total = 0.0;
    let mut last: Option<Point> = None;
    for segment in &path.segments {
        for p in points(segment) {
            if let (Some(a), false) = (last, matches!(segment, Segment::MoveTo(_))) {
                total += (p.0 - a.0).hypot(p.1 - a.1);
            }
            last = Some(p);
        }
    }
    total
}

/// Twice the area the path's points enclose, its sign the way round.
fn area(path: &Path) -> f64 {
    let all: Vec<Point> = path.segments.iter().flat_map(points).collect();
    all.iter()
        .zip(all.iter().cycle().skip(1))
        .map(|(a, b)| a.0 * b.1 - b.0 * a.1)
        .sum()
}

/// The same contours, each run the other way.
fn reversed(path: &Path) -> Path {
    let mut out = Path::new();
    let mut contour: Vec<Segment> = Vec::new();
    let finish = |contour: &mut Vec<Segment>, out: &mut Path| {
        let ends: Vec<Point> = contour.iter().filter_map(|s| points(s).last()).collect();
        let Some(&last) = ends.last() else {
            contour.clear();
            return;
        };
        out.move_to(last);
        for (index, segment) in contour.iter().enumerate().skip(1).rev() {
            let to = ends.get(index - 1).copied().unwrap_or(last);
            match *segment {
                Segment::LineTo(_) => out.line_to(to),
                Segment::QuadTo(a, _) => out.quad_to(a, to),
                Segment::CubicTo(a, b, _) => out.cubic_to(b, a, to),
                Segment::MoveTo(_) | Segment::Close => {}
            }
        }
        out.close();
        contour.clear();
    };
    for segment in &path.segments {
        match segment {
            Segment::MoveTo(_) => {
                finish(&mut contour, &mut out);
                contour.push(*segment);
            }
            Segment::Close => finish(&mut contour, &mut out),
            _ => contour.push(*segment),
        }
    }
    finish(&mut contour, &mut out);
    out
}

/// The box a path is, if it is one with level sides.
fn level_box(path: &Path) -> Option<Rect> {
    let [Segment::MoveTo(a), Segment::LineTo(b), Segment::LineTo(c), Segment::LineTo(d), Segment::Close] =
        path.segments[..]
    else {
        return None;
    };
    let across = a.1 == b.1 && b.0 == c.0 && c.1 == d.1 && d.0 == a.0;
    let down = a.0 == b.0 && b.1 == c.1 && c.0 == d.0 && d.1 == a.1;
    (across || down).then(|| Rect {
        x: a.0.min(c.0),
        y: a.1.min(c.1),
        width: (c.0 - a.0).abs(),
        height: (c.1 - a.1).abs(),
    })
}

/// The map that undoes `map`, unless it flattens the plane.
pub(crate) fn inverse(map: &Transform) -> Option<Transform> {
    let determinant = map.xx * map.yy - map.xy * map.yx;
    if !determinant.is_normal() {
        return None;
    }
    let (xx, xy) = (map.yy / determinant, -map.xy / determinant);
    let (yx, yy) = (-map.yx / determinant, map.xx / determinant);
    Some(affine(
        xx,
        yx,
        xy,
        yy,
        -(xx * map.x0 + xy * map.y0),
        -(yx * map.x0 + yy * map.y0),
    ))
}

/// The clip in force, in picture space: what lies inside every path. The
/// paths are shared, so a saved or changed state copies none of them.
#[derive(Clone, Default)]
pub(crate) struct Clip(Rc<Vec<Rc<Path>>>);

impl Clip {
    pub fn reset(&mut self) {
        self.0 = Rc::default();
    }

    pub fn replace(&mut self, path: Path) {
        self.0 = Rc::new(vec![Rc::new(path)]);
    }

    /// Both shapes as one, wound the same way so that where they overlap
    /// stays inside.
    pub fn union(a: &Path, b: &Path) -> Path {
        let mut path = a.clone();
        if area(a).signum() == area(b).signum() {
            path.segments.extend(b.segments.iter().copied());
        } else {
            path.segments.extend(reversed(b).segments);
        }
        path
    }

    pub fn intersect(&mut self, path: Path) -> Result<(), MetafileError> {
        let paths = Rc::make_mut(&mut self.0);
        if let (Some(last), Some(new)) = (paths.last_mut(), level_box(&path)) {
            if let Some(old) = level_box(last) {
                let x = old.x.max(new.x);
                let y = old.y.max(new.y);
                *last = Rc::new(Path::rect(Rect {
                    x,
                    y,
                    width: ((old.x + old.width).min(new.x + new.width) - x).max(0.0),
                    height: ((old.y + old.height).min(new.y + new.height) - y).max(0.0),
                }));
                return Ok(());
            }
        }
        if paths.len() >= CLIP_DEPTH {
            return Err(MetafileError::TooLarge("clips inside one another"));
        }
        paths.push(Rc::new(path));
        Ok(())
    }

    /// Cuts `hole` out: a box far larger than the picture with the hole's
    /// contours wound against it.
    pub fn exclude(&mut self, hole: &Path, around: Rect) -> Result<(), MetafileError> {
        let mut path = Path::rect(around);
        let against = area(&path).signum();
        let mut hole = hole.clone();
        if area(&hole).signum() == against {
            hole = reversed(&hole);
        }
        path.segments.extend(hole.segments);
        self.intersect(path)
    }

    /// Moves the clip, and says how many segments that took.
    pub fn moved(&mut self, x: f64, y: f64) -> usize {
        for path in Rc::make_mut(&mut self.0) {
            *path = Rc::new(map_path(path, &moving(x, y)));
        }
        self.segments()
    }

    fn segments(&self) -> usize {
        self.0.iter().map(|path| path.segments.len()).sum()
    }
}

/// What a paint adds to a step: the outline and the colours it carries.
fn weight(paint: &Paint) -> usize {
    match paint {
        Paint::Linear { stops, .. } | Paint::Radial { stops, .. } | Paint::Rect { stops, .. } => {
            stops.list.len()
        }
        Paint::PathGradient { outline, stops, .. } => outline.segments.len() + stops.list.len(),
        Paint::Solid(_) | Paint::Pattern { .. } | Paint::Tile { .. } => 0,
    }
}

pub(crate) struct Output {
    width: f64,
    height: f64,
    limits: Limits,
    items: Vec<(Clip, Step)>,
    skipped: BTreeMap<String, u32>,
    segments: usize,
    /// Dashes of all patterned lines together.
    dashes: f64,
    pixels: u64,
}

impl Output {
    pub fn new(width: f64, height: f64, limits: Limits) -> Result<Output, MetafileError> {
        if !(width.is_finite() && height.is_finite() && width > 0.0 && height > 0.0) {
            return Err(MetafileError::NoExtent);
        }
        Ok(Output {
            width,
            height,
            limits,
            items: Vec::new(),
            skipped: BTreeMap::new(),
            segments: 0,
            dashes: 0.0,
            pixels: 0,
        })
    }

    pub fn skip(&mut self, what: impl Into<String>) {
        let count = self.skipped.entry(what.into()).or_insert(0);
        *count = count.saturating_add(1);
    }

    /// A box that holds anything a clip may hold.
    pub fn around(&self) -> Rect {
        let reach = REACH * self.width.max(self.height);
        Rect {
            x: -reach,
            y: -reach,
            width: 2.0 * reach,
            height: 2.0 * reach,
        }
    }

    /// Counts work on paths against the segment limit.
    pub fn count(&mut self, segments: usize) -> Result<(), MetafileError> {
        self.segments = self.segments.saturating_add(segments);
        if self.segments > self.limits.segments {
            return Err(MetafileError::TooLarge("path segments"));
        }
        Ok(())
    }

    /// How many more pixels of bitmaps may be decoded.
    pub fn pixels_left(&self) -> u64 {
        self.limits.image_pixels - self.pixels
    }

    pub fn take_pixels(&mut self, pixels: u64) -> Result<(), MetafileError> {
        if pixels > self.pixels_left() {
            return Err(MetafileError::TooLarge("bitmap pixels"));
        }
        self.pixels += pixels;
        Ok(())
    }

    /// The path with its points finite and within reach of the picture.
    fn held(&mut self, path: Path) -> Result<Path, MetafileError> {
        self.count(path.segments.len())?;
        let around = self.around();
        let (mut finite, mut far) = (true, false);
        let held = each_point(&path, |(x, y)| {
            finite &= x.is_finite() && y.is_finite();
            let p = (x.clamp(around.x, -around.x), y.clamp(around.y, -around.y));
            far |= p != (x, y);
            p
        });
        if !finite {
            return Err(MetafileError::BadGeometry);
        }
        if far {
            self.skip("points far outside the picture, drawn nearer");
        }
        Ok(held)
    }

    /// Keeps a step under its clip. The clip is written out again wherever it
    /// changes, so it is counted there.
    fn push(&mut self, clip: &Clip, step: Step) -> Result<(), MetafileError> {
        let changed = self
            .items
            .last()
            .is_none_or(|(last, _)| !Rc::ptr_eq(&last.0, &clip.0));
        self.count(1 + if changed { clip.segments() } else { 0 })?;
        self.items.push((clip.clone(), step));
        Ok(())
    }

    pub fn fill(
        &mut self,
        clip: &Clip,
        path: Path,
        paint: Paint,
        rule: FillRule,
    ) -> Result<(), MetafileError> {
        let path = self.held(path)?;
        self.count(weight(&paint))?;
        self.push(clip, Step::Fill { path, paint, rule })
    }

    pub fn stroke(
        &mut self,
        clip: &Clip,
        path: Path,
        paint: Paint,
        mut stroke: Stroke,
    ) -> Result<(), MetafileError> {
        let path = self.held(path)?;
        stroke.width = stroke.width.min(self.width.max(self.height));
        if !stroke.width.is_finite() {
            return Err(MetafileError::BadGeometry);
        }
        if let Dash::Custom(pattern) = &stroke.dash {
            let period: f64 = pattern.iter().map(|(on, off)| on + off).sum();
            // Each dash is painted on its own, so all of them together are
            // held too.
            let dashes = length(&path) / (period * stroke.width);
            if dashes > MOST_DASHES {
                self.skip("a dash pattern too fine for its line, drawn solid");
                stroke.dash = Dash::Solid;
            } else if self.dashes + dashes > MOST_ALL_DASHES {
                self.skip("more dashes than a picture may hold, the rest drawn solid");
                stroke.dash = Dash::Solid;
            } else if dashes.is_finite() {
                self.dashes += dashes;
            }
        }
        self.count(weight(&paint))?;
        self.push(
            clip,
            Step::Stroke {
                path,
                paint,
                stroke,
            },
        )
    }

    pub fn glyphs(
        &mut self,
        clip: &Clip,
        face: std::sync::Arc<kernkraft_scene::Face>,
        mut glyphs: Vec<Glyph>,
        paint: Paint,
        transform: Transform,
    ) -> Result<(), MetafileError> {
        self.count(glyphs.len().saturating_mul(GLYPH_SEGMENTS))?;
        let t = &transform;
        if ![t.xx, t.xy, t.x0, t.yx, t.yy, t.y0]
            .iter()
            .all(|v| v.is_finite())
        {
            return Err(MetafileError::BadGeometry);
        }
        let around = self.around();
        let size = size_of(t);
        glyphs.retain(|g| {
            let at = t.apply((g.x, g.y));
            g.size.is_finite()
                && g.size * size <= -around.x
                && at.0.abs() <= -around.x
                && at.1.abs() <= -around.y
        });
        if glyphs.is_empty() {
            return Ok(());
        }
        self.count(weight(&paint))?;
        self.push(
            clip,
            Step::Glyphs {
                face,
                glyphs,
                // A metafile's glyphs are not kept with their characters.
                text: Arc::default(),
                paint,
                transform,
            },
        )
    }

    /// A picture placed so that `placement` takes the unit square to it, its
    /// colours meeting those under it as `blend` says.
    pub fn image(
        &mut self,
        clip: &Clip,
        image: std::sync::Arc<kernkraft_scene::Bitmap>,
        placement: Transform,
        crop: kernkraft_scene::Crop,
        opacity: f64,
        blend: BlendMode,
    ) -> Result<(), MetafileError> {
        // The corners stand for the picture in the checks of a path.
        let corners = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)].map(|p| placement.apply(p));
        let around = self.around();
        if !corners
            .iter()
            .all(|p| p.0.abs() <= -around.x && p.1.abs() <= -around.y)
        {
            self.skip("a bitmap far larger than the picture");
            return Ok(());
        }
        self.count(corners.len())?;
        let mut step = Step::Image {
            image,
            placement,
            crop,
            adjust: kernkraft_scene::Adjust::default(),
        };
        if opacity < 1.0 || blend != BlendMode::Normal {
            step = Step::Group {
                steps: vec![step],
                opacity,
                blend,
                clip: None,
                effects: Vec::new(),
            };
        }
        self.push(clip, step)
    }

    /// The steps grouped under their clips, all of them within the picture.
    pub fn finish(self) -> Picture {
        let group = |steps, clip| Step::Group {
            steps,
            opacity: 1.0,
            blend: BlendMode::Normal,
            clip: Some(clip),
            effects: Vec::new(),
        };
        let mut steps = Vec::new();
        let mut items = self.items.into_iter().peekable();
        while let Some((clip, step)) = items.next() {
            let mut run = vec![step];
            while let Some((_, step)) = items.next_if(|(next, _)| Rc::ptr_eq(&next.0, &clip.0)) {
                run.push(step);
            }
            for path in clip.0.iter().rev() {
                run = vec![group(run, Path::clone(path))];
            }
            steps.extend(run);
        }
        if !steps.is_empty() {
            let frame = Path::rect(Rect {
                x: 0.0,
                y: 0.0,
                width: self.width,
                height: self.height,
            });
            steps = vec![group(steps, frame)];
        }
        Picture {
            steps,
            width: self.width,
            height: self.height,
            skipped: self
                .skipped
                .into_iter()
                .map(|(what, count)| Skipped { what, count })
                .collect(),
        }
    }
}
