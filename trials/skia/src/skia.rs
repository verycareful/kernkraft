// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The scene's drawing steps painted by Skia, on the CPU or on the GPU, with
//! the pixels read back as premultiplied RGBA. It covers only the steps the
//! probe's slides use; anything else is an error, never skipped.

use std::collections::HashMap;
use std::sync::Arc;

use kernkraft_font::{Program, Segment as GlyphSegment};
use kernkraft_scene::{
    Bitmap, BlendMode, Cap, Effect, Face, FillRule, Glyph, Join, Layer, Paint as ScenePaint, Path,
    Pixels, Rgba, Segment, Step, Transform,
};
use skia_safe as sk;
use skia_safe::{gpu, image_filters as filters};

use crate::egl;
use crate::Outcome;

pub enum Text {
    /// Glyph outlines from kernkraft's own font reading: Skia reads no font.
    Paths,
    /// Skia's own glyph drawing, so Skia (FreeType) reads the font's bytes.
    Font,
}

struct Gpu {
    // Dropped before the EGL context it draws with.
    direct: gpu::DirectContext,
    egl: egl::Context,
}

pub struct Skia {
    gpu: Option<Gpu>,
    text: Text,
    /// Outlines in ems, `y` down. Each entry keeps its face, so that the
    /// address in the key stays its own.
    outlines: HashMap<(usize, u16), (Arc<Face>, Option<sk::Path>)>,
    typefaces: HashMap<usize, (Arc<Face>, sk::Typeface)>,
    images: HashMap<usize, (Arc<Bitmap>, sk::Image)>,
}

struct Region {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

fn region(layers: &[Layer], scale: f64) -> Region {
    let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for layer in layers {
        let b = layer.bounds;
        x0 = x0.min((b.x * scale).floor());
        y0 = y0.min((b.y * scale).floor());
        x1 = x1.max(((b.x + b.width) * scale).ceil());
        y1 = y1.max(((b.y + b.height) * scale).ceil());
    }
    Region {
        x: x0 as i32,
        y: y0 as i32,
        width: (x1 - x0) as i32,
        height: (y1 - y0) as i32,
    }
}

fn info(width: i32, height: i32) -> sk::ImageInfo {
    sk::ImageInfo::new(
        (width, height),
        sk::ColorType::RGBA8888,
        sk::AlphaType::Premul,
        None,
    )
}

impl Skia {
    pub fn cpu(text: Text) -> Skia {
        Skia {
            gpu: None,
            text,
            outlines: HashMap::new(),
            typefaces: HashMap::new(),
            images: HashMap::new(),
        }
    }

    pub fn gpu(text: Text) -> Outcome<Skia> {
        let egl = egl::Context::new()?;
        let interface = gpu::gl::Interface::new_load_with(|name| egl.address(name))
            .ok_or("Skia finds no usable GL")?;
        let direct =
            gpu::direct_contexts::make_gl(interface, None).ok_or("Skia makes no GL context")?;
        let mut skia = Skia::cpu(text);
        skia.gpu = Some(Gpu { direct, egl });
        Ok(skia)
    }

    /// The chip the GPU painter draws with.
    pub fn chip(&self) -> Option<String> {
        self.gpu.as_ref().map(|g| g.egl.chip())
    }

    /// Drops everything kept between paintings, as when a deck is first opened.
    pub fn reset(&mut self) {
        self.outlines.clear();
        self.typefaces.clear();
        self.images.clear();
        sk::graphics::purge_all_caches();
        if let Some(gpu) = &mut self.gpu {
            gpu.direct.free_gpu_resources();
        }
    }

