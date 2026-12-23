// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The objects EMF+ records make ([MS-EMFPLUS] 2.2.1).

use std::sync::Arc;

use image::ImageFormat;
use kernkraft_scene::{
    Bitmap, Cap, Dash, EndKind, EndSize, Join, LineEnd, Path, Point, Rect, Rgba, Transform,
};

use super::read::{argb, matrix, points, rect, Coding};
use crate::bytes::Bytes;
use crate::dib::{self, Fault};
use crate::draw::HATCHES;
use crate::output::Output;
use crate::MetafileError;

/// `BrushData` flags (2.1.2.1).
const HAS_PATH: u32 = 0x01;
const HAS_TRANSFORM: u32 = 0x02;
const PRESET_COLOURS: u32 = 0x04;
const BLEND_H: u32 = 0x08;
const BLEND_V: u32 = 0x10;
/// The dash patterns of the `LineStyle` values from dash (2.1.1.18), in pen
/// widths.
const DASHES: [&[(f64, f64)]; 4] = [
    &[(3.0, 1.0)],
    &[(1.0, 1.0)],
    &[(3.0, 1.0), (1.0, 1.0)],
    &[(3.0, 1.0), (1.0, 1.0), (1.0, 1.0)],
];
/// The most lengths of a dash pattern kept, as GDI's pens have.
const MOST_DASH_LENGTHS: usize = 16;
/// The most colours a gradient may list.
const MOST_STOPS: usize = 1024;

#[derive(Clone)]
pub(crate) enum Brush {
    Solid(Rgba),
    Hatch {
        rows: [u8; 8],
        foreground: Rgba,
        background: Rgba,
    },
    Texture {
        image: Arc<Bitmap>,
        transform: Transform,
        mirror: (bool, bool),
    },
    Linear {
        area: Rect,
        stops: Vec<(f64, Rgba)>,
        transform: Transform,
    },
    PathGradient {
        outline: Path,
        centre: Point,
        stops: Vec<(f64, Rgba)>,
        transform: Transform,
    },
}

#[derive(Clone)]
pub(crate) struct Pen {
    pub brush: Brush,
    /// In the unit given, world units when it is 0.
    pub width: f64,
    pub unit: u32,
    pub cap: Cap,
    pub join: Join,
    pub dash: Dash,
    pub head: Option<LineEnd>,
    pub tail: Option<LineEnd>,
}

pub(crate) enum Region {
    Rect(Rect),
    Path(Path),
    Empty,
    Infinite,
    /// `RegionNodeDataType` (2.1.1.27) 1 to 5 over two children.
    Node(u32, Box<Region>, Box<Region>),
}

#[derive(Clone)]
pub(crate) struct Font {
    pub family: String,
    pub size: f64,
    pub unit: u32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strikeout: bool,
}

#[derive(Clone, Copy)]
pub(crate) struct StringFormat {
    pub flags: u32,
    /// Near, centre and far as 0, 1 and 2.
    pub across: u32,
    pub down: u32,
    /// In ems.
    pub leading: f64,
}

impl Default for StringFormat {
    fn default() -> StringFormat {
        // GDI+'s generic format pads a sixth of an em before a line.
        StringFormat {
            flags: 0,
            across: 0,
            down: 0,
            leading: 1.0 / 6.0,
        }
    }
}

pub(crate) enum Object {
    Brush(Brush),
    Pen(Box<Pen>),
    Path(Path),
    Region(Region),
    Image(Arc<Bitmap>),
    Font(Font),
    Format(StringFormat),
}

/// The object of type `kind` ([MS-EMFPLUS] 2.1.1.22) in `data`, or nothing,
/// reported, for one that is not drawn.
pub(crate) fn read(
    kind: u16,
    data: Bytes<'_>,
    out: &mut Output,
) -> Result<Option<Object>, MetafileError> {
    Ok(match kind {
        1 => brush(data, 4, out)?.map(Object::Brush),
        2 => pen(data, out)?.map(|p| Object::Pen(Box::new(p))),
        3 => Some(Object::Path(path(data)?)),
        4 => Some(Object::Region(region(data, &mut 8, 0)?)),
        5 => image(data, out)?.map(Object::Image),
        6 => Some(Object::Font(font(data)?)),
        7 => Some(Object::Format(StringFormat {
            flags: data.u32(4)?,
            across: data.u32(12)?,
            down: data.u32(16)?,
            leading: data.f32(40)?,
        })),
        // Image attributes change how edges are sampled.
        8 => None,
        _ => {
            out.skip(format!("an EMF+ object of type {kind}"));
            None
        }
    })
}

