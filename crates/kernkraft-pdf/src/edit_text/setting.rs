// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! From the new text of a block to the spans that show it: the text is
//! broken into lines ([`super::typeset`]), and each line is set either in the
//! page's own font, a code for each character ([`super::arrange`]), or in an
//! embedded face, shaped ([`super::shaping`]).
//!
//! A shaped glyph is placed where the shaper says, whatever the order it is
//! written in: a number of a `TJ` array makes up the difference between
//! where the last glyph left the pen and where the next one stands
//! (ISO 32000-1, 9.4.3 and 9.4.4). Where the glyphs of a group do not say
//! its characters one for one, the group is inside a marked-content sequence
//! whose `ActualText` does (14.9.4).

use kernkraft_typeset::line_break;
use kernkraft_typeset::mirror::mirror_of;
use kernkraft_typeset::shape::ShapedGlyph;
use unicode_bidi::BidiInfo;

use super::arrange;
use super::face::{Embedded, Face, Reused};
use super::insert::{Span, Step};
use super::shaping::{Cluster, Setter};
use super::typeset;
use crate::content::TextState;
use crate::font::FontEmbedder;
use crate::PdfError;

/// A number of a `TJ` array smaller than this moves nothing that a reader
/// sees, and is the rounding of the sums that gave it.
const ADJUST_EPSILON: f64 = 1e-6;

/// The block the text is set in.
pub(super) struct Block<'a> {
    pub text: &'a str,
    /// The width the lines are broken to, and where a right-to-left
    /// paragraph ends, in text space units.
    pub width: f64,
    pub right: f64,
    /// The font size.
    pub size: f64,
    /// The spacing and scaling the text takes.
    pub state: &'a TextState,
}

impl Block<'_> {
    /// Where a line `width` wide starts: a right-to-left paragraph ends at
    /// the block's right edge, a left-to-right one starts at its first
    /// glyph.
    fn line_left(&self, width: f64, right_to_left: bool) -> f64 {
        if right_to_left {
            self.right - width
        } else {
            0.0
        }
    }
}

/// The spans of each line of `block`'s text, set in `face`.
pub(super) fn lay(face: &mut Face, block: &Block<'_>) -> Result<Vec<Vec<Span>>, PdfError> {
    match face {
        Face::Reused(reused) => reused_lines(reused, block),
        Face::Embedded(embedded) => shaped_lines(embedded, block),
    }
}

fn reused_lines(reused: &mut Reused, block: &Block<'_>) -> Result<Vec<Vec<Span>>, PdfError> {
    let (tc, tw, th) = (
        block.state.char_spacing,
        block.state.word_spacing,
        block.state.horizontal_scaling,
    );
    reused.keep_codes(&line_break::without_soft_hyphens(block.text));
    let reused = &*reused;
    let advance = |at: usize, c: char| -> Result<f64, PdfError> {
        let word = if reused.takes_word_spacing(at, c) {
            tw
        } else {
            0.0
        };
        Ok((reused.width(at, c)? * block.size / 1000.0 + tc + word) * th)
    };
    let measure = |at: usize, line: &str| {
        line.char_indices()
            .map(|(offset, c)| advance(at + offset, c))
            .sum::<Result<f64, _>>()
    };
    let set = typeset::lines(block.text, block.width, &measure)?;
    arrange::arrange(&set, &advance)?
        .into_iter()
        .map(|line| {
            let left = block.line_left(line.width, line.right_to_left);
            line.pieces
                .into_iter()
                .map(|piece| {
                    Ok(Span {
                        left: left + piece.left,
                        steps: if piece.text.is_empty() {
                            Vec::new()
                        } else {
                            vec![Step::Codes(reused.encode(piece.at, &piece.text)?)]
                        },
                        joined: false,
                        actual: piece.actual,
                    })
                })
                .collect()
        })
        .collect()
}