    /// Paints `layers` into one picture and reads it back.
    pub fn paint(&mut self, layers: &[Layer], scale: f64, out: &mut Pixels) -> Outcome<()> {
        let r = region(layers, scale);
        let wanted = info(r.width, r.height);
        let mut surface = match &mut self.gpu {
            Some(gpu) => gpu::surfaces::render_target(
                &mut gpu.direct,
                gpu::Budgeted::Yes,
                &wanted,
                None,
                gpu::SurfaceOrigin::TopLeft,
                None,
                false,
                None,
            ),
            None => sk::surfaces::raster(&wanted, None, None),
        }
        .ok_or("Skia makes no surface")?;
        let canvas = surface.canvas();
        canvas.clear(sk::Color::TRANSPARENT);
        canvas.translate((-r.x as f32, -r.y as f32));
        canvas.scale((scale as f32, scale as f32));
        for layer in layers {
            self.steps(canvas, &layer.steps)?;
        }
        out.left = i64::from(r.x);
        out.top = i64::from(r.y);
        out.width = r.width as u32;
        out.height = r.height as u32;
        out.data.resize(r.width as usize * r.height as usize * 4, 0);
        if !surface.read_pixels(&wanted, &mut out.data, r.width as usize * 4, (0, 0)) {
            return Err("the pixels cannot be read back".into());
        }
        Ok(())
    }

    fn steps(&mut self, canvas: &sk::Canvas, steps: &[Step]) -> Outcome<()> {
        for step in steps {
            match step {
                Step::Fill { path, paint, rule } => {
                    canvas.draw_path(&shape(path, *rule), &brush(paint)?);
                }
                Step::Stroke {
                    path,
                    paint,
                    stroke,
                } => {
                    let mut brush = brush(paint)?;
                    brush.set_style(sk::PaintStyle::Stroke);
                    brush.set_stroke_width(stroke.width as f32);
                    if !matches!((stroke.cap, stroke.join), (Cap::Flat, Join::Round)) {
                        return Err("a stroke the trial does not draw".into());
                    }
                    brush.set_stroke_cap(sk::PaintCap::Butt);
                    brush.set_stroke_join(sk::PaintJoin::Round);
                    canvas.draw_path(&shape(path, FillRule::NonZero), &brush);
                }
                Step::Glyphs {
                    face,
                    glyphs,
                    paint,
                    transform,
                } => {
                    canvas.save();
                    canvas.concat(&matrix(transform));
                    let brush = brush(paint)?;
                    match self.text {
                        Text::Paths => self.paths(canvas, face, glyphs, &brush)?,
                        Text::Font => self.font(canvas, face, glyphs, &brush)?,
                    }
                    canvas.restore();
                }
                Step::Image {
                    image, placement, ..
                } => {
                    let key = Arc::as_ptr(image) as usize;
                    if !self.images.contains_key(&key) {
                        let wanted = sk::ImageInfo::new(
                            (image.width as i32, image.height as i32),
                            sk::ColorType::RGBA8888,
                            sk::AlphaType::Unpremul,
                            None,
                        );
                        let made = sk::images::raster_from_data(
                            &wanted,
                            sk::Data::new_copy(&image.rgba),
                            image.width as usize * 4,
                        )
                        .and_then(|i| i.with_default_mipmaps())
                        .ok_or("Skia takes no picture")?;
                        self.images.insert(key, (image.clone(), made));
                    }
                    let (_, picture) = &self.images[&key];
                    let mut brush = sk::Paint::default();
                    brush.set_anti_alias(true);
                    canvas.save();
                    canvas.concat(&matrix(placement));
                    canvas.draw_image_rect_with_sampling_options(
                        picture,
                        None,
                        sk::Rect::from_wh(1.0, 1.0),
                        sk::SamplingOptions::new(sk::FilterMode::Linear, sk::MipmapMode::Linear),
                        &brush,
                    );
                    canvas.restore();
                }
                Step::Group {
                    steps,
                    opacity,
                    blend,
                    clip,
                    effects,
                } => {
                    if clip.is_some() || *blend != BlendMode::Normal || *opacity < 1.0 {
                        return Err("a group the trial does not draw".into());
                    }
                    if effects.is_empty() {
                        self.steps(canvas, steps)?;
                        continue;
                    }
                    // What the group draws, so that a layer is no bigger.
                    let mut within = sk::Rect::new_empty();
                    reach(steps, &mut within);
                    // What goes behind, each drawn into a layer of its own,
                    // then the group itself.
                    for effect in effects {
                        self.behind(canvas, steps, within, effect)?;
                    }
                    self.steps(canvas, steps)?;
                }
            }
        }
        Ok(())
    }

