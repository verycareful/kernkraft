// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The Enhanced Metafile ([MS-EMF] 2.3): 32-bit GDI records after a header
//! that gives the picture's frame and the device it was recorded on. Record
//! offsets count from the start of the record, as the specification's do.

use std::rc::Rc;
use std::sync::Arc;

use kernkraft_fs::Progress;
use kernkraft_scene::{Bitmap, FillRule, Paint, Path, Point, Rect, Space, Stops, Transform};
use kernkraft_typeset::fonts::FontSet;

use crate::bytes::Bytes;
use crate::dib::{self, Alpha, Fault};
use crate::draw::{Arc3, Source, SRC_COPY};
use crate::emfplus::{self, Plus};
use crate::gdi::{stock, Box4, Brush, Font, Gdi, Object, Pen, MM_PER_INCH, POINTS_PER_INCH};
use crate::output::{affine, map_path, size_of, then, Output};
use crate::text::{Content, TextRun};
use crate::{Limits, MetafileError};

/// ` EMF`, the header's signature (2.2.9).
const SIGNATURE: u32 = 0x464D_4520;
const EOF: u32 = 14;
/// Set in a handle that names a stock object (2.1.31).
const STOCK: u32 = 0x8000_0000;
/// The regions of a clip ([MS-EMF] 2.1.29).
const RGN_AND: u32 = 1;
const RGN_DIFF: u32 = 4;
const RGN_COPY: u32 = 5;
/// The most lengths a user's dash pattern has in GDI (`ExtCreatePen`).
const MOST_DASH_LENGTHS: usize = 16;
/// `ExtTextOutOptions` (2.1.11).
const ETO_OPAQUE: u32 = 0x0002;
const ETO_CLIPPED: u32 = 0x0004;
const ETO_GLYPH_INDEX: u32 = 0x0010;
const ETO_NO_RECT: u32 = 0x0100;
const ETO_SMALL_CHARS: u32 = 0x0200;
const ETO_PDY: u32 = 0x2000;

/// Records that change nothing this reader draws: the brush origin, mapper
/// and stretch settings, colour management, palette upkeep and printer and
/// font bookkeeping.
const NO_EFFECT: [u32; 24] = [
    13, 16, 21, 23, 28, 50, 51, 52, 98, 99, 100, 101, 104, 109, 111, 112, 113, 117, 119, 121, 122,
    105, 106, 110,
];

/// Whether the bytes are an EMF's header.
pub(crate) fn is_header(bytes: &[u8]) -> bool {
    let bytes = Bytes(bytes);
    bytes.u32(0).ok() == Some(1) && bytes.u32(40).ok() == Some(SIGNATURE)
}

/// The records after `at`, each with its type, up to `EMR_EOF`.
fn record(file: Bytes<'_>, at: usize) -> Result<(u32, Bytes<'_>), MetafileError> {
    let kind = file.u32(at)?;
    let size = file.u32(at + 4)? as usize;
    if size < 8 || !size.is_multiple_of(4) {
        return Err(MetafileError::BadRecord(kind));
    }
    Ok((kind, Bytes(file.slice(at, size)?)))
}

/// A `RectL` as left, top, right, bottom.
fn rect(r: Bytes<'_>, at: usize) -> Result<Box4, MetafileError> {
    let mut b = [0.0; 4];
    for (i, side) in b.iter_mut().enumerate() {
        *side = f64::from(r.i32(at + 4 * i)?);
    }
    Ok(b)
}

fn point(r: Bytes<'_>, at: usize) -> Result<Point, MetafileError> {
    Ok((f64::from(r.i32(at)?), f64::from(r.i32(at + 4)?)))
}

/// `count` points at `at`, of 16 bits each way when `short`.
fn points(r: Bytes<'_>, at: usize, count: usize, short: bool) -> Result<Vec<Point>, MetafileError> {
    let size = if short { 4 } else { 8 };
    r.count(count, at, size)?;
    (0..count)
        .map(|i| {
            let at = at + size * i;
            if short {
                Ok((f64::from(r.i16(at)?), f64::from(r.i16(at + 2)?)))
            } else {
                point(r, at)
            }
        })
        .collect()
}