/// A brush whose type is at `at`, after its version.
fn brush(data: Bytes<'_>, at: usize, out: &mut Output) -> Result<Option<Brush>, MetafileError> {
    let kind = data.u32(at)?;
    let data = data.from(at + 4)?;
    Ok(match kind {
        0 => Some(Brush::Solid(argb(data, 0)?)),
        1 => {
            let style = data.u32(0)?;
            let rows = match HATCHES.get(style as usize) {
                Some(rows) => *rows,
                None => {
                    out.skip("a fine hatch style, drawn as a coarse one");
                    HATCHES[0]
                }
            };
            Some(Brush::Hatch {
                rows,
                foreground: argb(data, 4)?,
                background: argb(data, 8)?,
            })
        }
        2 => {
            let flags = data.u32(0)?;
            let wrap = data.u32(4)?;
            let mut at = 8;
            let mut transform = Transform::default();
            if flags & HAS_TRANSFORM != 0 {
                transform = matrix(data, at)?;
                at += 24;
            }
            if wrap == 4 {
                out.skip("a texture that does not repeat, drawn repeating");
            }
            image(data.from(at)?, out)?.map(|image| Brush::Texture {
                image,
                transform,
                mirror: (wrap == 1 || wrap == 3, wrap == 2 || wrap == 3),
            })
        }
        3 => Some(path_gradient(data, out)?),
        4 => Some(linear_gradient(data)?),
        _ => {
            out.skip(format!("an EMF+ brush of type {kind}"));
            None
        }
    })
}

/// `count`, positions and then values, as blend and preset colour data lay
/// them out.
fn blend(data: Bytes<'_>, at: usize) -> Result<(Vec<f64>, usize), MetafileError> {
    let count = data.u32(at)? as usize;
    if count > MOST_STOPS {
        return Err(MetafileError::TooLarge("gradient colours"));
    }
    let count = data.count(count, at + 4, 8)?;
    let positions = (0..count)
        .map(|i| data.f32(at + 4 + 4 * i))
        .collect::<Result<_, _>>()?;
    Ok((positions, at + 4 + 4 * count))
}

fn mix(a: Rgba, b: Rgba, t: f64) -> Rgba {
    let t = t.clamp(0.0, 1.0);
    let one = |x: u8, y: u8| (f64::from(x) + (f64::from(y) - f64::from(x)) * t).round() as u8;
    Rgba {
        r: one(a.r, b.r),
        g: one(a.g, b.g),
        b: one(a.b, b.b),
        a: one(a.a, b.a),
    }
}

/// The stops of a gradient from `start` to `end`, with whatever preset
/// colours or blend factors lie at `at`.
fn stops(
    data: Bytes<'_>,
    at: usize,
    flags: u32,
    start: Rgba,
    end: Rgba,
) -> Result<Vec<(f64, Rgba)>, MetafileError> {
    if flags & PRESET_COLOURS != 0 {
        let (positions, values) = blend(data, at)?;
        positions
            .iter()
            .enumerate()
            .map(|(i, &p)| Ok((p, argb(data, values + 4 * i)?)))
            .collect()
    } else if flags & (BLEND_H | BLEND_V) != 0 {
        let (positions, values) = blend(data, at)?;
        positions
            .iter()
            .enumerate()
            .map(|(i, &p)| Ok((p, mix(start, end, data.f32(values + 4 * i)?))))
            .collect()
    } else {
        Ok(vec![(0.0, start), (1.0, end)])
    }
}

/// `EmfPlusLinearGradientBrushData` (2.2.2.24).
fn linear_gradient(data: Bytes<'_>) -> Result<Brush, MetafileError> {
    let flags = data.u32(0)?;
    let area = rect(data, 8, false)?;
    let (start, end) = (argb(data, 24)?, argb(data, 28)?);
    let mut at = 40;
    let mut transform = Transform::default();
    if flags & HAS_TRANSFORM != 0 {
        transform = matrix(data, at)?;
        at += 24;
    }
    Ok(Brush::Linear {
        area,
        stops: stops(data, at, flags, start, end)?,
        transform,
    })
}

