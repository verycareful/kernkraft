// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The font new text is set in: ISO 32000-1:2008, 9.6 (simple fonts),
//! 9.7 (composite fonts), 9.3.3 (word spacing applies to the single-byte
//! code 32 only), 9.8 (Table 122: `Ascent`, `Descent`, `Leading`) and
//! 9.9 (embedded font programs).
//!
//! The font the block was set in is used again when the text needs no
//! shaping and it can show every character of it: a simple font whose encoding gives each
//! character a code and, when the font program is embedded, whose program
//! has marks for that code (a subset has only the glyphs the page used).
//! Otherwise a face of the application's font list is embedded: the face the
//! block's font was made from; else one of the families of the block's kind,
//! then the other text families; else any face. Each must have every
//! character of the new text, and, for a script whose letters are joined or
//! whose syllables are formed by the font, glyph substitutions for it: a
//! face without them would show the text wrong. A family the caller names is
//! the one exception: only its faces are looked at, and when none can show
//! the text it is refused. Chinese, Japanese and Korean text whose language
//! is known takes, of the faces that can show it, one made for that language
//! when there is one.

use super::kept::{self, Original};
use std::collections::HashMap;

use kernkraft_font::{FaceInfo, FontList, Query};
use kernkraft_typeset::cjk::Cjk;
use kernkraft_typeset::script::{self as shaping_rules, JOIN_CONTROLS};
use kernkraft_typeset::shape::Shaper;
use read_fonts::{FontRef, TableProvider};
use unicode_script::Script;

use crate::content::glyph_of;
use crate::diagnostic::Diagnostics;
use crate::doc::Document;
use crate::edit_text::collect::ShowOp;
use crate::font::{FontEmbedder, FontKind};
use crate::render::glyphs::{Glyphs, Presence, TEXT_FAMILIES};
use crate::syntax::Name;
use crate::text::collect::{FALLBACK_ASCENT, FALLBACK_DESCENT};
use crate::PdfError;

/// The usual weight of a bold face and of a regular one (CSS Fonts 4,
/// 5.2: 700 and 400).
pub(super) const WEIGHT_BOLD: u16 = 700;
pub(super) const WEIGHT_REGULAR: u16 = 400;

/// A font the page already has.
pub(super) struct Reused {
    /// The name the page's `Font` resources give it.
    pub name: Name,
    codes: HashMap<char, (u8, f64)>,
    /// The block's characters, when it shows one of them by several codes.
    originals: Vec<Original>,
    /// The widths of the codes the block shows.
    widths: HashMap<u8, f64>,
    /// By byte offset in the text being set, what shows a character the
    /// block keeps: the character drawn, its code and width.
    kept: HashMap<usize, (char, u8, f64)>,
    /// `Ascent` of Table 122, in thousandths of an em.
    ascent: f64,
    /// `Ascent`, `Descent` and `Leading` of Table 122, in thousandths of
    /// an em.
    line: f64,
}

/// A face of the font list, to be embedded. Its text is shaped.
pub(super) struct Embedded {
    pub embedder: FontEmbedder,
    pub shaper: Shaper,
    pub family: String,
}

pub(super) enum Face {
    Reused(Reused),
    Embedded(Embedded),
}

impl Reused {
    /// Gives each character of `text` that the block keeps the code that
    /// showed it.
    pub(super) fn keep_codes(&mut self, text: &str) {
        if self.originals.is_empty() {
            return;
        }
        let old: Vec<char> = self.originals.iter().map(|o| o.typed).collect();
        let (offsets, new): (Vec<usize>, Vec<char>) = text.char_indices().unzip();
        for (at, from) in offsets.into_iter().zip(kept::matches(&old, &new)) {
            let Some(code) = from.and_then(|from| self.originals[from].code) else {
                continue;
            };
            if let Some(&width) = self.widths.get(&code.code) {
                self.kept.insert(at, (code.drawn, code.code, width));
            }
        }
    }

    /// The code and width that show `c`, drawn for the character at byte
    /// `at` of the text being set.
    fn glyph(&self, at: usize, c: char) -> Result<(u8, f64), PdfError> {
        self.kept
            .get(&at)
            .filter(|(drawn, ..)| *drawn == c)
            .map(|&(_, code, width)| (code, width))
            .or_else(|| self.codes.get(&c).copied())
            .ok_or(PdfError::NoGlyphForCharacter { character: c })
    }