/// An `XForm` (2.2.28).
fn xform(r: Bytes<'_>, at: usize) -> Result<Transform, MetafileError> {
    let mut m = [0.0; 6];
    for (i, v) in m.iter_mut().enumerate() {
        *v = r.f32(at + 4 * i)?;
    }
    Ok(affine(m[0], m[1], m[2], m[3], m[4], m[5]))
}

/// The rectangles of `RegionData` (2.2.24) at `at`.
fn region(r: Bytes<'_>, at: usize) -> Result<Vec<Box4>, MetafileError> {
    let header = r.u32(at)? as usize;
    let count = r.u32(at + 8)? as usize;
    let first = at.checked_add(header).ok_or(MetafileError::Truncated)?;
    let count = r.count(count, first, 16)?;
    (0..count).map(|i| rect(r, first + 16 * i)).collect()
}

struct Player<'a> {
    gdi: Gdi<'a>,
    objects: Vec<Option<Object>>,
    plus: Option<Plus>,
    most_bytes: usize,
}

pub(crate) fn play(
    bytes: &[u8],
    fonts: &FontSet,
    limits: &Limits,
    progress: &dyn Progress,
) -> Result<crate::Picture, MetafileError> {
    let file = Bytes(bytes);
    let (_, header) = record(file, 0)?;
    let frame = rect(header, 24)?;
    let bounds = rect(header, 8)?;
    let handles = usize::from(header.u16(56)?);
    let device = point(header, 72)?;
    let millimetres = point(header, 80)?;
    if device.0 <= 0.0 || device.1 <= 0.0 || millimetres.0 <= 0.0 || millimetres.1 <= 0.0 {
        return Err(MetafileError::NoExtent);
    }
    let per_mm = (device.0 / millimetres.0, device.1 / millimetres.1);
    let points = POINTS_PER_INCH / MM_PER_INCH;
    // The frame is in hundredths of a millimetre; a header without one has
    // its bounds in device units, both ends included.
    let [left, top, right, bottom] = if frame[2] > frame[0] && frame[3] > frame[1] {
        frame.map(|v| v / 100.0)
    } else {
        [
            bounds[0] / per_mm.0,
            bounds[1] / per_mm.1,
            (bounds[2] + 1.0) / per_mm.0,
            (bounds[3] + 1.0) / per_mm.1,
        ]
    };
    let out = Output::new((right - left) * points, (bottom - top) * points, *limits)?;
    let to_picture = affine(
        points / per_mm.0,
        0.0,
        0.0,
        points / per_mm.1,
        -left * points,
        -top * points,
    );
    let mut player = Player {
        gdi: Gdi::new(out, fonts, to_picture, per_mm),
        objects: vec![None; handles],
        plus: None,
        most_bytes: limits.bytes,
    };
    let mut at = header.len();
    while at < file.len() {
        let (kind, r) = record(file, at)?;
        if kind == EOF {
            break;
        }
        if progress.is_cancelled() {
            return Err(MetafileError::Cancelled);
        }
        player.one(kind, r)?;
        at += r.len();
    }
    player.gdi.silent = false;
    player.gdi.flush()?;
    Ok(player.gdi.out.finish())
}

