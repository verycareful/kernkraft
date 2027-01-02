// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Equations in a paragraph (`a14:m`): each is laid out as it is read, and
//! stands in the line as one box its run holds.

use std::sync::Arc;

use kernkraft_math::{layout, read, Justification, MathBox, MathPara, TextStyle};
use kernkraft_opc::NodeId;
use kernkraft_typeset::paragraph::{Align, Caps, FontSpec, Inline, InlinePart, Run, OBJECT};

use crate::fill::Fill;
use crate::line::Line;
use crate::text::read::{Chain, Reader, RunChain};
use crate::text::Look;
use crate::DrawingError;

/// The colour of one of an equation's run properties.
#[derive(Debug, Clone, PartialEq)]
pub struct EquationLook {
    pub fill: Fill,
    pub line: Option<Line>,
}

/// An equation as it is drawn.
#[derive(Debug, Clone, PartialEq)]
pub struct SetEquation {
    /// The stretches a line holds whole, as the run's box lists them.
    pub parts: Vec<MathBox>,
    /// The looks the parts' glyphs and rules name.
    pub looks: Vec<EquationLook>,
    /// Where an equation on lines of its own stands; `None` for one in the
    /// text.
    pub display: Option<Justification>,
}

/// The alignment of a paragraph that holds only equations on lines of their
/// own: theirs, over the paragraph's.
pub(super) fn alone(runs: &[Run], looks: &[Look]) -> Option<Align> {
    let mut found = None;
    for (run, look) in runs.iter().zip(looks) {
        match &look.equation {
            Some(equation) => found = Some(equation.display?),
            None if run.text.trim().is_empty() => {}
            None => return None,
        }
    }
    found.map(|justification| match justification {
        Justification::Left => Align::Left,
        Justification::Right => Align::Right,
        Justification::Center | Justification::CenterGroup => Align::Center,
    })
}

impl<'a> Reader<'a, '_> {
    /// Adds the run that stands for the equation of the `a14:m` element
    /// `node`.
    pub(super) fn equation(
        &self,
        node: NodeId,
        paragraph: &Chain<'a>,
        runs: &mut Vec<Run>,
        looks: &mut Vec<Look>,
        problems: &mut Vec<String>,
    ) -> Result<(), DrawingError> {
        let doc = self.source.doc;
        let para = read(doc, node);
        problems.extend(para.problems.iter().cloned());
        // Properties a structure leaves out are those of the equation's
        // first run that has some.
        let first = para.properties.iter().flatten().next().copied();
        let mut styles = Vec::new();
        let mut kept = Vec::new();
        let mut any = None;
        let mut properties = para.properties.clone();
        if properties.is_empty() {
            properties.push(None);
        }
        for own in properties {
            let chain = RunChain::of(own.or(first).map(|n| (doc, n)), paragraph);
            let size = self.size(&chain)?;
            let bold = self.boolean(&chain, "b")?;
            let italic = self.boolean(&chain, "i")?;
            let language = self.language(&chain)?;
            let baseline = self.baseline(&chain)?;
            let family = self.latin(&chain, language.as_deref())?;
            styles.push(TextStyle {
                size,
                family,
                bold,
                italic,
                language,
                baseline,
            });
            let look = self.look(&chain, node, None, None)?;
            kept.push(EquationLook {
                fill: look.fill.clone(),
                line: look.line.clone(),
            });
            any.get_or_insert(look);
        }
        let (parts, boxes) = self.parts(&para, &styles)?;
        let size = styles.first().map_or(0.0, |s| s.size);
        // A plain line beside the equation is as tall as one of the text's
        // own font.
        let strut = RunChain::of(None, paragraph);
        runs.push(Run {
            text: OBJECT.to_string(),
            font: FontSpec {
                family: self.latin(&strut, None)?,
                bold: false,
                italic: false,
            },
            size,
            spacing: 0.0,
            baseline: 0.0,
            caps: Caps::None,
            language: None,
            kern: false,
            inline: Some(Inline { size, parts }),
        });
        let mut look = match any {
            Some(look) => look,
            None => self.look(&strut, node, None, None)?,
        };
        look.equation = Some(Arc::new(SetEquation {
            parts: boxes,
            looks: kept,
            display: para.display.then_some(para.justification),
        }));
        looks.push(look);
        Ok(())
    }

    fn parts(
        &self,
        para: &MathPara,
        styles: &[TextStyle],
    ) -> Result<(Vec<InlinePart>, Vec<MathBox>), DrawingError> {
        let mut parts: Vec<InlinePart> = Vec::new();
        let mut boxes = Vec::new();
        // Where each equation's last part is, and how wide the whole of it.
        let mut ends = Vec::new();
        for equation in &para.equations {
            let chunks = layout(equation, para.display, styles, self.context.fonts)?;
            let count = chunks.len();
            let mut width = 0.0;
            for (index, chunk) in chunks.into_iter().enumerate() {
                width += chunk.boxed.width;
                parts.push(InlinePart {
                    width: chunk.boxed.width,
                    ascent: chunk.boxed.ascent,
                    descent: chunk.boxed.descent,
                    new_line: chunk.forced || (index == 0 && para.display),
                    ends_line: para.display && index + 1 == count,
                });
                boxes.push(chunk.boxed);
            }
            if count > 0 {
                ends.push((parts.len() - 1, width));
            }
        }
        if para.display && para.justification == Justification::CenterGroup {
            // The equations of a group are centered as one, their left edges
            // in line.
            let widest = ends.iter().map(|&(_, w)| w).fold(0.0, f64::max);
            for (last, width) in ends {
                parts[last].width += widest - width;
            }
        }
        if parts.is_empty() {
            // An empty equation still has its place in the text.
            parts.push(InlinePart::default());
            boxes.push(MathBox::default());
        }
        Ok((parts, boxes))
    }
}