/// `EmfPlusPathGradientBrushData` (2.2.2.29). Its stops run from the centre
/// outwards.
fn path_gradient(data: Bytes<'_>, out: &mut Output) -> Result<Brush, MetafileError> {
    let flags = data.u32(0)?;
    let middle = argb(data, 8)?;
    let centre = (data.f32(12)?, data.f32(16)?);
    let count = data.count(data.u32(20)? as usize, 24, 4)?;
    let mut around = (0..count).map(|i| argb(data, 24 + 4 * i));
    let edge = around.next().transpose()?.unwrap_or(middle);
    for other in around {
        if other? != edge {
            out.skip("a path gradient with several edge colours, drawn with one");
            break;
        }
    }
    let mut at = 24 + 4 * count;
    let outline = if flags & HAS_PATH != 0 {
        let size = data.u32(at)? as usize;
        let outline = path(Bytes(data.slice(at + 4, size)?))?;
        at += 4 + size;
        outline
    } else {
        let count = data.u32(at)? as usize;
        let (corners, _) = points(data, at + 4, count, Coding::Floats)?;
        at += 4 + 8 * count;
        Path::polygon(&corners)
    };
    let mut transform = Transform::default();
    if flags & HAS_TRANSFORM != 0 {
        transform = matrix(data, at)?;
        at += 24;
    }
    // The optional blend runs from the edge to the centre.
    let mut stops = stops(data, at, flags & !PRESET_COLOURS, middle, edge)?;
    if flags & PRESET_COLOURS != 0 {
        stops = self::stops(data, at, flags, middle, edge)?
            .into_iter()
            .rev()
            .map(|(p, c)| (1.0 - p, c))
            .collect();
    }
    Ok(Brush::PathGradient {
        outline,
        centre,
        stops,
        transform,
    })
}

/// A line end of a `LineCapType` (2.1.1.17): what the ends of a stroke take,
/// or a shape drawn on the end.
fn cap(kind: u32, out: &mut Output) -> (Cap, Option<LineEnd>) {
    let end = |kind| LineEnd {
        kind,
        width: EndSize::Medium,
        length: EndSize::Medium,
    };
    match kind {
        0 | 0x10 => (Cap::Flat, None),
        1 => (Cap::Square, None),
        2 => (Cap::Round, None),
        0x12 => (Cap::Flat, Some(end(EndKind::Oval))),
        0x13 => (Cap::Flat, Some(end(EndKind::Diamond))),
        0x14 => (Cap::Flat, Some(end(EndKind::Triangle))),
        _ => {
            out.skip("a line cap of its own shape, drawn flat");
            (Cap::Flat, None)
        }
    }
}

/// `EmfPlusPen` (2.2.1.7): the pen data, whose fields are there as its flags
/// say, then the brush it draws with.
fn pen(data: Bytes<'_>, out: &mut Output) -> Result<Option<Pen>, MetafileError> {
    let flags = data.u32(8)?;
    let unit = data.u32(12)?;
    let width = data.f32(16)?;
    let mut at = 20;
    let mut field = |flag: u32, size: usize| {
        (flags & flag != 0).then(|| {
            let here = at;
            at += size;
            here
        })
    };
    // In the order of the fields.
    let _transform = field(0x001, 24);
    let start = field(0x002, 4);
    let end = field(0x004, 4);
    let join = field(0x008, 4);
    let miter = field(0x010, 4);
    let style = field(0x020, 4);
    let _dash_cap = field(0x040, 4);
    let _offset = field(0x080, 4);
    let mut pattern = Vec::new();
    if flags & 0x100 != 0 {
        let count = data.count(data.u32(at)? as usize, at + 4, 4)?;
        if count > MOST_DASH_LENGTHS {
            out.skip("a dash pattern of more than 16 lengths, cut short");
        }
        for i in 0..count.min(MOST_DASH_LENGTHS) {
            pattern.push(data.f32(at + 4 + 4 * i)?.max(0.0));
        }
        at += 4 + 4 * count;
    }
    if flags & 0x200 != 0 {
        at += 4;
    }
    if flags & 0x400 != 0 {
        let count = data.count(data.u32(at)? as usize, at + 4, 4)?;
        out.skip("a compound line, drawn single");
        at += 4 + 4 * count;
    }
    for flag in [0x800, 0x1000] {
        if flags & flag != 0 {
            out.skip("a line cap of its own shape, drawn flat");
            let size = data.u32(at)? as usize;
            data.slice(at + 4, size)?;
            at += 4 + size;
        }
    }
    let mut ends = |at: Option<usize>| -> Result<(Cap, Option<LineEnd>), MetafileError> {
        Ok(match at {
            Some(at) => cap(data.u32(at)?, out),
            None => (Cap::Flat, None),
        })
    };
    let (start_cap, head) = ends(start)?;
    let (end_cap, tail) = ends(end)?;
    let limit = miter.map(|at| data.f32(at)).transpose()?.unwrap_or(10.0);
    let join = match join.map(|at| data.u32(at)).transpose()?.unwrap_or(0) {
        1 => Join::Bevel,
        2 => Join::Round,
        _ => Join::Miter { limit },
    };
    let dash = match style.map(|at| data.u32(at)).transpose()?.unwrap_or(0) {
        style @ 1..=4 => Dash::Custom(DASHES[style as usize - 1].to_vec()),
        _ if !pattern.is_empty() => Dash::Custom(
            pattern
                .chunks(2)
                .map(|c| (c[0], c.get(1).copied().unwrap_or(c[0])))
                .collect(),
        ),
        _ => Dash::Solid,
    };
    let Some(brush) = brush(data, at + 4, out)? else {
        return Ok(None);
    };
    Ok(Some(Pen {
        brush,
        width,
        unit,
        cap: if start_cap == Cap::Flat {
            end_cap
        } else {
            start_cap
        },
        join,
        dash,
        head,
        tail,
    }))
}

