// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The slide's controls, drawn over its shapes. A label, a command button or
//! a text box is drawn from what it stores, so that it reads as a macro left
//! it: a box and its words, set as a shape's text is, with the raised or
//! sunken edge Windows gives it. Any other control is the picture stored for
//! it.

use std::fmt::Write as _;
use std::sync::Arc;

use kernkraft_drawing::Frame;
use kernkraft_opc::XmlDoc;
use kernkraft_scene::{FillRule, Paint, Path, Rect, Rgba, Step};

use crate::controls::{self, control_colour, ControlAlign, ControlKind, Placed, SlideControl};
use crate::deck::Part;
use crate::shapes::{self, Shape};
use crate::xml::EMU_PER_POINT;
use crate::{Kind, Layer, Origin, PptxError, ShapeText};

use super::{Canvas, Source};

/// An edge's thickness in points: one pixel of a Windows screen.
const EDGE: f64 = 0.75;
/// The colours of a raised edge, from the outer to the inner, and of a sunken
/// one.
const LIGHT: [u8; 3] = [255, 255, 255];
const FAINT: [u8; 3] = [227, 227, 227];
const SHADE: [u8; 3] = [160, 160, 160];
const DARK: [u8; 3] = [105, 105, 105];
/// What stands between a text box's or a button's edge and its words.
const INSET: f64 = 1.5;

/// The typeface drawn for the Windows interface fonts, which have the metrics
/// of Arial.
fn typeface(name: &str) -> &str {
    match name {
        "MS Sans Serif" | "Microsoft Sans Serif" | "MS Shell Dlg" | "MS Shell Dlg 2" => "Arial",
        other => other,
    }
}

fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for letter in text.chars() {
        match letter {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' => out.push('\t'),
            // What XML cannot hold is left out.
            c if c < ' ' || c == '\u{fffe}' || c == '\u{ffff}' => {}
            c => out.push(c),
        }
    }
    out
}

fn hex([red, green, blue]: [u8; 3]) -> String {
    format!("{red:02X}{green:02X}{blue:02X}")
}

/// A slide holding one rectangle that looks as `control` does inside `frame`,
/// without its edge.
fn as_shape(control: &SlideControl, frame: Frame) -> String {
    let emu = |points: f64| (points * EMU_PER_POINT).round() as i64;
    let fill = if control.opaque {
        format!(
            "<a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill>",
            hex(control_colour(control.back_colour))
        )
    } else {
        "<a:noFill/>".to_owned()
    };
    let (inset, anchor) = match control.kind {
        ControlKind::Label => (0.0, "t"),
        ControlKind::CommandButton => (INSET, "ctr"),
        ControlKind::TextBox => (INSET, "t"),
    };
    let words = match control.kind {
        ControlKind::TextBox => &control.text,
        _ => &control.caption,
    };
    let align = match control.align {
        ControlAlign::Left => "l",
        ControlAlign::Right => "r",
        ControlAlign::Centre => "ctr",
    };
    let font = &control.font;
    let face = escaped(typeface(&font.name));
    let mut run = format!(
        "lang=\"en-US\" sz=\"{}\" b=\"{}\" i=\"{}\"{}",
        (font.size * 100.0).round().clamp(100.0, 400_000.0) as i64,
        u8::from(font.bold),
        u8::from(font.italic),
        if font.underline { " u=\"sng\"" } else { "" }
    );
    let _ = write!(
        run,
        "><a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill><a:latin typeface=\"{face}\"/>",
        hex(control_colour(control.fore_colour))
    );
    let paragraph: String = words
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .split('\n')
        .map(|line| {
            format!(
                "<a:p><a:pPr marL=\"0\" indent=\"0\" algn=\"{align}\">\
                 <a:lnSpc><a:spcPct val=\"100000\"/></a:lnSpc>\
                 <a:spcBef><a:spcPts val=\"0\"/></a:spcBef><a:buNone/></a:pPr>\
                 <a:r><a:rPr {run}</a:rPr><a:t>{}</a:t></a:r></a:p>",
                escaped(line)
            )
        })
        .collect();
    format!(
        "<p:sld xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
         xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"><p:cSld><p:spTree>\
         <p:sp><p:nvSpPr><p:cNvPr id=\"{}\" name=\"{}\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr>\
         <p:spPr><a:xfrm><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></a:xfrm>\
         <a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom>{fill}<a:ln><a:noFill/></a:ln></p:spPr>\
         <p:txBody><a:bodyPr wrap=\"{}\" lIns=\"{inset}\" tIns=\"{inset}\" rIns=\"{inset}\" \
         bIns=\"{inset}\" anchor=\"{anchor}\"><a:noAutofit/></a:bodyPr><a:lstStyle/>{paragraph}\
         </p:txBody></p:sp></p:spTree></p:cSld></p:sld>",
        control.shape,
        escaped(&control.name),
        emu(frame.rect.x),
        emu(frame.rect.y),
        emu(frame.rect.width),
        emu(frame.rect.height),
        if control.wraps { "square" } else { "none" },
        inset = emu(inset),
    )
}