    /// The width of `c` in thousandths of a text space unit.
    pub(super) fn width(&self, at: usize, c: char) -> Result<f64, PdfError> {
        self.glyph(at, c).map(|(_, width)| width)
    }

    /// Whether word spacing moves the glyph of `c` (9.3.3: the single-byte
    /// code 32 only).
    pub(super) fn takes_word_spacing(&self, at: usize, c: char) -> bool {
        self.glyph(at, c).is_ok_and(|(code, _)| code == 32)
    }

    /// The codes of `text`, which starts at byte `at` of the text being set.
    pub(super) fn encode(&self, at: usize, text: &str) -> Result<Vec<u8>, PdfError> {
        text.char_indices()
            .map(|(offset, c)| self.glyph(at + offset, c).map(|(code, _)| code))
            .collect()
    }
}

impl Face {
    /// How far the font reaches above the baseline, in thousandths of an
    /// em.
    pub(super) fn ascent(&self) -> Result<f64, PdfError> {
        match self {
            Face::Reused(reused) => Ok(reused.ascent),
            Face::Embedded(embedded) => embedded.embedder.ascent(),
        }
    }

    /// The distance between lines of this font, in thousandths of an em.
    pub(super) fn line_height(&self) -> Result<f64, PdfError> {
        match self {
            Face::Reused(reused) => Ok(reused.line),
            Face::Embedded(embedded) => embedded.embedder.line_height(),
        }
    }
}

/// The font of `show` again, when it can show every character of `text`.
pub(super) fn reuse(
    doc: &Document,
    show: &ShowOp,
    text: &str,
    originals: &[Original],
    diagnostics: &mut Diagnostics,
) -> Result<Option<Reused>, PdfError> {
    let font = &show.run.font;
    if !matches!(
        font.kind(),
        FontKind::Type1 | FontKind::MMType1 | FontKind::TrueType
    ) {
        return Ok(None);
    }
    let embedded = font.embedded_program(doc).ok().flatten().is_some();
    let mut codes: HashMap<char, (u8, f64)> = HashMap::new();
    for code in 0..=u8::MAX {
        let bytes = [code];
        let Some(ch) = font.chars(&bytes).next() else {
            continue;
        };
        let Some(unicode) = ch.unicode.as_deref() else {
            continue;
        };
        // A code the font states no width for takes `MissingWidth`, often 0:
        // text set with it would overlap its neighbours.
        if !font.has_width(code) {
            continue;
        }
        let mut chars = unicode.chars();
        if let (Some(c), None) = (chars.next(), chars.next()) {
            codes.entry(c).or_insert((code, ch.width));
        }
    }
    // A character the block shows is set with the block's code for it: the
    // font's first where the block has that one, else the block's first.
    let mut shown: HashMap<char, Vec<u8>> = HashMap::new();
    let mut widths = HashMap::new();
    for code in originals.iter().filter_map(|original| original.code) {
        if !font.has_width(code.code) {
            continue;
        }
        let bytes = [code.code];
        let Some(ch) = font.chars(&bytes).next() else {
            continue;
        };
        widths.insert(code.code, ch.width);
        let used = shown.entry(code.drawn).or_default();
        if !used.contains(&code.code) {
            used.push(code.code);
        }
    }
    for (&c, used) in &shown {
        let first = codes.get(&c).is_some_and(|(code, _)| used.contains(code));
        if !first {
            if let Some(&width) = widths.get(&used[0]) {
                codes.insert(c, (used[0], width));
            }
        }
    }
    let originals = if shown.values().any(|used| used.len() > 1) {
        originals.to_vec()
    } else {
        Vec::new()
    };
    let mut glyphs = Glyphs::new(doc, None);
    for c in text.chars() {
        let Some(&(code, _)) = codes.get(&c) else {
            return Ok(None);
        };
        if embedded {
            let bytes = [code];
            let Some(ch) = font.chars(&bytes).next() else {
                return Ok(None);
            };
            let glyph = glyph_of(&ch, 0);
            match glyphs.presence(&show.run, &glyph, diagnostics) {
                Presence::Marks => {}
                Presence::Blank if c.is_whitespace() => {}
                Presence::Blank | Presence::Missing => return Ok(None),
            }
        }
    }
    let descriptor = font.descriptor();
    let (ascent, descent, leading) =
        descriptor.map_or((FALLBACK_ASCENT, FALLBACK_DESCENT, 0.0), |descriptor| {
            (
                descriptor.ascent.abs(),
                -descriptor.descent.abs(),
                descriptor.leading,
            )
        });
    Ok(Some(Reused {
        name: show.run.font_name.clone(),
        codes,
        originals,
        widths,
        kept: HashMap::new(),
        ascent,
        line: ascent - descent + leading,
    }))
}