fn shaped_lines(embedded: &mut Embedded, block: &Block<'_>) -> Result<Vec<Vec<Span>>, PdfError> {
    let Embedded {
        embedder, shaper, ..
    } = embedded;
    let setter = Setter {
        shaper,
        size: block.size,
        spacing: block.state.char_spacing,
        scaling: block.state.horizontal_scaling,
    };
    let set = typeset::lines(block.text, block.width, &|_, line| setter.width(line))?;
    let info = BidiInfo::new(&set.text, None);
    // The distance one thousandth of the font size is along the line: what a
    // number of a `TJ` array counts in.
    let unit = block.size / 1000.0 * setter.scaling;
    let mut lines = Vec::with_capacity(set.lines.len());
    for line in &set.lines {
        let laid = setter.line(&info, &set.text, line.range.clone())?;
        let line_left = block.line_left(laid.width, laid.right_to_left);
        let mut spans: Vec<Span> = Vec::new();
        // Where the viewer's pen stands after the last span, from the left
        // edge of the line.
        let mut pen = 0.0;
        let planned = plan(embedder, &laid.clusters)?;
        for (cluster, planned) in laid.clusters.iter().zip(planned) {
            let written = write_cluster(embedder, cluster, planned)?;
            let start = written.glyphs.first().map_or(0.0, |glyph| glyph.left);
            // A group with an `ActualText` is a span of its own; the others
            // go on in the span before while it can take them.
            let goes_on = written.actual.is_none()
                && unit != 0.0
                && spans
                    .last()
                    .is_some_and(|span| span.actual.is_none() && span.joined == cluster.cursive);
            if !goes_on {
                pen = start;
                spans.push(Span {
                    left: line_left + start,
                    steps: Vec::new(),
                    joined: cluster.cursive,
                    actual: written.actual,
                });
            }
            let Some(span) = spans.last_mut() else {
                continue;
            };
            let spacing = if cluster.cursive { 0.0 } else { setter.spacing };
            let mut raised = 0.0;
            for glyph in written.glyphs {
                let rise = glyph.y_offset * block.size / 1000.0;
                if rise != raised {
                    raised = rise;
                    span.steps.push(Step::Rise(raised));
                }
                let adjust = if unit == 0.0 {
                    0.0
                } else {
                    (pen - glyph.left) / unit
                };
                if adjust.abs() > ADJUST_EPSILON {
                    span.steps.push(Step::Adjust(adjust));
                }
                push_code(&mut span.steps, glyph.code);
                pen = glyph.left + (glyph.width * block.size / 1000.0 + spacing) * setter.scaling;
            }
            if raised != 0.0 {
                span.steps.push(Step::Rise(0.0));
            }
        }
        lines.push(spans);
    }
    Ok(lines)
}

/// Adds `code` to the string the last step shows, or starts one.
fn push_code(steps: &mut Vec<Step>, code: [u8; 2]) {
    match steps.last_mut() {
        Some(Step::Codes(codes)) => codes.extend_from_slice(&code),
        _ => steps.push(Step::Codes(code.to_vec())),
    }
}

/// A glyph as it is written.
struct Written {
    code: [u8; 2],
    /// Its origin from the left edge of the line, in text space units.
    left: f64,
    /// Its height above the baseline, in thousandths of the font size.
    y_offset: f64,
    /// Its width in the font's `W` array.
    width: f64,
}

struct WrittenCluster {
    glyphs: Vec<Written>,
    actual: Option<String>,
}

/// A glyph of a group, with what the font says of it.
struct Planned {
    glyph: ShapedGlyph,
    left: f64,
    /// What the glyph stands for in the ToUnicode CMap, when it says.
    stands_for: Option<String>,
    width: f64,
}

/// The glyphs of each of `clusters` in the order they are written.
///
/// A glyph the `cmap` gives one of the group's characters is that character
/// in the ToUnicode CMap; a group of one glyph (a joined form, a ligature)
/// is all of its characters. In a group of several, a glyph that stands on
/// the baseline and moves the pen is written first: a reader takes the
/// group's text, and its line, from the first.
fn plan(embedder: &FontEmbedder, clusters: &[Cluster]) -> Result<Vec<Vec<Planned>>, PdfError> {
    let font = embedder.inspector()?;
    clusters
        .iter()
        .map(|cluster| {
            let lone = cluster.glyphs.len() == 1;
            let mut glyphs = cluster.glyphs.clone();
            glyphs.sort_by_key(|(glyph, _)| (glyph.y_offset != 0.0, glyph.advance == 0.0));
            glyphs
                .into_iter()
                .map(|(glyph, left)| {
                    if glyph.glyph.0 == 0 {
                        let character = cluster.text.chars().next().unwrap_or(' ');
                        return Err(PdfError::NoGlyphForCharacter { character });
                    }
                    let nominal = cluster.text.chars().find_map(|c| {
                        let mirrored = cluster
                            .right_to_left
                            .then(|| mirror_of(c))
                            .flatten()
                            .map(|mirror| mirror.image);
                        [Some(c), mirrored]
                            .into_iter()
                            .flatten()
                            .find(|&c| font.nominal_glyph(c) == Some(glyph.glyph))
                    });
                    Ok(Planned {
                        glyph,
                        left,
                        stands_for: nominal
                            .map(String::from)
                            .or_else(|| lone.then(|| cluster.text.clone())),
                        width: font.written_width(glyph.glyph),
                    })
                })
                .collect()
        })
        .collect()
}

/// Keeps the glyphs of `cluster` in the subset and gives their codes, and the
/// `ActualText` the group needs: none for a group of one glyph whose
/// ToUnicode entry says its characters.
fn write_cluster(
    embedder: &mut FontEmbedder,
    cluster: &Cluster,
    planned: Vec<Planned>,
) -> Result<WrittenCluster, PdfError> {
    let lone = planned.len() == 1;
    let mut glyphs = Vec::with_capacity(planned.len());
    let mut first = None;
    for planned in planned {
        let cid = embedder.add_glyph(planned.glyph.glyph, planned.stands_for.as_deref())?;
        first.get_or_insert(cid);
        glyphs.push(Written {
            code: cid.to_be_bytes(),
            left: planned.left,
            y_offset: planned.glyph.y_offset,
            width: planned.width,
        });
    }
    let said = lone && first.and_then(|cid| embedder.text_of(cid)) == Some(cluster.text.as_str());
    Ok(WrittenCluster {
        glyphs,
        actual: (!said).then(|| cluster.text.clone()),
    })
}
