// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The bytes that show the new text, and the objects they need: ISO
//! 32000-1:2008, 8.4.2 (`q` and `Q`), 8.6 (colour operators), 9.3
//! (text state operators), 9.4.2 (`Tm`) and 7.8.3 (resource dictionaries).
//!
//! The new text goes right after the `ET` of the block's last text object,
//! in a `q ... Q` of its own with its own text object and every parameter
//! it uses set, so that nothing it sets reaches the objects after it and
//! nothing the stream had set before is assumed.

use crate::build::{number, ContentBuilder};
use crate::colour::Rgb;
use crate::content::{ColorSpace, GraphicsState, Matrix, Paint, RenderMode};
use crate::doc::encode_text_string;
use crate::pages::rewrite::{direct, name_object, reference_object, Rewriter};
use crate::syntax::{Dictionary, Name, Object, ObjectId, PdfString, Value};
use crate::PdfError;

/// The number a `Tr` operator takes for a render mode (Table 106).
fn render_code(mode: RenderMode) -> i64 {
    match mode {
        RenderMode::Fill => 0,
        RenderMode::Stroke => 1,
        RenderMode::FillStroke => 2,
        RenderMode::Invisible => 3,
        RenderMode::FillClip => 4,
        RenderMode::StrokeClip => 5,
        RenderMode::FillStrokeClip => 6,
        RenderMode::Clip => 7,
    }
}

fn numbers(values: &[f64]) -> Result<Vec<Object>, PdfError> {
    values.iter().map(|&value| number(value)).collect()
}

/// The operators that make `paint` the stroking (`stroke`) or non-stroking
/// colour (8.6.8, Table 74).
fn set_paint(out: &mut ContentBuilder, paint: &Paint, stroke: bool) -> Result<(), PdfError> {
    let pick = |lower: &'static str, upper: &'static str| if stroke { upper } else { lower };
    match (&paint.space, &paint.pattern) {
        (ColorSpace::DeviceGray, None) => {
            out.operator(&numbers(&paint.components)?, pick("g", "G"))?;
        }
        (ColorSpace::DeviceRGB, None) => {
            out.operator(&numbers(&paint.components)?, pick("rg", "RG"))?;
        }
        (ColorSpace::DeviceCMYK, None) => {
            out.operator(&numbers(&paint.components)?, pick("k", "K"))?;
        }
        (ColorSpace::Resource { name, .. }, None) => {
            out.operator(&[name_object(name.as_bytes())], pick("cs", "CS"))?;
            out.operator(&numbers(&paint.components)?, pick("scn", "SCN"))?;
        }
        (space, Some((pattern, _))) => {
            match space {
                ColorSpace::Resource { name, .. } => {
                    out.operator(&[name_object(name.as_bytes())], pick("cs", "CS"))?;
                }
                _ => {
                    out.operator(&[name_object(b"Pattern")], pick("cs", "CS"))?;
                }
            }
            let mut operands = numbers(&paint.components)?;
            operands.push(name_object(pattern.as_bytes()));
            out.operator(&operands, pick("scn", "SCN"))?;
        }
        (ColorSpace::Pattern, None) => {
            return Err(PdfError::Invalid(
                "the text to edit has a pattern colour with no pattern".to_owned(),
            ));
        }
    }
    Ok(())
}

/// What the new text is set with.
pub(super) struct Setting<'a> {
    /// The resource name of the font.
    pub font: &'a Name,
    pub size: f64,
    /// The state of the block's first glyph: spacing, scaling, rise,
    /// render mode and colours.
    pub state: &'a GraphicsState,
    /// A colour that replaces the fill colour (and the stroke colour when
    /// the render mode strokes).
    pub colour: Option<Rgb>,
    /// The text matrix of the first line, then the move from one line to
    /// the next in text space.
    pub first: Matrix,
    pub pitch: f64,
    /// A matrix to concatenate to the CTM first, when the CTM where the
    /// text goes is not the one the block was shown under.
    pub cm: Option<Matrix>,
}

/// One step of the showing of a span.
#[derive(Debug, PartialEq)]
pub(super) enum Step {
    /// Codes of the font, shown one after the other (`Tj`, or a string of a
    /// `TJ` array).
    Codes(Vec<u8>),
    /// A number of a `TJ` array, in thousandths of the font size: the next
    /// glyph moves back by it (9.4.3, Table 109).
    Adjust(f64),
    /// The rise of the glyphs that follow above the line's own, in text
    /// space units (`Ts`).
    Rise(f64),
}

/// What is shown from one place on a line.
pub(super) struct Span {
    /// The distance from the first glyph's origin along the line, in text
    /// space units.
    pub left: f64,
    pub steps: Vec<Step>,
    /// Whether character spacing is left out: the letters are joined.
    pub joined: bool,
    /// The text the glyphs stand for when it is not what they show, as the
    /// `ActualText` of a marked-content sequence around them.
    pub actual: Option<String>,
}

/// The property list `<< /ActualText text >>` (14.9.4).
fn actual_text(text: &str) -> Object {
    let mut properties = Dictionary::new();
    properties.insert(
        Name::new(&b"ActualText"[..]),
        Object::new(Value::String(PdfString::new(encode_text_string(text)))),
    );
    direct(Value::Dictionary(properties))
}

