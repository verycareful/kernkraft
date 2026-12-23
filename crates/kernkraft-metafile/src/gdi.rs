// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The device context WMF and EMF records act on: the selected objects, the
//! maps from logical units to the picture, and the states saved.

use std::rc::Rc;
use std::sync::Arc;

use kernkraft_scene::{Bitmap, FillRule, Path, Point, Rgba, Transform};
use kernkraft_typeset::fonts::FontSet;

use crate::draw::Pending;
use crate::output::{affine, size_of, then, Clip, Output};
use crate::MetafileError;

/// The most states saved one over another.
const SAVE_DEPTH: usize = 256;
/// Millimetres in an inch.
pub(crate) const MM_PER_INCH: f64 = 25.4;
/// Points in an inch.
pub(crate) const POINTS_PER_INCH: f64 = 72.0;

/// `MapMode` ([MS-WMF] 2.1.1.16). The fixed modes are units of a length,
/// with `y` upwards.
pub(crate) const MM_TEXT: u32 = 1;
const MM_LOMETRIC: u32 = 2;
const MM_HIMETRIC: u32 = 3;
const MM_LOENGLISH: u32 = 4;
const MM_HIENGLISH: u32 = 5;
const MM_TWIPS: u32 = 6;
const MM_ISOTROPIC: u32 = 7;
pub(crate) const MM_ANISOTROPIC: u32 = 8;

#[derive(Clone)]
pub(crate) struct Pen {
    /// `PenStyle` ([MS-WMF] 2.1.1.23): line, end cap, join and type bits.
    pub style: u32,
    /// In logical units.
    pub width: f64,
    pub colour: u32,
    /// Lengths of dashes and gaps of a user style, in logical units.
    pub dashes: Vec<f64>,
}

#[derive(Clone)]
pub(crate) enum Brush {
    Null,
    Solid(u32),
    /// `HatchStyle` ([MS-WMF] 2.1.1.12) and colour.
    Hatch(u32, u32),
    Pattern(Arc<Bitmap>),
}

#[derive(Clone)]
pub(crate) struct Font {
    pub family: String,
    /// The `LogFont` height: the em's when negative, the cell's when
    /// positive.
    pub height: f64,
    pub weight: i32,
    pub italic: bool,
    pub underline: bool,
    pub strikeout: bool,
    /// Degrees anticlockwise.
    pub escapement: f64,
    pub charset: u8,
}

/// A rectangle as left, top, right, bottom.
pub(crate) type Box4 = [f64; 4];

#[derive(Clone)]
pub(crate) enum Object {
    Pen(Pen),
    Brush(Brush),
    Font(Font),
    Palette(Rc<Vec<[u8; 3]>>),
    Region(Rc<Vec<Box4>>),
    /// A kind that changes nothing drawn, which still takes a place.
    Other,
}

const BLACK_PEN: Pen = Pen {
    style: 0,
    width: 0.0,
    colour: 0,
    dashes: Vec::new(),
};

fn system_font() -> Font {
    Font {
        family: "Arial".to_string(),
        height: -12.0,
        weight: 400,
        italic: false,
        underline: false,
        strikeout: false,
        escapement: 0.0,
        charset: 0,
    }
}

/// The stock objects ([MS-EMF] 2.1.31) by the low part of their handle.
pub(crate) fn stock(index: u32) -> Object {
    let grey = |v: u32| Object::Brush(Brush::Solid(v << 16 | v << 8 | v));
    let pen = |style, colour| {
        Object::Pen(Pen {
            style,
            colour,
            ..BLACK_PEN
        })
    };
    match index {
        0 => grey(255),
        1 => grey(192),
        2 => grey(128),
        3 => grey(64),
        4 => grey(0),
        5 => Object::Brush(Brush::Null),
        6 => pen(0, 0x00FF_FFFF),
        7 => pen(0, 0),
        8 => pen(5, 0),
        10..=14 | 16 | 17 => Object::Font(system_font()),
        _ => Object::Other,
    }
}

#[derive(Clone)]
pub(crate) struct Dc {
    pub pen: Pen,
    pub brush: Brush,
    pub font: Font,
    pub palette: Rc<Vec<[u8; 3]>>,
    pub text_colour: u32,
    pub bk_colour: u32,
    pub opaque: bool,
    pub rule: FillRule,
    /// `TextAlignmentMode` flags ([MS-WMF] 2.1.2.3).
    pub align: u32,
    pub map_mode: u32,
    pub window_org: Point,
    pub window_ext: Point,
    pub viewport_org: Point,
    pub viewport_ext: Point,
    pub world: Transform,
    pub position: Point,
    pub clip: Clip,
    pub clockwise: bool,
    pub miter: f64,
    /// The binary raster operation ([MS-WMF] 2.1.1.2).
    pub rop2: u32,
}