/// `EmfPlusPath` (2.2.1.6): points, then a type for each.
pub(crate) fn path(data: Bytes<'_>) -> Result<Path, MetafileError> {
    const RELATIVE: u32 = 0x0800;
    const COMPRESSED: u32 = 0x4000;
    const BEZIER: u8 = 3;
    const CLOSE: u8 = 0x80;
    let count = data.u32(4)? as usize;
    let flags = data.u32(8)?;
    let coding = Coding::of(flags & COMPRESSED != 0, flags & RELATIVE != 0);
    let (points, mut at) = points(data, 12, count, coding)?;
    let mut types = Vec::with_capacity(points.len());
    while types.len() < points.len() {
        if flags & RELATIVE != 0 {
            // Run length coded: a count, then the type it repeats.
            let run = usize::from(data.u8(at)? & 0x3F);
            let kind = data.u8(at + 1)?;
            if run == 0 {
                return Err(MetafileError::BadRecord(3));
            }
            types.extend(std::iter::repeat_n(
                kind,
                run.min(points.len() - types.len()),
            ));
            at += 2;
        } else {
            types.push(data.u8(at)?);
            at += 1;
        }
    }
    let mut path = Path::new();
    let mut i = 0;
    while let (Some(&point), Some(&kind)) = (points.get(i), types.get(i)) {
        let mut taken = 1;
        match kind & 0x07 {
            0 => path.move_to(point),
            BEZIER => {
                let Some(three) = points.get(i..i + 3) else {
                    break;
                };
                path.cubic_to(three[0], three[1], three[2]);
                taken = 3;
            }
            _ => path.line_to(point),
        }
        if types.get(i + taken - 1).is_some_and(|k| k & CLOSE != 0) {
            path.close();
        }
        i += taken;
    }
    Ok(path)
}

/// A `RegionNode` (2.2.2.40) at `at`, which moves past it.
fn region(data: Bytes<'_>, at: &mut usize, depth: usize) -> Result<Region, MetafileError> {
    const DEEPEST: usize = 32;
    if depth > DEEPEST {
        return Err(MetafileError::TooLarge("region nodes inside one another"));
    }
    let kind = data.u32(*at)?;
    *at += 4;
    Ok(match kind {
        1..=5 => {
            let left = region(data, at, depth + 1)?;
            let right = region(data, at, depth + 1)?;
            Region::Node(kind, Box::new(left), Box::new(right))
        }
        0x1000_0000 => {
            let r = rect(data, *at, false)?;
            *at += 16;
            Region::Rect(r)
        }
        0x1000_0001 => {
            let size = data.u32(*at)? as usize;
            let inner = path(Bytes(data.slice(*at + 4, size)?))?;
            *at += 4 + size;
            Region::Path(inner)
        }
        0x1000_0002 => Region::Empty,
        0x1000_0003 => Region::Infinite,
        _ => return Err(MetafileError::BadRecord(kind)),
    })
}

/// `EmfPlusImage` (2.2.1.4), decoded to a bitmap.
fn image(data: Bytes<'_>, out: &mut Output) -> Result<Option<Arc<Bitmap>>, MetafileError> {
    if data.u32(4)? != 1 {
        out.skip("a metafile inside a metafile");
        return Ok(None);
    }
    let most = out.pixels_left();
    let decoded = if data.u32(24)? == 1 {
        dib::decode_stream(data.from(28)?.0, None::<ImageFormat>, most)
    } else {
        pixels(data, most)
    };
    match decoded {
        Ok(image) => {
            out.take_pixels(u64::from(image.width) * u64::from(image.height))?;
            Ok(Some(Arc::new(image)))
        }
        Err(Fault::Unsupported(what)) => {
            out.skip(what);
            Ok(None)
        }
        Err(Fault::Fatal(error)) => Err(error),
    }
}