/// The PostScript name of `show`'s font without its subset tag (9.6.4: six
/// capitals and a plus), which names the face the font was made from.
pub(super) fn postscript_name(show: &ShowOp) -> Option<String> {
    show.run.font.postscript_name().map(str::to_owned)
}

/// A face of `list` with a glyph for every character of `text`.
///
/// With a `language`, the face that suits it best of those that have every
/// character, the first of equals in the order below; with none that suits,
/// that order alone decides.
///
/// With a family `named` by the caller, the closest in style of that
/// family's faces that has every character; none is
/// [`PdfError::FamilyLacksCharacter`], and no other family is looked at.
///
/// With none named: the face whose PostScript name is `postscript`; else the
/// first of the families of `query`, then of `kind`, then of the other text
/// families, in the weight and slant of `query`; else the closest in style of
/// the whole list. The last step is what lets a script no listed family has
/// be set at all.
pub(super) fn embed(
    list: &FontList,
    query: &Query<'_>,
    kind: &[&str],
    text: &str,
    postscript: Option<&str>,
    named: Option<&str>,
    language: Option<Cjk>,
) -> Result<Embedded, PdfError> {
    let rules = shaping_rules::scripts_needing_rules(text);
    // A join control is not drawn: no face need have a glyph for it.
    let drawn: String = text
        .chars()
        .filter(|c| !JOIN_CONTROLS.contains(c))
        .collect();
    let text = drawn.as_str();
    let face = match named {
        Some(family) => in_family(list, query, family, text, &rules, language)?,
        None => in_any_family(list, query, kind, text, &rules, postscript, language)?,
    };
    let data = std::fs::read(&face.path).map_err(|source| {
        PdfError::Fs(kernkraft_fs::FsError::Io {
            path: face.path.clone(),
            source,
        })
    })?;
    let variations = face
        .instance
        .as_ref()
        .map(kernkraft_font::Instance::variations)
        .unwrap_or_default();
    let embedder = FontEmbedder::with_variations(data, face.index, &variations)?;
    for character in text.chars() {
        if !embedder.covers(character)? {
            return Err(match named {
                Some(family) => PdfError::FamilyLacksCharacter {
                    family: family.to_owned(),
                    character: Some(character),
                },
                None => PdfError::NoGlyphForCharacter { character },
            });
        }
    }
    let family = face.families.first().cloned().unwrap_or_default();
    let shaper = embedder.shaper()?;
    Ok(Embedded {
        embedder,
        shaper,
        family,
    })
}

/// The first letter of `rules` that `face` has no glyph substitutions for:
/// its `GSUB` lists none of the script's OpenType tags (OpenType 1.9,
/// `GSUB`, the script list). A face that cannot be read has none.
fn unruled(face: &FaceInfo, rules: &[(Script, char)]) -> Option<char> {
    if rules.is_empty() {
        return None;
    }
    let listed: Vec<[u8; 4]> = std::fs::read(&face.path)
        .ok()
        .and_then(|data| {
            let font = FontRef::from_index(&data, face.index).ok()?;
            let scripts = font.gsub().ok()?.script_list().ok()?;
            Some(
                scripts
                    .script_records()
                    .iter()
                    .map(|record| record.script_tag().to_be_bytes())
                    .collect(),
            )
        })
        .unwrap_or_default();
    rules
        .iter()
        .find(|(script, _)| {
            let wanted = <[u8; 4]>::try_from(script.short_name().as_bytes())
                .ok()
                .and_then(|tag| harfrust::Script::from_iso15924_tag(harfrust::Tag::new(&tag)))
                .map(harfrust::Script::tags);
            !wanted.is_some_and(|wanted| {
                wanted
                    .as_slice()
                    .iter()
                    .any(|tag| listed.contains(&tag.to_be_bytes()))
            })
        })
        .map(|&(_, letter)| letter)
}