impl Default for Dc {
    fn default() -> Dc {
        Dc {
            pen: BLACK_PEN,
            brush: Brush::Solid(0x00FF_FFFF),
            font: system_font(),
            palette: Rc::default(),
            text_colour: 0,
            bk_colour: 0x00FF_FFFF,
            opaque: true,
            rule: FillRule::EvenOdd,
            align: 0,
            map_mode: MM_TEXT,
            window_org: (0.0, 0.0),
            window_ext: (1.0, 1.0),
            viewport_org: (0.0, 0.0),
            viewport_ext: (1.0, 1.0),
            world: Transform::default(),
            position: (0.0, 0.0),
            clip: Clip::default(),
            clockwise: false,
            miter: 10.0,
            rop2: 13,
        }
    }
}

pub(crate) struct Gdi<'a> {
    pub dc: Dc,
    saved: Vec<Dc>,
    pub out: Output,
    pub fonts: &'a FontSet,
    /// From device units to the picture.
    pub device: Transform,
    /// A device pixel's size in the picture.
    pub pixel: f64,
    /// Device pixels in a millimetre.
    pub per_mm: Point,
    /// The path of the bracket, in the picture's space, and whether the
    /// bracket is open.
    pub path: Path,
    pub bracket: bool,
    pub pending: Pending,
    /// Set while drawing records are not to be drawn, as beside EMF+.
    pub silent: bool,
}

impl<'a> Gdi<'a> {
    pub fn new(out: Output, fonts: &'a FontSet, device: Transform, per_mm: Point) -> Gdi<'a> {
        Gdi {
            dc: Dc::default(),
            saved: Vec::new(),
            out,
            fonts,
            device,
            pixel: size_of(&device),
            per_mm,
            path: Path::new(),
            bracket: false,
            pending: Pending::default(),
            silent: false,
        }
    }

    /// From logical units to device units, the world transform aside.
    fn page(&self) -> Transform {
        let dc = &self.dc;
        let units_per_mm = match dc.map_mode {
            MM_LOMETRIC => Some(10.0),
            MM_HIMETRIC => Some(100.0),
            MM_LOENGLISH => Some(100.0 / MM_PER_INCH),
            MM_HIENGLISH => Some(1000.0 / MM_PER_INCH),
            MM_TWIPS => Some(1440.0 / MM_PER_INCH),
            _ => None,
        };
        let ratio = |to: f64, from: f64| if from == 0.0 { 1.0 } else { to / from };
        let (x, y) = match (units_per_mm, dc.map_mode) {
            (Some(units), _) => (self.per_mm.0 / units, -self.per_mm.1 / units),
            (None, MM_ISOTROPIC | MM_ANISOTROPIC) => {
                let x = ratio(dc.viewport_ext.0, dc.window_ext.0);
                let y = ratio(dc.viewport_ext.1, dc.window_ext.1);
                if dc.map_mode == MM_ISOTROPIC {
                    let least = x.abs().min(y.abs());
                    (least.copysign(x), least.copysign(y))
                } else {
                    (x, y)
                }
            }
            (None, _) => (1.0, 1.0),
        };
        affine(
            x,
            0.0,
            0.0,
            y,
            dc.viewport_org.0 - dc.window_org.0 * x,
            dc.viewport_org.1 - dc.window_org.1 * y,
        )
    }

    /// From logical units to the picture.
    pub fn map(&self) -> Transform {
        then(&then(&self.dc.world, &self.page()), &self.device)
    }

    pub fn save(&mut self) -> Result<(), MetafileError> {
        if self.saved.len() >= SAVE_DEPTH {
            return Err(MetafileError::TooLarge("saved states"));
        }
        self.saved.push(self.dc.clone());
        Ok(())
    }

    /// Brings back the state `level` saves ago when negative, or the one
    /// saved `level`th when positive.
    pub fn restore(&mut self, level: i32) {
        let depth = self.saved.len();
        let index = if level < 0 {
            depth.checked_sub(level.unsigned_abs() as usize)
        } else {
            (level as usize).checked_sub(1)
        };
        match index.filter(|&i| i < depth) {
            Some(index) => {
                self.saved.truncate(index + 1);
                if let Some(dc) = self.saved.pop() {
                    self.dc = dc;
                }
            }
            None => self.out.skip("a restore of a state never saved"),
        }
    }

    pub fn select(&mut self, object: &Object) -> Result<(), MetafileError> {
        match object {
            Object::Pen(pen) => self.dc.pen = pen.clone(),
            Object::Brush(brush) => self.dc.brush = brush.clone(),
            Object::Font(font) => self.dc.font = font.clone(),
            Object::Palette(palette) => self.dc.palette = Rc::clone(palette),
            // A region selected is the clip region ([MS-WMF] 2.3.4.10).
            Object::Region(boxes) => {
                let path = self.region(boxes);
                self.out.count(path.segments.len())?;
                self.dc.clip.replace(path);
            }
            Object::Other => {}
        }
        Ok(())
    }

    /// A `ColorRef` ([MS-WMF] 2.2.2.8), or a `PaletteIndex` of the selected
    /// palette.
    pub fn colour(&self, value: u32) -> Rgba {
        let [r, g, b, kind] = value.to_le_bytes();
        if kind == 1 {
            let [r, g, b] = self
                .dc
                .palette
                .get(usize::from(u16::from_le_bytes([r, g])))
                .copied()
                .unwrap_or_default();
            Rgba::opaque(r, g, b)
        } else {
            Rgba::opaque(r, g, b)
        }
    }
}
