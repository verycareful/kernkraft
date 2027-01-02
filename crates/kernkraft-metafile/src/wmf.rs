// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The Windows Metafile ([MS-WMF] 2.3): 16-bit GDI records, with or without
//! the placeable header that says how large the picture is.

use std::rc::Rc;
use std::sync::Arc;

use kernkraft_fs::Progress;
use kernkraft_scene::{Point, Transform};
use kernkraft_typeset::fonts::FontSet;

use crate::bytes::Bytes;
use crate::dib::{self, Alpha, Fault};
use crate::draw::{Arc3, Source, SRC_COPY};
use crate::gdi::{Box4, Brush, Font, Gdi, Object, Pen, MM_ANISOTROPIC, POINTS_PER_INCH};
use crate::output::Output;
use crate::text::{Content, TextRun};
use crate::{Limits, MetafileError};

/// The `Key` of `META_PLACEABLE` ([MS-WMF] 2.3.2.3).
pub(crate) const PLACEABLE: u32 = 0x9AC6_CDD7;
const PLACEABLE_BYTES: usize = 22;
/// The bytes of `META_HEADER` (2.3.2.2), and its length in words.
const HEADER_BYTES: usize = 18;
pub(crate) const HEADER_WORDS: u16 = 9;
/// The pixels to an inch a plain metafile's units are taken as.
const SCREEN_DPI: f64 = 96.0;

const EOF: u16 = 0x0000;
const WINDOW_ORG: u16 = 0x020B;
const WINDOW_EXT: u16 = 0x020C;

/// Records that change nothing this reader draws: printer escapes, palette
/// upkeep, stretch and mapper settings.
const NO_EFFECT: [u16; 10] = [
    0x0626, // META_ESCAPE
    0x0035, // META_REALIZEPALETTE
    0x0037, // META_SETPALENTRIES
    0x0139, // META_RESIZEPALETTE
    0x0436, // META_ANIMATEPALETTE
    0x0107, // META_SETSTRETCHBLTMODE
    0x0231, // META_SETMAPPERFLAGS
    0x0105, // META_SETRELABS
    0x020D, // META_SETVIEWPORTORG: the picture is the viewport
    0x020E, // META_SETVIEWPORTEXT
];

struct Record<'a> {
    function: u16,
    data: Bytes<'a>,
}

impl Record<'_> {
    fn short(&self, index: usize) -> Result<f64, MetafileError> {
        Ok(f64::from(self.data.i16(2 * index)?))
    }

    fn word(&self, index: usize) -> Result<u16, MetafileError> {
        self.data.u16(2 * index)
    }

    /// The point whose `y` comes first, as the parameters of most records do.
    fn yx(&self, index: usize) -> Result<Point, MetafileError> {
        Ok((self.short(index + 1)?, self.short(index)?))
    }

    /// `BottomRect`, `RightRect`, `TopRect`, `LeftRect` from `index`.
    fn rectangle(&self, index: usize) -> Result<Box4, MetafileError> {
        let [left, top] = [self.short(index + 3)?, self.short(index + 2)?];
        Ok([left, top, self.short(index + 1)?, self.short(index)?])
    }

    /// `count` points from byte `at`.
    fn points(&self, at: usize, count: usize) -> Result<Vec<Point>, MetafileError> {
        self.data.count(count, at, 4)?;
        (0..count)
            .map(|i| {
                Ok((
                    f64::from(self.data.i16(at + 4 * i)?),
                    f64::from(self.data.i16(at + 4 * i + 2)?),
                ))
            })
            .collect()
    }
}