/// A fill of the rectangle in `colour`.
fn strip(rect: Rect, [red, green, blue]: [u8; 3]) -> Step {
    let mut path = Path::new();
    path.move_to((rect.x, rect.y));
    path.line_to((rect.x + rect.width, rect.y));
    path.line_to((rect.x + rect.width, rect.y + rect.height));
    path.line_to((rect.x, rect.y + rect.height));
    path.close();
    Step::Fill {
        path,
        rule: FillRule::NonZero,
        paint: Paint::Solid(Rgba::opaque(red, green, blue)),
    }
}

/// The edges of `rect`: `first` along the top and the left, `second` along the
/// bottom and the right.
fn edges(rect: Rect, first: [u8; 3], second: [u8; 3]) -> [Step; 4] {
    let Rect {
        x,
        y,
        width,
        height,
    } = rect;
    let line = |x: f64, y: f64, width: f64, height: f64| Rect {
        x,
        y,
        width,
        height,
    };
    [
        strip(line(x, y, width, EDGE), first),
        strip(line(x, y, EDGE, height), first),
        strip(line(x, y + height - EDGE, width, EDGE), second),
        strip(line(x + width - EDGE, y, EDGE, height), second),
    ]
}

/// The raised edge of a button or the sunken one of a text box.
fn bevel(kind: ControlKind, rect: Rect) -> Vec<Step> {
    match kind {
        ControlKind::Label => Vec::new(),
        ControlKind::CommandButton => {
            let inner = Rect {
                x: rect.x + EDGE,
                y: rect.y + EDGE,
                width: rect.width - 2.0 * EDGE,
                height: rect.height - 2.0 * EDGE,
            };
            let mut steps = edges(rect, LIGHT, DARK).to_vec();
            steps.extend(edges(inner, LIGHT, SHADE));
            steps
        }
        ControlKind::TextBox => edges(rect, SHADE, FAINT).to_vec(),
    }
}

impl Canvas<'_> {
    fn control_source(&self) -> controls::Source<'_> {
        controls::Source {
            package: self.package,
            edited: self.edited,
            limits: self.limits,
        }
    }

    /// The slide's controls that are read, each with its place.
    pub fn slide_controls(&self, slide: &Part) -> Result<Vec<SlideControl>, PptxError> {
        let source = Source {
            part: slide,
            origin: Origin::Slide,
        };
        let mut found = Vec::new();
        for placed in self.control_source().controls(slide) {
            if let Some(mut control) = placed.control {
                control.bounds = self.bounds(source, &placed.picture, &[])?;
                found.push(control);
            }
        }
        Ok(found)
    }

    /// Adds a layer for each control of the slide.
    pub(super) fn controls(
        &self,
        slide: &Part,
        layers: &mut Vec<Layer>,
        texts: &mut Vec<ShapeText>,
    ) -> Result<(), PptxError> {
        let source = Source {
            part: slide,
            origin: Origin::Slide,
        };
        for placed in self.control_source().controls(slide) {
            if placed.picture.hidden {
                continue;
            }
            match self.control(source, &placed, texts) {
                Ok(Some(layer)) => layers.push(layer),
                Ok(None) => {}
                Err(error) => self.report(format!("{}: {error}", placed.name)),
            }
        }
        Ok(())
    }

    fn control(
        &self,
        source: Source<'_>,
        placed: &Placed,
        texts: &mut Vec<ShapeText>,
    ) -> Result<Option<Layer>, PptxError> {
        let drawn = placed.control.as_ref().filter(|c| !c.pictured);
        let (Some(control), Some(frame)) = (drawn, self.frame_of(source, &placed.picture)?) else {
            // What is not drawn from its properties shows as the file has it.
            let mut layer = self.object(source, &placed.picture, texts)?;
            if let Some(layer) = &mut layer {
                layer.kind = Kind::Control;
            }
            return Ok(layer);
        };
        let xml = as_shape(control, frame);
        let part = Part {
            name: source.part.name.clone(),
            doc: XmlDoc::parse(Arc::from(xml.into_bytes()), self.limits)?,
            rels: Vec::new(),
        };
        let shape: Shape = shapes::tree(&part.doc)
            .and_then(|tree| shapes::children(&part.doc, tree).into_iter().next())
            .ok_or(PptxError::BadPosition)?;
        let own = Source {
            part: &part,
            origin: Origin::Slide,
        };
        let Some(mut layer) = self.object(own, &shape, &mut Vec::new())? else {
            return Ok(None);
        };
        let mut steps = layer.scene.steps.clone();
        steps.extend(bevel(control.kind, frame.rect));
        layer.scene = kernkraft_scene::Layer::new(layer.scene.id, steps)?;
        layer.kind = Kind::Control;
        layer.name = placed.name.clone();
        layer.alt = placed.picture.alt.clone();
        Ok(Some(layer))
    }
}