    /// One effect of a group, behind it. A radius is how far a blur reaches,
    /// and three box averages over it come close to a Gaussian of a third of it.
    fn behind(
        &mut self,
        canvas: &sk::Canvas,
        steps: &[Step],
        within: sk::Rect,
        effect: &Effect,
    ) -> Outcome<()> {
        let sigma = |radius: f64| ((radius / 3.0) as f32, (radius / 3.0) as f32);
        let none = None::<sk::ImageFilter>;
        let crop = filters::CropRect::default;
        let moved = |transform: &Transform, distance: f64, direction: f64| {
            let (sin, cos) = direction.to_radians().sin_cos();
            let mut all = *transform;
            all.x0 += distance * cos;
            all.y0 += distance * sin;
            all
        };
        match *effect {
            Effect::OuterShadow {
                blur,
                distance,
                direction,
                colour: c,
                transform,
            } => {
                if transform != Transform::default() {
                    return Err("a skewed shadow the trial does not draw".into());
                }
                let at = moved(&transform, distance, direction);
                let shadow = filters::drop_shadow_only(
                    (at.x0 as f32, at.y0 as f32),
                    sigma(blur),
                    sk::Color4f::from(colour(c)),
                    None,
                    none,
                    crop(),
                )
                .ok_or("Skia makes no shadow")?;
                self.filtered(canvas, steps, within, shadow)
            }
            Effect::Glow { radius, colour: c } => {
                #[rustfmt::skip]
                let twice = sk::color_filters::matrix_row_major(&[
                    1.0, 0.0, 0.0, 0.0, 0.0,
                    0.0, 1.0, 0.0, 0.0, 0.0,
                    0.0, 0.0, 1.0, 0.0, 0.0,
                    0.0, 0.0, 0.0, 2.0, 0.0,
                ], None);
                let tint = sk::color_filters::blend(colour(c), sk::BlendMode::SrcIn)
                    .ok_or("Skia makes no tint")?;
                let soft = filters::blur(sigma(radius), None, none, crop());
                let full = filters::color_filter(twice, soft, crop());
                let glow = filters::color_filter(tint, full, crop()).ok_or("Skia makes no glow")?;
                self.filtered(canvas, steps, within, glow)
            }
            Effect::Reflection {
                blur,
                distance,
                direction,
                transform,
                fade,
            } => {
                let map = matrix(&moved(&transform, distance, direction));
                let ends = [fade.start_alpha, fade.end_alpha]
                    .map(|a| sk::Color4f::new(0.0, 0.0, 0.0, a as f32));
                let ramp = gradient(
                    fade.from,
                    fade.to,
                    &ends,
                    &[fade.start as f32, fade.end as f32],
                )?;
                let mut soft = sk::Paint::default();
                soft.set_image_filter(filters::blur(sigma(blur), None, none, crop()));
                canvas.save_layer(
                    &sk::canvas::SaveLayerRec::default()
                        .bounds(&map.map_rect(within).0)
                        .paint(&soft),
                );
                canvas.save();
                canvas.concat(&map);
                self.steps(canvas, steps)?;
                canvas.restore();
                let mut fading = sk::Paint::default();
                fading.set_shader(ramp);
                fading.set_blend_mode(sk::BlendMode::DstIn);
                canvas.draw_paint(&fading);
                canvas.restore();
                Ok(())
            }
            _ => Err("an effect the trial does not draw".into()),
        }
    }

    fn filtered(
        &mut self,
        canvas: &sk::Canvas,
        steps: &[Step],
        within: sk::Rect,
        filter: sk::ImageFilter,
    ) -> Outcome<()> {
        let mut brush = sk::Paint::default();
        brush.set_image_filter(filter);
        canvas.save_layer(
            &sk::canvas::SaveLayerRec::default()
                .bounds(&within)
                .paint(&brush),
        );
        self.steps(canvas, steps)?;
        canvas.restore();
        Ok(())
    }