/// The closest in style of the faces of `family` that has every character of
/// `text`. Without one the refusal names the character: one that no face of
/// the family has; else the first that the closest face lacks; none when the
/// list has no face of the family.
fn in_family<'l>(
    list: &'l FontList,
    query: &Query<'_>,
    family: &str,
    text: &str,
    rules: &[(Script, char)],
    language: Option<Cjk>,
) -> Result<&'l FaceInfo, PdfError> {
    let faces = list.by_family(&Query {
        families: &[family],
        ..query.clone()
    });
    let able =
        |face: &&FaceInfo| text.chars().all(|c| face.covers(c)) && unruled(face, rules).is_none();
    if let Some(face) = language
        .and_then(|language| suiting(language, faces.iter().copied(), able))
        .or_else(|| faces.iter().copied().find(able))
    {
        return Ok(face);
    }
    let character = faces.first().and_then(|closest| {
        text.chars()
            .find(|c| !faces.iter().any(|face| face.covers(*c)))
            .or_else(|| text.chars().find(|c| !closest.covers(*c)))
            .or_else(|| unruled(closest, rules))
    });
    Err(PdfError::FamilyLacksCharacter {
        family: family.to_owned(),
        character,
    })
}

/// Of the faces `able` to show the text, the one that suits `language` best,
/// the first of equals; `None` when none suits it.
fn suiting<'l>(
    language: Cjk,
    faces: impl Iterator<Item = &'l FaceInfo>,
    able: impl Fn(&&'l FaceInfo) -> bool,
) -> Option<&'l FaceInfo> {
    faces
        .filter_map(|face| Some((language.rank(face)?, face)))
        .filter(|(_, face)| able(face))
        .min_by_key(|&(rank, _)| rank)
        .map(|(_, face)| face)
}

/// A face with every character of `text`, from any family of the list, as
/// [`embed`] describes for a family that was not named.
fn in_any_family<'l>(
    list: &'l FontList,
    query: &Query<'_>,
    kind: &[&str],
    text: &str,
    rules: &[(Script, char)],
    postscript: Option<&str>,
    language: Option<Cjk>,
) -> Result<&'l FaceInfo, PdfError> {
    let covers_all =
        |face: &&FaceInfo| text.chars().all(|c| face.covers(c)) && unruled(face, rules).is_none();
    let families: Vec<&str> = query
        .families
        .iter()
        .chain(kind)
        .chain(TEXT_FAMILIES.iter().copied().flatten())
        .copied()
        .collect();
    let named = list.by_family(&Query {
        families: &families,
        ..query.clone()
    });
    // The faces the block's font was made from, when the list has them.
    let own = || {
        list.faces().iter().filter(|face| {
            postscript.is_some_and(|wanted| {
                face.postscript_name
                    .as_deref()
                    .is_some_and(|name| name.eq_ignore_ascii_case(wanted))
            })
        })
    };
    if let Some(face) = language.and_then(|language| {
        let faces = own()
            .chain(named.iter().copied())
            .chain(list.in_style_order(query));
        suiting(language, faces, covers_all)
    }) {
        return Ok(face);
    }
    own()
        .find(covers_all)
        .or_else(|| named.iter().copied().find(covers_all))
        .or_else(|| {
            list.covering_all(text, query)
                .filter(|face| unruled(face, rules).is_none())
        })
        .or_else(|| list.faces().iter().find(covers_all))
        .ok_or_else(|| PdfError::NoGlyphForCharacter {
            // Faces with every character and no substitutions for a script
            // leave that script's letter to name.
            character: list
                .covering_all(text, query)
                .and_then(|face| unruled(face, rules))
                .unwrap_or_else(|| refused(list, query, &named, text)),
        })
}

/// The character a refusal names when no face of `list` has all of `text`:
/// one that no face has; else the first that the preferred face lacks. The
/// preferred face is the first of `named`, or, when the list has none of
/// those families, the face with the most characters of `text`.
fn refused(list: &FontList, query: &Query<'_>, named: &[&FaceInfo], text: &str) -> char {
    let preferred = || {
        named.first().copied().or_else(|| {
            // `max_by_key` keeps the last of equals: reversed, the first of
            // the list.
            list.faces()
                .iter()
                .rev()
                .max_by_key(|face| text.chars().filter(|c| face.covers(*c)).count())
        })
    };
    text.chars()
        .find(|c| list.covering(*c, query).is_none())
        .or_else(|| preferred().and_then(|face| text.chars().find(|c| !face.covers(*c))))
        .or_else(|| text.chars().next())
        .unwrap_or(' ')
}