impl Player<'_> {
    fn place(&mut self, handle: u32) -> Result<&mut Option<Object>, MetafileError> {
        // Handle zero is the metafile's own.
        self.objects
            .get_mut(handle as usize)
            .filter(|_| handle != 0)
            .ok_or(MetafileError::ObjectTable)
    }

    fn create(&mut self, handle: u32, object: Object) -> Result<(), MetafileError> {
        *self.place(handle)? = Some(object);
        Ok(())
    }

    fn object(&self, handle: u32) -> Option<Object> {
        if handle & STOCK != 0 {
            Some(stock(handle & !STOCK))
        } else {
            self.objects.get(handle as usize).cloned().flatten()
        }
    }

    /// The bitmap whose header and pixels the offsets at `at` name: offset
    /// and length of each.
    fn bitmap(
        &mut self,
        r: Bytes<'_>,
        at: usize,
        alpha: Alpha,
    ) -> Result<Option<Arc<Bitmap>>, MetafileError> {
        let [info_at, info_size, bits_at, bits_size] = [0, 4, 8, 12].map(|i| r.u32(at + i));
        let (info_size, bits_size) = (info_size? as usize, bits_size? as usize);
        if info_size == 0 {
            return Ok(None);
        }
        let info = r.slice(info_at? as usize, info_size)?;
        let bits = r.slice(bits_at? as usize, bits_size)?;
        match dib::decode(info, bits, alpha, self.gdi.out.pixels_left()) {
            Ok(image) => {
                self.gdi
                    .out
                    .take_pixels(u64::from(image.width) * u64::from(image.height))?;
                Ok(Some(Arc::new(image)))
            }
            Err(Fault::Unsupported(what)) => {
                self.gdi.out.skip(what);
                Ok(None)
            }
            Err(Fault::Fatal(error)) => Err(error),
        }
    }

    /// `EMR_BITBLT`, `EMR_STRETCHBLT`, `EMR_ALPHABLEND` and
    /// `EMR_TRANSPARENTBLT`, which lay their fields out alike.
    fn blt(&mut self, kind: u32, r: Bytes<'_>) -> Result<(), MetafileError> {
        let (x, y) = point(r, 24)?;
        let (w, h) = point(r, 32)?;
        let (sx, sy) = point(r, 44)?;
        let to_source = xform(r, 52)?;
        let (sw, sh) = if kind == 76 { (w, h) } else { point(r, 100)? };
        let (rop, alpha, opacity) = match kind {
            114 => {
                let format = r.u8(43)?;
                let alpha = if format == 1 {
                    Alpha::Premultiplied
                } else {
                    Alpha::Opaque
                };
                (SRC_COPY, alpha, f64::from(r.u8(42)?) / 255.0)
            }
            116 => {
                let [red, green, blue, _] = r.u32(40)?.to_le_bytes();
                (SRC_COPY, Alpha::Key([red, green, blue]), 1.0)
            }
            _ => (r.u32(40)?, Alpha::Opaque, 1.0),
        };
        if r.u32(80)? == 1 {
            self.gdi.out.skip("a bitmap of palette indices");
            return Ok(());
        }
        let source = self.bitmap(r, 84, alpha)?.map(|image| {
            let (x0, y0) = to_source.apply((sx, sy));
            Source {
                image,
                part: [x0, y0, sw * to_source.xx, sh * to_source.yy],
            }
        });
        self.gdi.blit([x, y, x + w, y + h], source, rop, opacity)
    }

    /// `EMR_STRETCHDIBITS` and `EMR_SETDIBITSTODEVICE`.
    fn dib_bits(&mut self, kind: u32, r: Bytes<'_>) -> Result<(), MetafileError> {
        let (x, y) = point(r, 24)?;
        let (sx, sy) = point(r, 32)?;
        let (sw, sh) = point(r, 40)?;
        if r.u32(64)? == 1 {
            self.gdi.out.skip("a bitmap of palette indices");
            return Ok(());
        }
        let Some(image) = self.bitmap(r, 48, Alpha::Opaque)? else {
            return Ok(());
        };
        let (rop, w, h) = if kind == 81 {
            let (w, h) = point(r, 72)?;
            (r.u32(68)?, w, h)
        } else {
            // Set to the device a pixel for a pixel.
            let unit = self.gdi.pixel / size_of(&self.gdi.map()).max(f64::MIN_POSITIVE);
            (SRC_COPY, sw * unit, sh * unit)
        };
        // The source is measured from the bottom of a bitmap stored bottom up.
        let info = Bytes(r.slice(r.u32(48)? as usize, r.u32(52)? as usize)?);
        let top = if info.i32(8).is_ok_and(|height| height > 0) {
            f64::from(image.height) - sy - sh
        } else {
            sy
        };
        let source = Source {
            image,
            part: [sx, top, sw, sh],
        };
        self.gdi.blit([x, y, x + w, y + h], Some(source), rop, 1.0)
    }

    /// `EMR_EXTTEXTOUTA` and `W` (2.3.5.7, 2.3.5.8), with their `EmrText`.
    fn text_out(&mut self, r: Bytes<'_>, wide: bool) -> Result<(), MetafileError> {
        let at = point(r, 36)?;
        let length = r.u32(44)? as usize;
        let string = r.u32(48)? as usize;
        let options = r.u32(52)?;
        let (boxed, advances_at) = if options & ETO_NO_RECT != 0 {
            (None, r.u32(56)? as usize)
        } else {
            (Some(rect(r, 56)?), r.u32(72)? as usize)
        };
        let advances = if advances_at == 0 {
            None
        } else {
            let each = if options & ETO_PDY != 0 { 8 } else { 4 };
            let length = r.count(length, advances_at, each)?;
            let mut all = Vec::with_capacity(length);
            for i in 0..length {
                let x = f64::from(r.i32(advances_at + each * i)?);
                let y = if each == 8 {
                    f64::from(r.i32(advances_at + each * i + 4)?)
                } else {
                    0.0
                };
                all.push((x, y));
            }
            Some(all)
        };
        let content = if options & ETO_GLYPH_INDEX != 0 {
            Content::Glyphs(r.utf16(string, length)?)
        } else if wide {
            Content::Text(String::from_utf16_lossy(&r.utf16(string, length)?))
        } else {
            Content::Text(self.gdi.decode(r.slice(string, length)?))
        };
        self.gdi.text(TextRun {
            content,
            at,
            advances,
            opaque: boxed.filter(|_| options & ETO_OPAQUE != 0),
            clip: boxed.filter(|_| options & ETO_CLIPPED != 0),
        })
    }

    /// `EMR_SMALLTEXTOUT` (2.3.5.37).
    fn small_text(&mut self, r: Bytes<'_>) -> Result<(), MetafileError> {
        let at = point(r, 8)?;
        let length = r.u32(16)? as usize;
        let options = r.u32(20)?;
        let (boxed, string) = if options & ETO_NO_RECT != 0 {
            (None, 36)
        } else {
            (Some(rect(r, 36)?), 52)
        };
        let content = if options & ETO_GLYPH_INDEX != 0 {
            Content::Glyphs(r.utf16(string, length)?)
        } else if options & ETO_SMALL_CHARS != 0 {
            Content::Text(self.gdi.decode(r.slice(string, length)?))
        } else {
            Content::Text(String::from_utf16_lossy(&r.utf16(string, length)?))
        };
        self.gdi.text(TextRun {
            content,
            at,
            advances: None,
            opaque: boxed.filter(|_| options & ETO_OPAQUE != 0),
            clip: boxed.filter(|_| options & ETO_CLIPPED != 0),
        })
    }

    /// `EMR_GRADIENTFILL` (2.3.5.12): rectangles shaded between two
    /// corners.
    fn gradient(&mut self, r: Bytes<'_>) -> Result<(), MetafileError> {
        const VERTEX: usize = 16;
        let vertices = r.count(r.u32(24)? as usize, 36, VERTEX)?;
        let mode = r.u32(32)?;
        if mode > 1 {
            self.gdi.out.skip("a gradient over triangles");
            return Ok(());
        }
        let after = 36 + VERTEX * vertices;
        let shapes = r.count(r.u32(28)? as usize, after, 8)?;
        let vertex = |index: u32| -> Result<(Point, kernkraft_scene::Rgba), MetafileError> {
            let index = index as usize;
            if index >= vertices {
                return Err(MetafileError::Truncated);
            }
            let at = 36 + VERTEX * index;
            // Channels are 16 bits, of which the high byte is the colour.
            let channel = |i: usize| r.u8(at + 9 + 2 * i);
            Ok((
                point(r, at)?,
                kernkraft_scene::Rgba::opaque(channel(0)?, channel(1)?, channel(2)?),
            ))
        };
        if self.gdi.silent {
            return Ok(());
        }
        self.gdi.flush()?;
        let map = self.gdi.map();
        for i in 0..shapes {
            let (a, from) = vertex(r.u32(after + 8 * i)?)?;
            let (b, to) = vertex(r.u32(after + 8 * i + 4)?)?;
            let end = if mode == 0 { (b.0, a.1) } else { (a.0, b.1) };
            let path = map_path(
                &Path::rect(Rect {
                    x: a.0.min(b.0),
                    y: a.1.min(b.1),
                    width: (b.0 - a.0).abs(),
                    height: (b.1 - a.1).abs(),
                }),
                &map,
            );
            let paint = Paint::Linear {
                from: map.apply(a),
                to: map.apply(end),
                stops: Stops {
                    list: vec![(0.0, from), (1.0, to)],
                    space: Space::Srgb,
                },
            };
            self.gdi
                .out
                .fill(&self.gdi.dc.clip, path, paint, FillRule::NonZero)?;
        }
        Ok(())
    }

    fn pen(&mut self, r: Bytes<'_>) -> Result<(), MetafileError> {
        const GEOMETRIC: u32 = 0x0001_0000;
        const BS_NULL: u32 = 1;
        let handle = r.u32(8)?;
        let style = r.u32(28)?;
        let mut entries = r.count(r.u32(48)? as usize, 52, 4)?;
        if entries > MOST_DASH_LENGTHS {
            self.gdi
                .out
                .skip("a dash pattern of more than 16 lengths, cut short");
            entries = MOST_DASH_LENGTHS;
        }
        let dashes = (0..entries)
            .map(|i| r.u32(52 + 4 * i).map(f64::from))
            .collect::<Result<_, _>>()?;
        let style = if r.u32(36)? == BS_NULL { 5 } else { style };
        let width = if style & GEOMETRIC != 0 {
            f64::from(r.u32(32)?)
        } else {
            0.0
        };
        self.create(
            handle,
            Object::Pen(Pen {
                style,
                width,
                colour: r.u32(40)?,
                dashes,
            }),
        )
    }

    fn font(&mut self, r: Bytes<'_>) -> Result<(), MetafileError> {
        let name = r.utf16(40, 32)?;
        let name = name.split(|&c| c == 0).next().unwrap_or_default();
        self.create(
            r.u32(8)?,
            Object::Font(Font {
                family: String::from_utf16_lossy(name),
                height: f64::from(r.i32(12)?),
                weight: r.i32(28)?,
                italic: r.u8(32)? != 0,
                underline: r.u8(33)? != 0,
                strikeout: r.u8(34)? != 0,
                escapement: f64::from(r.i32(20)?) / 10.0,
                charset: r.u8(35)?,
            }),
        )
    }

    /// Cuts the clip as `mode` says by a path of the picture's space.
    fn clip(&mut self, path: Path, mode: u32) -> Result<(), MetafileError> {
        match mode {
            RGN_AND => self.gdi.dc.clip.intersect(path)?,
            RGN_COPY => self.gdi.dc.clip.replace(path),
            RGN_DIFF => {
                let around = self.gdi.out.around();
                self.gdi.dc.clip.exclude(&path, around)?;
            }
            _ => self.gdi.out.skip("a clip joined or exclusive-or'ed"),
        }
        Ok(())
    }

    /// The records that set state.
    fn state(&mut self, kind: u32, r: Bytes<'_>) -> Result<bool, MetafileError> {
        let ratio = |num: f64, denom: f64| if denom == 0.0 { 1.0 } else { num / denom };
        let gdi = &mut self.gdi;
        match kind {
            9 => gdi.dc.window_ext = point(r, 8)?,
            10 => gdi.dc.window_org = point(r, 8)?,
            11 => gdi.dc.viewport_ext = point(r, 8)?,
            12 => gdi.dc.viewport_org = point(r, 8)?,
            17 => gdi.dc.map_mode = r.u32(8)?,
            18 => gdi.dc.opaque = r.u32(8)? == 2,
            19 => {
                gdi.dc.rule = if r.u32(8)? == 2 {
                    FillRule::NonZero
                } else {
                    FillRule::EvenOdd
                }
            }
            20 => gdi.dc.rop2 = r.u32(8)?,
            22 => gdi.dc.align = r.u32(8)?,
            24 => gdi.dc.text_colour = r.u32(8)?,
            25 => gdi.dc.bk_colour = r.u32(8)?,
            31 => {
                let (x, y) = (point(r, 8)?, point(r, 16)?);
                gdi.dc.viewport_ext.0 *= ratio(x.0, x.1);
                gdi.dc.viewport_ext.1 *= ratio(y.0, y.1);
            }
            32 => {
                let (x, y) = (point(r, 8)?, point(r, 16)?);
                gdi.dc.window_ext.0 *= ratio(x.0, x.1);
                gdi.dc.window_ext.1 *= ratio(y.0, y.1);
            }
            33 => gdi.save()?,
            34 => gdi.restore(r.i32(8)?),
            35 => gdi.dc.world = xform(r, 8)?,
            36 => {
                let by = xform(r, 8)?;
                gdi.dc.world = match r.u32(32)? {
                    1 => Transform::default(),
                    2 => then(&by, &gdi.dc.world),
                    3 => then(&gdi.dc.world, &by),
                    _ => by,
                };
            }
            57 => gdi.dc.clockwise = r.u32(8)? == 2,
            58 => gdi.dc.miter = f64::from(r.u32(8)?.max(1)),
            115 => {
                if r.u32(8)? != 0 {
                    gdi.out.skip("a right to left layout");
                }
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// The records that make and choose objects.
    fn objects(&mut self, kind: u32, r: Bytes<'_>) -> Result<bool, MetafileError> {
        match kind {
            37 | 48 => {
                let handle = r.u32(8)?;
                match self.object(handle) {
                    Some(object) => self.gdi.select(&object)?,
                    None => self.gdi.out.skip("a selection of an object never made"),
                }
            }
            38 => self.create(
                r.u32(8)?,
                Object::Pen(Pen {
                    style: r.u32(12)?,
                    width: f64::from(r.i32(16)?),
                    colour: r.u32(24)?,
                    dashes: Vec::new(),
                }),
            )?,
            39 => {
                let colour = r.u32(16)?;
                let brush = match r.u32(12)? {
                    1 => Brush::Null,
                    2 => Brush::Hatch(r.u32(20)?, colour),
                    _ => Brush::Solid(colour),
                };
                self.create(r.u32(8)?, Object::Brush(brush))?;
            }
            40 => {
                let handle = r.u32(8)?;
                if handle & STOCK == 0 {
                    *self.place(handle)? = None;
                }
            }
            49 => {
                let count = r.count(usize::from(r.u16(14)?), 16, 4)?;
                // `LogPaletteEntry` (2.2.18) is flags, blue, green, red.
                let entries = r.slice(16, 4 * count)?.as_chunks::<4>().0.iter();
                let colours = entries.map(|e| [e[3], e[2], e[1]]).collect();
                self.create(r.u32(8)?, Object::Palette(Rc::new(colours)))?;
            }
            82 => self.font(r)?,
            93 | 94 => {
                let brush = match self.bitmap(r, 16, Alpha::Opaque)? {
                    Some(image) if r.u32(12)? == 0 => Brush::Pattern(image),
                    _ => Brush::Solid(0),
                };
                self.create(r.u32(8)?, Object::Brush(brush))?;
            }
            95 => self.pen(r)?,
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn one(&mut self, kind: u32, r: Bytes<'_>) -> Result<(), MetafileError> {
        if self.state(kind, r)? || self.objects(kind, r)? {
            return Ok(());
        }
        match kind {
            2..=6 | 85..=89 => {
                let short = kind >= 85;
                let count = r.u32(24)? as usize;
                let points = points(r, 28, count, short)?;
                match if short { kind - 83 } else { kind } {
                    2 => self.gdi.open(&points, true)?,
                    3 => self.gdi.polygons(&[points])?,
                    4 => self.gdi.open(&points, false)?,
                    5 => self.gdi.curves_to(&points)?,
                    _ => self.gdi.lines_to(&points)?,
                }
            }
            7 | 8 | 90 | 91 => {
                let short = kind >= 90;
                let count = r.count(r.u32(24)? as usize, 32, 4)?;
                let size = if short { 4 } else { 8 };
                let mut at = 32 + 4 * count;
                let mut all = Vec::with_capacity(count);
                for i in 0..count {
                    let length = r.u32(32 + 4 * i)? as usize;
                    all.push(points(r, at, length, short)?);
                    at += size * length;
                }
                if kind == 8 || kind == 91 {
                    self.gdi.polygons(&all)?;
                } else {
                    for line in &all {
                        self.gdi.open(line, false)?;
                    }
                }
            }
            56 | 92 => self.poly_draw(r, kind == 92)?,
            15 => {
                let (x, y) = point(r, 8)?;
                let brush = Brush::Solid(r.u32(16)?);
                self.gdi.fill_region(&[[x, y, x + 1.0, y + 1.0]], &brush)?;
            }
            26 => {
                let (x, y) = point(r, 8)?;
                let map = self.gdi.map();
                let moved = self
                    .gdi
                    .dc
                    .clip
                    .moved(map.xx * x + map.xy * y, map.yx * x + map.yy * y);
                self.gdi.out.count(moved)?;
            }
            27 => self.gdi.move_to(point(r, 8)?),
            29 | 30 => {
                let path = self.gdi.region(&[rect(r, 8)?]);
                self.clip(path, if kind == 29 { RGN_DIFF } else { RGN_AND })?;
            }
            41 => {
                let centre = point(r, 8)?;
                let radius = f64::from(r.u32(16)?);
                // Angles run anticlockwise on the screen.
                let from = -r.f32(20)?.to_radians();
                let sweep = -r.f32(24)?.to_radians();
                self.gdi
                    .arc_from_position(centre, (radius, radius), from, sweep)?;
            }
            42 => self.gdi.ellipse(rect(r, 8)?)?,
            43 => self.gdi.rectangle(rect(r, 8)?)?,
            44 => self.gdi.round_rectangle(rect(r, 8)?, point(r, 24)?)?,
            45..=47 => {
                let kind = match kind {
                    46 => Arc3::Chord,
                    47 => Arc3::Pie,
                    _ => Arc3::Open,
                };
                self.gdi
                    .arc(rect(r, 8)?, point(r, 24)?, point(r, 32)?, kind)?;
            }
            54 => self.gdi.lines_to(&[point(r, 8)?])?,
            55 => self
                .gdi
                .arc_from(rect(r, 8)?, point(r, 24)?, point(r, 32)?)?,
            59 => {
                self.gdi.path = Path::new();
                self.gdi.bracket = true;
            }
            60 => self.gdi.bracket = false,
            61 => self.gdi.close_figure(),
            62..=64 => {
                let path = std::mem::take(&mut self.gdi.path);
                self.gdi.draw(path, kind != 64, kind != 62)?;
            }
            // Flattening changes nothing that is seen.
            65 => {}
            66 => self.gdi.out.skip("a widened path"),
            67 => {
                let path = std::mem::take(&mut self.gdi.path);
                self.clip(path, r.u32(8)?)?;
            }
            68 => {
                self.gdi.path = Path::new();
                self.gdi.bracket = false;
            }
            70 => self.comment(r)?,
            71 => {
                let boxes = region(r, 32)?;
                if let Some(Object::Brush(brush)) = self.object(r.u32(28)?) {
                    self.gdi.fill_region(&boxes, &brush)?;
                }
            }
            72 => self.gdi.out.skip("a region's frame"),
            73 => self.gdi.out.skip("an inverted region"),
            74 => {
                let boxes = region(r, 28)?;
                let brush = self.gdi.dc.brush.clone();
                self.gdi.fill_region(&boxes, &brush)?;
            }
            75 => {
                let (size, mode) = (r.u32(8)?, r.u32(12)?);
                if size == 0 {
                    if mode == RGN_COPY {
                        self.gdi.dc.clip.reset();
                    }
                } else {
                    // A clip region is in device units.
                    let mut path = Path::new();
                    for b in region(r, 16)? {
                        path.segments.extend(
                            Path::rect(Rect {
                                x: b[0],
                                y: b[1],
                                width: b[2] - b[0],
                                height: b[3] - b[1],
                            })
                            .segments,
                        );
                    }
                    self.clip(map_path(&path, &self.gdi.device), mode)?;
                }
            }
            76 | 77 | 114 | 116 => self.blt(kind, r)?,
            80 | 81 => self.dib_bits(kind, r)?,
            83 | 84 => self.text_out(r, kind == 84)?,
            108 => self.small_text(r)?,
            118 => self.gradient(r)?,
            53 => self.gdi.out.skip("a flood fill"),
            78 | 79 => self.gdi.out.skip("a bitmap drawn through a mask or slant"),
            96 | 97 => self.gdi.out.skip("several texts in one record"),
            102 | 103 => self.gdi.out.skip("OpenGL drawing"),
            120 => self.gdi.out.skip("extra space between letters"),
            kind if NO_EFFECT.contains(&kind) => {}
            kind => self.gdi.out.skip(format!("EMF record {kind:#x}")),
        }
        Ok(())
    }

    /// `EMR_POLYDRAW` (2.3.5.20): points with their kinds.
    fn poly_draw(&mut self, r: Bytes<'_>, short: bool) -> Result<(), MetafileError> {
        const CLOSE: u8 = 1;
        const LINE: u8 = 2;
        const BEZIER: u8 = 4;
        const MOVE: u8 = 6;
        let count = r.u32(24)? as usize;
        let all = points(r, 28, count, short)?;
        let kinds = r.slice(28 + count * if short { 4 } else { 8 }, count)?;
        let mut i = 0;
        while let (Some(&kind), Some(&at)) = (kinds.get(i), all.get(i)) {
            let mut taken = 1;
            match kind & !CLOSE {
                MOVE => self.gdi.move_to(at),
                LINE => self.gdi.lines_to(&[at])?,
                BEZIER => {
                    let Some(three) = all.get(i..i + 3) else {
                        break;
                    };
                    self.gdi.curves_to(three)?;
                    taken = 3;
                }
                _ => return Err(MetafileError::BadRecord(56)),
            }
            if kinds.get(i + taken - 1).is_some_and(|k| k & CLOSE != 0) {
                self.gdi.close_figure();
            }
            i += taken;
        }
        Ok(())
    }

    /// `EMR_COMMENT` (2.3.3): EMF+ records, or private data, which changes
    /// nothing.
    fn comment(&mut self, r: Bytes<'_>) -> Result<(), MetafileError> {
        let size = r.u32(8)? as usize;
        if size >= 4 && r.u32(12)? == emfplus::IDENTIFIER {
            let records = Bytes(r.slice(16, size - 4)?);
            let most = self.most_bytes;
            self.plus
                .get_or_insert_with(|| Plus::new(most))
                .play(&mut self.gdi, records)?;
        }
        Ok(())
    }
}