fn records(mut bytes: Bytes<'_>) -> impl Iterator<Item = Result<Record<'_>, MetafileError>> {
    std::iter::from_fn(move || {
        // A file that ends between records without `META_EOF` ends here.
        if bytes.len() == 0 {
            return None;
        }
        let record = (|| {
            let words = bytes.u32(0)? as usize;
            let function = bytes.u16(4)?;
            let length = words.checked_mul(2).filter(|&l| l >= 6);
            let length = length.ok_or(MetafileError::BadRecord(u32::from(function)))?;
            let data = Bytes(bytes.slice(6, length - 6)?);
            bytes = bytes.from(length)?;
            Ok(Record { function, data })
        })();
        if record.is_err() {
            bytes = Bytes(&[]);
        }
        match record {
            Ok(Record { function: EOF, .. }) => None,
            other => Some(other),
        }
    })
}

/// The window a plain metafile draws in: what it first sets.
fn window(body: Bytes<'_>) -> Result<(Point, Point), MetafileError> {
    let (mut org, mut ext) = (None, None);
    for record in records(body) {
        let record = record?;
        match record.function {
            WINDOW_ORG => org = org.or(Some(record.yx(0)?)),
            WINDOW_EXT => ext = ext.or(Some(record.yx(0)?)),
            _ => {}
        }
        if org.is_some() && ext.is_some() {
            break;
        }
    }
    let ext = ext.ok_or(MetafileError::NoExtent)?;
    Ok((org.unwrap_or_default(), ext))
}

/// The objects made, each in the lowest free place (2.3.4).
struct Table {
    places: Vec<Option<Object>>,
    /// No place below this one is free, so that filling a large table does
    /// not search it from the start each time.
    free: usize,
}

impl Table {
    fn add(&mut self, object: Object) -> Result<(), MetafileError> {
        let at = self
            .places
            .iter()
            .skip(self.free)
            .position(Option::is_none)
            .map(|at| at + self.free)
            .ok_or(MetafileError::ObjectTable)?;
        self.places[at] = Some(object);
        self.free = at + 1;
        Ok(())
    }

    fn delete(&mut self, index: u16) {
        let index = usize::from(index);
        if let Some(place) = self.places.get_mut(index) {
            *place = None;
            self.free = self.free.min(index);
        }
    }

    fn get(&self, index: u16) -> Option<&Object> {
        self.places.get(usize::from(index)).and_then(Option::as_ref)
    }
}

pub(crate) fn play(
    bytes: &[u8],
    fonts: &FontSet,
    limits: &Limits,
    progress: &dyn Progress,
) -> Result<crate::Picture, MetafileError> {
    let mut bytes = Bytes(bytes);
    let mut placed = None;
    if bytes.u32(0)? == PLACEABLE {
        let at = |i| bytes.i16(i).map(f64::from);
        let inch = f64::from(bytes.u16(14)?);
        if inch == 0.0 {
            return Err(MetafileError::NoExtent);
        }
        let org = (at(6)?, at(8)?);
        let ext = (at(10)? - org.0, at(12)? - org.1);
        placed = Some((org, ext, POINTS_PER_INCH / inch));
        bytes = bytes.from(PLACEABLE_BYTES)?;
    }
    let objects = usize::from(bytes.u16(10)?);
    let body = bytes.from(HEADER_BYTES)?;
    let (org, ext, unit) = match placed {
        Some(placed) => placed,
        None => {
            let (org, ext) = window(body)?;
            (org, ext, POINTS_PER_INCH / SCREEN_DPI)
        }
    };
    let (width, height) = ((ext.0 * unit).abs(), (ext.1 * unit).abs());
    let out = Output::new(width, height, *limits)?;
    // The device is the picture itself: the window maps onto all of it. A
    // device pixel is the screen's, for thin pens and patterns.
    let pixel = POINTS_PER_INCH / SCREEN_DPI;
    let device = Transform::default();
    let per_mm = (
        SCREEN_DPI / crate::gdi::MM_PER_INCH,
        SCREEN_DPI / crate::gdi::MM_PER_INCH,
    );
    let mut gdi = Gdi::new(out, fonts, device, per_mm);
    gdi.pixel = pixel;
    gdi.dc.map_mode = MM_ANISOTROPIC;
    gdi.dc.window_org = org;
    gdi.dc.window_ext = ext;
    gdi.dc.viewport_ext = (width, height);

    let mut table = Table {
        places: vec![None; objects],
        free: 0,
    };
    for record in records(body) {
        if progress.is_cancelled() {
            return Err(MetafileError::Cancelled);
        }
        let record = record?;
        one(&mut gdi, &mut table, &record)?;
    }
    gdi.flush()?;
    Ok(gdi.out.finish())
}

/// A bitmap record's picture, or the reason it is left out.
fn bitmap(
    gdi: &mut Gdi<'_>,
    packed: &[u8],
) -> Result<Option<Arc<kernkraft_scene::Bitmap>>, MetafileError> {
    let decoded = dib::split(packed)
        .and_then(|(info, bits)| dib::decode(info, bits, Alpha::Opaque, gdi.out.pixels_left()));
    match decoded {
        Ok(image) => {
            gdi.out
                .take_pixels(u64::from(image.width) * u64::from(image.height))?;
            Ok(Some(Arc::new(image)))
        }
        Err(Fault::Unsupported(what)) => {
            gdi.out.skip(what);
            Ok(None)
        }
        Err(Fault::Fatal(error)) => Err(error),
    }
}

/// Draws the DIB `packed`: `part` of it into `dest`.
fn draw_bitmap(
    gdi: &mut Gdi<'_>,
    packed: &[u8],
    dest: Box4,
    part: Box4,
    rop: u32,
) -> Result<(), MetafileError> {
    let Some(image) = bitmap(gdi, packed)? else {
        return Ok(());
    };
    gdi.blit(dest, Some(Source { image, part }), rop, 1.0)
}

/// `x, y, width, height` as the corners of a box.
fn corners(x: f64, y: f64, width: f64, height: f64) -> Box4 {
    [x, y, x + width, y + height]
}

fn one(gdi: &mut Gdi<'_>, table: &mut Table, r: &Record<'_>) -> Result<(), MetafileError> {
    match r.function {
        0x001E => gdi.save()?,
        0x0127 => gdi.restore(i32::from(r.data.i16(0)?)),
        0x0102 => gdi.dc.opaque = r.word(0)? == 2,
        0x0103 => {
            // The picture is the viewport whatever the mode.
        }
        0x0104 => gdi.dc.rop2 = u32::from(r.word(0)?),
        0x0106 => {
            gdi.dc.rule = if r.word(0)? == 2 {
                kernkraft_scene::FillRule::NonZero
            } else {
                kernkraft_scene::FillRule::EvenOdd
            }
        }
        0x012E => gdi.dc.align = u32::from(r.word(0)?),
        0x0201 => gdi.dc.bk_colour = r.data.u32(0)?,
        0x0209 => gdi.dc.text_colour = r.data.u32(0)?,
        WINDOW_ORG => gdi.dc.window_org = r.yx(0)?,
        WINDOW_EXT => gdi.dc.window_ext = r.yx(0)?,
        0x020F => {
            let (x, y) = r.yx(0)?;
            gdi.dc.window_org.0 += x;
            gdi.dc.window_org.1 += y;
        }
        0x0410 => {
            // `yDenom`, `yNum`, `xDenom`, `xNum`.
            let ratio = |num: f64, denom: f64| if denom == 0.0 { 1.0 } else { num / denom };
            gdi.dc.window_ext.1 *= ratio(r.short(1)?, r.short(0)?);
            gdi.dc.window_ext.0 *= ratio(r.short(3)?, r.short(2)?);
        }
        0x0213 => {
            let to = r.yx(0)?;
            gdi.lines_to(&[to])?;
        }
        0x0214 => gdi.move_to(r.yx(0)?),
        0x0220 => {
            let (x, y) = r.yx(0)?;
            let map = gdi.map();
            let moved = gdi
                .dc
                .clip
                .moved(map.xx * x + map.xy * y, map.yx * x + map.yy * y);
            gdi.out.count(moved)?;
        }
        0x0416 => {
            let path = gdi.region(&[r.rectangle(0)?]);
            gdi.dc.clip.intersect(path)?;
        }
        0x0415 => {
            let path = gdi.region(&[r.rectangle(0)?]);
            let around = gdi.out.around();
            gdi.dc.clip.exclude(&path, around)?;
        }
        0x041B => gdi.rectangle(r.rectangle(0)?)?,
        0x0418 => gdi.ellipse(r.rectangle(0)?)?,
        0x061C => gdi.round_rectangle(r.rectangle(2)?, (r.short(1)?, r.short(0)?))?,
        0x0817 | 0x081A | 0x0830 => {
            let kind = match r.function {
                0x081A => Arc3::Pie,
                0x0830 => Arc3::Chord,
                _ => Arc3::Open,
            };
            gdi.arc(r.rectangle(4)?, r.yx(2)?, r.yx(0)?, kind)?;
        }
        0x0324 | 0x0325 => {
            let points = r.points(2, usize::from(r.word(0)?))?;
            if r.function == 0x0324 {
                gdi.polygons(&[points])?;
            } else {
                gdi.open(&points, false)?;
            }
        }
        0x0538 => {
            let count = r.data.count(usize::from(r.word(0)?), 2, 2)?;
            let mut at = 2 + 2 * count;
            let mut all = Vec::with_capacity(count);
            for i in 0..count {
                let points = usize::from(r.word(1 + i)?);
                all.push(r.points(at, points)?);
                at += 4 * points;
            }
            gdi.polygons(&all)?;
        }
        0x041F => {
            let (x, y) = r.yx(2)?;
            let brush = Brush::Solid(r.data.u32(0)?);
            gdi.fill_region(&[[x, y, x + 1.0, y + 1.0]], &brush)?;
        }
        0x061D => {
            let (x, y) = r.yx(4)?;
            let dest = corners(x, y, r.short(3)?, r.short(2)?);
            gdi.blit(dest, None, r.data.u32(0)?, 1.0)?;
        }
        0x012D => {
            let index = r.word(0)?;
            match table.get(index) {
                Some(object) => gdi.select(object)?,
                None => gdi.out.skip("a selection of an object never made"),
            }
        }
        0x01F0 => {
            table.delete(r.word(0)?);
        }
        0x02FA => table.add(Object::Pen(Pen {
            style: u32::from(r.word(0)?),
            width: r.short(1)?,
            colour: r.data.u32(6)?,
            dashes: Vec::new(),
        }))?,
        0x02FC => {
            let colour = r.data.u32(2)?;
            table.add(Object::Brush(match r.word(0)? {
                1 => Brush::Null,
                2 => Brush::Hatch(u32::from(r.word(3)?), colour),
                _ => Brush::Solid(colour),
            }))?
        }
        0x02FB => {
            // The face name ends at its first zero, within 32 bytes.
            let name = r.data.from(18)?.0;
            let name = name.split(|&b| b == 0).next().unwrap_or_default();
            let name = &name[..name.len().min(32)];
            gdi.dc.font.charset = 0;
            let family = gdi.decode(name);
            table.add(Object::Font(Font {
                family,
                height: r.short(0)?,
                weight: i32::from(r.data.i16(8)?),
                italic: r.data.u8(10)? != 0,
                underline: r.data.u8(11)? != 0,
                strikeout: r.data.u8(12)? != 0,
                escapement: r.short(2)? / 10.0,
                charset: r.data.u8(13)?,
            }))?
        }
        0x00F7 => {
            let count = r.data.count(usize::from(r.word(1)?), 4, 4)?;
            let entries = r.data.slice(4, 4 * count)?;
            // `PaletteEntry` (2.2.2.13) is flags, blue, green, red.
            let colours = entries
                .as_chunks::<4>()
                .0
                .iter()
                .map(|e| [e[3], e[2], e[1]]);
            table.add(Object::Palette(Rc::new(colours.collect())))?
        }
        0x0234 => {
            if let Some(object) = table.get(r.word(0)?) {
                gdi.select(object)?;
            }
        }
        0x0142 => {
            let style = r.word(0)?;
            let brush = match bitmap(gdi, r.data.from(4)?.0)? {
                Some(image) if style != 1 => Brush::Pattern(image),
                _ => Brush::Solid(0),
            };
            table.add(Object::Brush(brush))?;
        }
        0x01F9 => {
            gdi.out.skip("a brush of a device bitmap");
            table.add(Object::Brush(Brush::Solid(0)))?;
        }
        0x06FF => table.add(Object::Region(Rc::new(scans(r.data)?)))?,
        0x012C => match table.get(r.word(0)?).cloned() {
            Some(object @ Object::Region(_)) => gdi.select(&object)?,
            // No region selects the whole picture (2.3.4.9).
            _ => gdi.dc.clip.reset(),
        },
        0x012B => {
            if let Some(Object::Region(boxes)) = table.get(r.word(0)?).cloned() {
                let brush = gdi.dc.brush.clone();
                gdi.fill_region(&boxes, &brush)?;
            }
        }
        0x0228 => {
            let region = table.get(r.word(0)?).cloned();
            let brush = table.get(r.word(1)?).cloned();
            if let (Some(Object::Region(boxes)), Some(Object::Brush(brush))) = (region, brush) {
                gdi.fill_region(&boxes, &brush)?;
            }
        }
        0x0521 => {
            let length = usize::from(r.word(0)?);
            let text = gdi.decode(r.data.slice(2, length)?);
            let after = 2 + length + length % 2;
            let at = (
                f64::from(r.data.i16(after + 2)?),
                f64::from(r.data.i16(after)?),
            );
            gdi.text(TextRun {
                content: Content::Text(text),
                at,
                advances: None,
                opaque: None,
                clip: None,
            })?;
        }
        0x0A32 => ext_text_out(gdi, r)?,
        0x0F43 => {
            let dest = corners(r.short(10)?, r.short(9)?, r.short(8)?, r.short(7)?);
            let (w, h) = (r.short(4)?, r.short(3)?);
            let packed = r.data.from(22)?.0;
            // The source of `StretchDIB` is measured from the bottom of a
            // bitmap stored bottom up.
            let mut top = r.short(5)?;
            let stored = Bytes(packed).i32(8)?;
            if stored > 0 {
                top = f64::from(stored) - top - h;
            }
            let part = [r.short(6)?, top, w, h];
            draw_bitmap(gdi, packed, dest, part, r.data.u32(0)?)?;
        }
        0x0B41 => {
            let rop = r.data.u32(0)?;
            // Without a bitmap the record is its rectangles and a zero.
            if r.data.len() / 2 == usize::from(r.function >> 8) {
                let dest = corners(r.short(10)?, r.short(9)?, r.short(8)?, r.short(7)?);
                gdi.blit(dest, None, rop, 1.0)?;
            } else {
                let dest = corners(r.short(9)?, r.short(8)?, r.short(7)?, r.short(6)?);
                let part = [r.short(5)?, r.short(4)?, r.short(3)?, r.short(2)?];
                draw_bitmap(gdi, r.data.from(20)?.0, dest, part, rop)?;
            }
        }
        0x0940 => {
            let rop = r.data.u32(0)?;
            if r.data.len() / 2 == usize::from(r.function >> 8) {
                let dest = corners(r.short(8)?, r.short(7)?, r.short(6)?, r.short(5)?);
                gdi.blit(dest, None, rop, 1.0)?;
            } else {
                let (w, h) = (r.short(5)?, r.short(4)?);
                let dest = corners(r.short(7)?, r.short(6)?, w, h);
                let part = [r.short(3)?, r.short(2)?, w, h];
                draw_bitmap(gdi, r.data.from(16)?.0, dest, part, rop)?;
            }
        }
        0x0D33 => {
            let (w, h) = (r.short(6)?, r.short(5)?);
            let dest = corners(r.short(8)?, r.short(7)?, w, h);
            let packed = r.data.from(18)?.0;
            let stored = Bytes(packed).i32(8)?;
            let mut top = r.short(3)?;
            if stored > 0 {
                top = f64::from(stored) - top - h;
            }
            draw_bitmap(gdi, packed, dest, [r.short(4)?, top, w, h], SRC_COPY)?;
        }
        0x0429 => gdi.out.skip("a region's frame"),
        0x012A => gdi.out.skip("an inverted region"),
        0x0419 | 0x0548 => gdi.out.skip("a flood fill"),
        0x0922 | 0x0B23 => gdi.out.skip("a device bitmap"),
        0x0108 | 0x020A => gdi.out.skip("extra space between letters"),
        0x0149 => {
            if r.word(0)? != 0 {
                gdi.out.skip("a right to left layout");
            }
        }
        function if NO_EFFECT.contains(&function) => {}
        function => gdi.out.skip(format!("WMF record {function:#06X}")),
    }
    Ok(())
}

/// The boxes of a region's scans ([MS-WMF] 2.2.1.5).
fn scans(data: Bytes<'_>) -> Result<Vec<Box4>, MetafileError> {
    let at = |i: usize| data.i16(2 * i).map(f64::from);
    let count = data.u16(10)?;
    let mut word = 11;
    let mut boxes = Vec::new();
    for _ in 0..count {
        let ends = usize::from(data.u16(2 * word)?);
        let (top, bottom) = (at(word + 1)?, at(word + 2)?);
        for pair in 0..ends / 2 {
            let left = at(word + 3 + 2 * pair)?;
            let right = at(word + 4 + 2 * pair)?;
            boxes.push([left, top, right, bottom]);
        }
        word += 4 + ends;
    }
    Ok(boxes)
}

/// `META_EXTTEXTOUT` (2.3.3.5): the string, then how far each byte of it
/// moves the pen, if the record is long enough to say.
fn ext_text_out(gdi: &mut Gdi<'_>, r: &Record<'_>) -> Result<(), MetafileError> {
    const OPAQUE: u16 = 0x0002;
    const CLIPPED: u16 = 0x0004;
    const GLYPH_INDEX: u16 = 0x0010;
    const PAIRS: u16 = 0x2000;
    let at = r.yx(0)?;
    let length = usize::from(r.word(2)?);
    let options = r.word(3)?;
    let mut offset = 8;
    let mut rect = None;
    if options & (OPAQUE | CLIPPED) != 0 {
        rect = Some([r.short(4)?, r.short(5)?, r.short(6)?, r.short(7)?]);
        offset += 8;
    }
    let bytes = r.data.slice(offset, length)?;
    offset += length + length % 2;
    let each = if options & PAIRS != 0 { 4 } else { 2 };
    let advances = if r.data.len() >= offset + each * length && length > 0 {
        let mut all = Vec::with_capacity(length);
        for i in 0..length {
            let x = f64::from(r.data.i16(offset + each * i)?);
            let y = if each == 4 {
                f64::from(r.data.i16(offset + each * i + 2)?)
            } else {
                0.0
            };
            all.push((x, y));
        }
        Some(all)
    } else {
        None
    };
    let content = if options & GLYPH_INDEX != 0 {
        // The string is then 16 bit glyph numbers, `length` of them.
        Content::Glyphs(r.data.utf16(8 + usize::from(rect.is_some()) * 8, length)?)
    } else {
        Content::Text(gdi.decode(bytes))
    };
    gdi.text(TextRun {
        content,
        at,
        advances,
        opaque: rect.filter(|_| options & OPAQUE != 0),
        clip: rect.filter(|_| options & CLIPPED != 0),
    })
}

/// Whether the bytes are a WMF's header.
pub(crate) fn is_header(bytes: &[u8]) -> bool {
    let bytes = Bytes(bytes);
    let kind = bytes.u16(0).unwrap_or(0);
    (kind == 1 || kind == 2) && bytes.u16(2).ok() == Some(HEADER_WORDS)
}