    fn paths(
        &mut self,
        canvas: &sk::Canvas,
        face: &Arc<Face>,
        glyphs: &[Glyph],
        brush: &sk::Paint,
    ) -> Outcome<()> {
        let at = Arc::as_ptr(face) as usize;
        for glyph in glyphs {
            if !self.outlines.contains_key(&(at, glyph.id.0)) {
                let path = outline(face, glyph)?;
                self.outlines.insert((at, glyph.id.0), (face.clone(), path));
            }
            let Some(path) = &self.outlines[&(at, glyph.id.0)].1 else {
                continue;
            };
            canvas.save();
            if let Some((x, y)) = glyph.turn_about {
                canvas.translate((x as f32, y as f32));
                canvas.rotate(-90.0, None);
                canvas.translate((-x as f32, -y as f32));
            }
            canvas.translate((glyph.x as f32, glyph.y as f32));
            canvas.scale((glyph.size as f32, glyph.size as f32));
            canvas.draw_path(path, brush);
            canvas.restore();
        }
        Ok(())
    }

    fn font(
        &mut self,
        canvas: &sk::Canvas,
        face: &Arc<Face>,
        glyphs: &[Glyph],
        brush: &sk::Paint,
    ) -> Outcome<()> {
        let at = Arc::as_ptr(face) as usize;
        if !self.typefaces.contains_key(&at) {
            let (data, index) = face.program();
            let typeface = sk::FontMgr::new()
                .new_from_data(sk::Data::new_copy(data), index)
                .or_else(|| {
                    sk::FontMgr::custom_empty()
                        .and_then(|m| m.new_from_data(sk::Data::new_copy(data), index))
                })
                .ok_or("Skia reads no font")?;
            self.typefaces.insert(at, (face.clone(), typeface));
        }
        let typeface = &self.typefaces[&at].1;
        for same in glyphs.chunk_by(|a, b| a.size == b.size) {
            if same.iter().any(|g| g.turn_about.is_some()) {
                return Err("a turned glyph the trial does not draw".into());
            }
            let mut font = sk::Font::from_typeface(typeface.clone(), same[0].size as f32);
            font.set_subpixel(true);
            font.set_linear_metrics(true);
            font.set_hinting(sk::FontHinting::None);
            font.set_edging(sk::font::Edging::AntiAlias);
            let ids: Vec<u16> = same.iter().map(|g| g.id.0).collect();
            let places: Vec<sk::Point> = same
                .iter()
                .map(|g| sk::Point::new(g.x as f32, g.y as f32))
                .collect();
            canvas.draw_glyphs_at(&ids, places.as_slice(), (0.0, 0.0), &font, brush);
        }
        Ok(())
    }
}

/// A box around everything `steps` draw, generous for strokes and glyphs.
fn reach(steps: &[Step], all: &mut sk::Rect) {
    for step in steps {
        match step {
            Step::Fill { path, rule, .. } => all.join(shape(path, *rule).bounds()),
            Step::Stroke { path, stroke, .. } => {
                let w = stroke.width as f32;
                let r = shape(path, FillRule::NonZero).bounds().with_outset((w, w));
                all.join(r);
            }
            Step::Glyphs {
                glyphs, transform, ..
            } => {
                let m = matrix(transform);
                for g in glyphs {
                    let (x, y, s) = (g.x as f32, g.y as f32, g.size as f32);
                    all.join(
                        m.map_rect(sk::Rect::new(x - s, y - 2.0 * s, x + 2.0 * s, y + s))
                            .0,
                    );
                }
            }
            Step::Image { placement, .. } => {
                all.join(matrix(placement).map_rect(sk::Rect::from_wh(1.0, 1.0)).0)
            }
            Step::Group { steps, .. } => reach(steps, all),
        }
    }
}

/// One glyph's outline, one em high, `y` down, as the painter today places it.
fn outline(face: &Face, glyph: &Glyph) -> Outcome<Option<sk::Path>> {
    let (data, index) = face.program();
    let program = Program::parse(data, index)?.with_variations(face.variations())?;
    let [a, b, c, d, e, f] = program.font_matrix().map(f64::from);
    let place = |p: kernkraft_font::Point| {
        let (u, v) = (f64::from(p.x), f64::from(p.y));
        sk::Point::new((a * u + c * v + e) as f32, -(b * u + d * v + f) as f32)
    };
    let mut path = sk::PathBuilder::new();
    let segments = program.outline(glyph.id)?.segments;
    if segments.is_empty() {
        return Ok(None);
    }
    for segment in segments {
        match segment {
            GlyphSegment::MoveTo(p) => path.move_to(place(p)),
            GlyphSegment::LineTo(p) => path.line_to(place(p)),
            GlyphSegment::QuadTo(c, p) => path.quad_to(place(c), place(p)),
            GlyphSegment::CubicTo(a, b, p) => path.cubic_to(place(a), place(b), place(p)),
            GlyphSegment::Close => path.close(),
        };
    }
    Ok(Some(path.detach()))
}

fn shape(path: &Path, rule: FillRule) -> sk::Path {
    let at = |p: (f64, f64)| sk::Point::new(p.0 as f32, p.1 as f32);
    let mut builder = sk::PathBuilder::new();
    builder.set_fill_type(match rule {
        FillRule::NonZero => sk::PathFillType::Winding,
        FillRule::EvenOdd => sk::PathFillType::EvenOdd,
    });
    for segment in &path.segments {
        match *segment {
            Segment::MoveTo(p) => builder.move_to(at(p)),
            Segment::LineTo(p) => builder.line_to(at(p)),
            Segment::QuadTo(c, p) => builder.quad_to(at(c), at(p)),
            Segment::CubicTo(a, b, p) => builder.cubic_to(at(a), at(b), at(p)),
            Segment::Close => builder.close(),
        };
    }
    builder.detach()
}

fn colour(c: Rgba) -> sk::Color {
    sk::Color::from_argb(c.a, c.r, c.g, c.b)
}

fn brush(paint: &ScenePaint) -> Outcome<sk::Paint> {
    let mut brush = sk::Paint::default();
    brush.set_anti_alias(true);
    match paint {
        ScenePaint::Solid(c) => {
            brush.set_color(colour(*c));
        }
        ScenePaint::Linear { from, to, stops } => {
            let colours: Vec<sk::Color4f> = stops
                .list
                .iter()
                .map(|(_, c)| sk::Color4f::from(colour(*c)))
                .collect();
            let places: Vec<f32> = stops.list.iter().map(|(p, _)| *p as f32).collect();
            brush.set_shader(gradient(*from, *to, &colours, &places)?);
        }
        _ => return Err("a paint the trial does not draw".into()),
    }
    Ok(brush)
}

fn gradient(
    from: (f64, f64),
    to: (f64, f64),
    colours: &[sk::Color4f],
    places: &[f32],
) -> Outcome<sk::Shader> {
    let colours = sk::gradient::Colors::new(colours, Some(places), sk::TileMode::Clamp, None);
    let gradient = sk::gradient::Gradient::new(colours, sk::gradient::Interpolation::default());
    sk::gradient::shaders::linear_gradient(
        (
            sk::Point::new(from.0 as f32, from.1 as f32),
            sk::Point::new(to.0 as f32, to.1 as f32),
        ),
        &gradient,
        None,
    )
    .ok_or_else(|| "Skia makes no gradient".into())
}

fn matrix(t: &Transform) -> sk::Matrix {
    sk::Matrix::new_all(
        t.xx as f32,
        t.xy as f32,
        t.x0 as f32,
        t.yx as f32,
        t.yy as f32,
        t.y0 as f32,
        0.0,
        0.0,
        1.0,
    )
}