/// The `q ... Q` that shows `lines`, each the spans of one line.
pub(super) fn show(setting: &Setting<'_>, lines: &[Vec<Span>]) -> Result<Vec<u8>, PdfError> {
    let text = &setting.state.text;
    let mut out = ContentBuilder::new();
    out.save_state()?;
    if let Some(cm) = setting.cm {
        out.transform(cm.to_array())?;
    }
    let fill = |out: &mut ContentBuilder| match setting.colour {
        Some(colour) => out.fill_rgb(colour.r, colour.g, colour.b).map(|_| ()),
        None => set_paint(out, &setting.state.fill, false),
    };
    let stroke = |out: &mut ContentBuilder| match setting.colour {
        Some(colour) => out.stroke_rgb(colour.r, colour.g, colour.b).map(|_| ()),
        None => set_paint(out, &setting.state.stroke, true),
    };
    fill(&mut out)?;
    if text.render_mode.strokes() {
        stroke(&mut out)?;
    }
    out.begin_text()?;
    out.font(setting.font.as_bytes(), setting.size)?;
    out.operator(&numbers(&[text.char_spacing])?, "Tc")?;
    out.operator(&numbers(&[text.word_spacing])?, "Tw")?;
    out.operator(&numbers(&[text.horizontal_scaling * 100.0])?, "Tz")?;
    out.operator(
        &[direct(Value::Integer(render_code(text.render_mode)))],
        "Tr",
    )?;
    out.operator(&numbers(&[text.rise])?, "Ts")?;
    let (mut spaced, mut rise) = (true, 0.0);
    for (index, spans) in lines.iter().enumerate() {
        for span in spans.iter().filter(|span| !span.steps.is_empty()) {
            let at =
                Matrix::translation(span.left, -setting.pitch * index as f64).then(setting.first);
            if spaced == span.joined {
                spaced = !span.joined;
                let spacing = if spaced { text.char_spacing } else { 0.0 };
                out.operator(&numbers(&[spacing])?, "Tc")?;
            }
            if let Some(typed) = &span.actual {
                out.operator(&[name_object(b"Span"), actual_text(typed)], "BDC")?;
            }
            out.operator(&numbers(&at.to_array())?, "Tm")?;
            // The strings and numbers gathered for one showing operator.
            let mut shown: Vec<Object> = Vec::new();
            for step in &span.steps {
                match step {
                    Step::Codes(codes) => {
                        shown.push(direct(Value::String(PdfString::new(codes.as_slice()))));
                    }
                    Step::Adjust(amount) => shown.push(number(*amount)?),
                    Step::Rise(to) => {
                        flush(&mut out, &mut shown)?;
                        if *to != rise {
                            rise = *to;
                            out.operator(&numbers(&[text.rise + rise])?, "Ts")?;
                        }
                    }
                }
            }
            flush(&mut out, &mut shown)?;
            if span.actual.is_some() {
                out.operator(&[], "EMC")?;
            }
            if rise != 0.0 {
                rise = 0.0;
                out.operator(&numbers(&[text.rise])?, "Ts")?;
            }
        }
    }
    out.end_text()?;
    out.restore_state()?;
    Ok(out.finish())
}

/// Writes the strings and numbers gathered as one showing operator: `Tj`
/// for one string alone, else `TJ`.
fn flush(out: &mut ContentBuilder, shown: &mut Vec<Object>) -> Result<(), PdfError> {
    let items = std::mem::take(shown);
    match items.as_slice() {
        [] => {}
        [only] if matches!(only.value(), Value::String(_)) => {
            out.operator(&items, "Tj")?;
        }
        _ => {
            out.operator(&[direct(Value::Array(items))], "TJ")?;
        }
    }
    Ok(())
}

/// `resources` with `object` added to its `category` (`Font`, `XObject`)
/// under a name no entry of the category has: `prefix` and the least
/// number that is free. The dictionary the page or form has is not changed;
/// what is given back is a copy of its entries with the one more, for the
/// page or form to hold as its own. Gives the copy and the name.
pub(super) fn with_resource(
    rewriter: &Rewriter<'_>,
    resources: &Dictionary,
    category: &[u8],
    prefix: &str,
    object: ObjectId,
) -> Result<(Dictionary, Name), PdfError> {
    let mut entries = match resources.get(category).map(Object::value) {
        Some(Value::Dictionary(entries)) => entries.clone(),
        Some(Value::Reference(id)) => rewriter.read_dictionary(*id)?.unwrap_or_default(),
        _ => Dictionary::new(),
    };
    let mut number = 1u32;
    let name = loop {
        let candidate = Name::new(format!("{prefix}{number}").into_bytes());
        if entries.get(candidate.as_bytes()).is_none() {
            break candidate;
        }
        number += 1;
    };
    entries.insert(name.clone(), reference_object(object));
    let mut copy = resources.clone();
    copy.insert(Name::new(category), direct(Value::Dictionary(entries)));
    Ok((copy, name))
}