/// The pixels of an `EmfPlusBitmap` (2.2.2.2) stored plain.
fn pixels(data: Bytes<'_>, most: u64) -> Result<Bitmap, Fault> {
    let (width, height) = (data.i32(8)?, data.i32(12)?);
    let stride = data.i32(16)?;
    let format = data.u32(20)?;
    let (Ok(width), Ok(height)) = (u32::try_from(width), u32::try_from(height)) else {
        return Err(Fault::Unsupported("a bitmap with no size"));
    };
    if u64::from(width) * u64::from(height) > most {
        return Err(Fault::Fatal(MetafileError::TooLarge("bitmap pixels")));
    }
    // `PixelFormat` (2.1.1.25): bits to a pixel in its second byte.
    let bits = (format >> 8 & 0xFF) as usize;
    if !matches!(bits, 1 | 4 | 8 | 16 | 24 | 32) {
        return Err(Fault::Unsupported("a bitmap of an unknown pixel format"));
    }
    let mut at = 28;
    let mut palette = Vec::new();
    if bits <= 8 {
        let count = data.count(data.u32(at + 4)? as usize, at + 8, 4)?;
        for i in 0..count {
            palette.push(argb(data, at + 8 + 4 * i)?);
        }
        at += 8 + 4 * count;
    }
    let row = (width as usize * bits).div_ceil(8);
    let step = stride.unsigned_abs() as usize;
    if step < row || width == 0 || height == 0 {
        return Err(Fault::Unsupported("a bitmap with no size"));
    }
    // The last row need not be padded.
    let held = step
        .checked_mul(height as usize - 1)
        .and_then(|v| v.checked_add(row))
        .ok_or(Fault::Unsupported("a bitmap cut short"))?;
    let all = Bytes(data.slice(at, held)?);
    let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
    for y in 0..height as usize {
        let line = if stride < 0 {
            height as usize - 1 - y
        } else {
            y
        };
        let row = Bytes(all.slice(line * step, row)?);
        for x in 0..width as usize {
            let pixel = match bits {
                1 | 4 | 8 => {
                    let per = 8 / bits;
                    let byte = row.u8(x / per)?;
                    let index = byte >> (8 - bits * (x % per + 1)) & (0xFF >> (8 - bits));
                    palette
                        .get(usize::from(index))
                        .map_or([0, 0, 0, 255], |c| [c.r, c.g, c.b, c.a])
                }
                16 => {
                    let v = row.u16(x * 2)?;
                    // 5-6-5, else 5-5-5.
                    let six = format & 0xFF == 0x06;
                    let five = |v: u16| ((v & 0x1F) * 255 / 31) as u8;
                    if six {
                        let green = ((v >> 5 & 0x3F) * 255 / 63) as u8;
                        [five(v >> 11), green, five(v), 255]
                    } else {
                        [five(v >> 10), five(v >> 5), five(v), 255]
                    }
                }
                24 => {
                    let p = row.slice(x * 3, 3)?;
                    [p[2], p[1], p[0], 255]
                }
                _ => {
                    let p = row.slice(x * 4, 4)?;
                    let alpha = match format {
                        0x0026_200A => p[3],
                        0x000E_200B => p[3],
                        _ => 255,
                    };
                    let premultiplied = format == 0x000E_200B;
                    let [r, g, b] = [p[2], p[1], p[0]].map(|c| {
                        if premultiplied && alpha != 0 {
                            (u32::from(c) * 255 / u32::from(alpha)).min(255) as u8
                        } else {
                            c
                        }
                    });
                    [r, g, b, alpha]
                }
            };
            rgba.extend_from_slice(&pixel);
        }
    }
    Ok(Bitmap {
        width,
        height,
        rgba,
    })
}

/// `EmfPlusFont` (2.2.1.3).
fn font(data: Bytes<'_>) -> Result<Font, MetafileError> {
    let style = data.u32(12)?;
    // A face name has 32 units in GDI (`LF_FACESIZE`), the last a zero.
    let length = (data.u32(20)? as usize).min(32);
    Ok(Font {
        size: data.f32(4)?,
        unit: data.u32(8)?,
        family: String::from_utf16_lossy(&data.utf16(24, length)?),
        bold: style & 1 != 0,
        italic: style & 2 != 0,
        underline: style & 4 != 0,
        strikeout: style & 8 != 0,
    })
}
