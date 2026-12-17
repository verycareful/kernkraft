// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The outline of a glyph a text-showing operator paints: ISO 32000-1:2008,
//! 9.6.6 (character encoding of simple fonts, 9.6.6.2 for Type 1 and 9.6.6.4
//! for TrueType), 9.7.4.2 (glyph selection in CIDFonts) and 9.6.2.2 (a font
//! that is not embedded). The font programs are read by `kernkraft-font`;
//! this module chooses the glyph in them.
//!
//! A font with an embedded program draws with it. One without, or whose
//! program cannot be read, draws with a face from the list the application
//! gave, matched on the name and flags in its descriptor, and fitted to the
//! font's widths, weight and slant (see [`fit`](super::fit)); with no list,
//! or no face that fits, its text is not drawn and a diagnostic says so.
//! `Symbol` and `ZapfDingbats` take the face the crate carries for them
//! (see [`shipped`](super::shipped)) when the list has none of their
//! families; another font named like a symbol font takes the face of the
//! list with the most of its characters.
//!
//! A substitute's glyph is found by the character the code stands for: through
//! its `cmap`, or, for a Type 1 or bare CFF program, which has none, through
//! the characters its glyph names stand for and then through the name the
//! font's encoding gives the code.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path as FilePath;
use std::sync::{Arc, Mutex};

use kernkraft_font::{
    CmapSelector, FaceInfo, FontList, Format, GlyphId, Program, Query, SharedProgram, Variations,
};
use tiny_skia::{Path, Transform};

use crate::content::{PlacedGlyph, TextRun};
use crate::diagnostic::{DiagnosticKind, Diagnostics};
use crate::doc::{lock, Document};
use crate::font::{text_for_glyph, text_for_name, BaseEncoding, Font, FontKind, ProgramKind};
use crate::render::fit::Fit;
use crate::render::{shape, shipped};
use crate::syntax::Name;
use crate::PdfError;

/// The `cmap` subtables 9.6.6.4 names: (platform, encoding).
const WINDOWS_SYMBOL: CmapSelector = CmapSelector {
    platform: 3,
    encoding: 0,
};
const MACINTOSH_ROMAN: CmapSelector = CmapSelector {
    platform: 1,
    encoding: 0,
};
/// A symbolic TrueType font's `cmap` (3, 0) may place a code in the
/// private-use area at one of these offsets (9.6.6.4).
const SYMBOL_OFFSETS: [u32; 4] = [0, 0xF000, 0xF100, 0xF200];
/// The weight and width the matcher is asked for: Regular and Bold
/// (OpenType `usWeightClass`), and the normal width.
const REGULAR: u16 = 400;
pub(crate) const BOLD: u16 = 700;
const NORMAL_WIDTH: u8 = 5;
/// A subset font's name starts with six capital letters and a plus (9.6.4).
const SUBSET_PREFIX_LETTERS: usize = 6;
/// The glyph of a code an encoding does not assign (9.6.6).
const NOTDEF: &str = ".notdef";
/// The font whose numbered glyph names a `ZapfDingbats` face uses.
const ZAPF_DINGBATS: &str = "ZapfDingbats";

/// The families a substitute is looked for in, in order. The last of `SANS`
/// and of `MONO` are Android's own (`sans-serif` and `monospace` of its
/// fonts.xml; its `serif` is Noto Serif).
const SANS: &[&str] = &[
    "Helvetica",
    "Arial",
    "Liberation Sans",
    "Nimbus Sans",
    "Nimbus Sans L",
    "DejaVu Sans",
    "Noto Sans",
    "Roboto",
];
const SERIF: &[&str] = &[
    "Times New Roman",
    "Times",
    "Liberation Serif",
    "Nimbus Roman",
    "Nimbus Roman No9 L",
    "DejaVu Serif",
    "Noto Serif",
];
const MONO: &[&str] = &[
    "Courier New",
    "Courier",
    "Liberation Mono",
    "Nimbus Mono PS",
    "Nimbus Mono L",
    "DejaVu Sans Mono",
    "Noto Sans Mono",
    "Droid Sans Mono",
];
const SYMBOL: &[&str] = &["Symbol", "Standard Symbols PS", "Standard Symbols L"];
const DINGBATS: &[&str] = &["ZapfDingbats", "Dingbats", "D050000L"];
/// The families that set running text.
pub(crate) const TEXT_FAMILIES: [&[&str]; 3] = [SANS, SERIF, MONO];

/// Where a font's glyphs come from.
enum Origin {
    /// The font's own embedded program.
    Embedded(SharedProgram),
    /// A face of the application's list or one the crate carries, read at the
    /// named instance of a variable font when the face is one, and how its
    /// glyphs are fitted to the font.
    Substitute {
        program: SharedProgram,
        fit: Fit,
        characters: Characters,
        /// The face's first family name.
        family: String,
    },
    /// Nothing to draw with.
    Unavailable,
}

/// What a font draws with, and the glyphs drawn from it, by character code.
/// Kept between renders of a document (see [`faces`](super::faces)), so a
/// font's program is read and parsed once, not on every render and glyph.
pub(crate) struct Face {
    origin: Origin,
    /// The embedded program could not be read.
    unreadable: bool,
    cid_to_gid: Option<Vec<u16>>,
    /// Paths in em units (y up).
    glyphs: Mutex<HashMap<u32, Drawn>>,
}

impl Face {
    /// A face with no program that the store counts as `bytes` long.
    #[cfg(test)]
    pub(crate) fn holding(bytes: usize) -> Self {
        Self {
            origin: Origin::Unavailable,
            unreadable: false,
            cid_to_gid: Some(vec![0; bytes / 2]),
            glyphs: Mutex::new(HashMap::new()),
        }
    }

    /// What the face holds of its program: the measure the store of faces is
    /// bounded by.
    pub(crate) fn bytes(&self) -> usize {
        let program = match &self.origin {
            Origin::Embedded(program) | Origin::Substitute { program, .. } => program.data().len(),
            Origin::Unavailable => 0,
        };
        let map = self.cid_to_gid.as_ref().map_or(0, |map| map.len() * 2);
        program + map
    }

    /// Reports what reading the font found, for the render that shows `font`
    /// through the resource `name`.
    fn report(&self, font: &Font, name: &Name, diagnostics: &mut Diagnostics) {
        if self.unreadable {
            diagnostics.push(DiagnosticKind::FontProgramUnreadable, 0);
        }
        let base_font = || font.postscript_name().map(str::to_owned);
        match &self.origin {
            Origin::Embedded(_) => {}
            Origin::Substitute { family, .. } => diagnostics.push(
                DiagnosticKind::FontSubstituted {
                    resource: name.clone(),
                    base_font: base_font(),
                    family: family.clone(),
                },
                0,
            ),
            Origin::Unavailable => diagnostics.push(
                DiagnosticKind::FontUnavailable {
                    resource: name.clone(),
                    base_font: base_font(),
                },
                0,
            ),
        }
    }

    /// The glyph for `glyph`'s code, drawn the first time it is asked for.
    fn drawn(&self, font: &Font, glyph: &PlacedGlyph) -> Drawn {
        if let Some(known) = lock(&self.glyphs).get(&glyph.code) {
            return known.clone();
        }
        let drawn = draw(self, font, glyph);
        lock(&self.glyphs)
            .entry(glyph.code)
            .or_insert(drawn)
            .clone()
    }
}

/// The glyph outlines of the fonts a page shows, read as they are first
/// shown.
pub(crate) struct Glyphs<'d> {
    doc: &'d Document,
    list: Option<&'d FontList>,
    /// The face of each font shown, with the font, which keeps the pointer
    /// that keys it from being reused.
    entries: HashMap<*const Font, (Arc<Font>, Arc<Face>)>,
    /// The fonts a missing glyph has been reported for.
    reported: HashSet<*const Font>,
}

impl<'d> Glyphs<'d> {
    pub fn new(doc: &'d Document, list: Option<&'d FontList>) -> Self {
        Self {
            doc,
            list,
            entries: HashMap::new(),
            reported: HashSet::new(),
        }
    }

    /// The outline of `glyph` of `run`, in em units with y up: map it with
    /// the glyph's [`matrix`](PlacedGlyph::matrix). `None` for a glyph that
    /// has no marks (a space) and for one that cannot be drawn, which is
    /// reported.
    pub fn outline(
        &mut self,
        run: &TextRun,
        glyph: &PlacedGlyph,
        diagnostics: &mut Diagnostics,
    ) -> Option<Arc<Path>> {
        match self.face(run, diagnostics).drawn(&run.font, glyph) {
            Drawn::Path(path) => Some(path),
            Drawn::Blank => None,
            Drawn::Missing => {
                if self.reported.insert(Arc::as_ptr(&run.font)) {
                    diagnostics.push(
                        DiagnosticKind::GlyphMissing {
                            resource: run.font_name.clone(),
                            base_font: run.font.postscript_name().map(str::to_owned),
                        },
                        0,
                    );
                }
                None
            }
        }
    }

    /// Whether the font has marks for `glyph`, a blank one or none at all.
    pub fn presence(
        &mut self,
        run: &TextRun,
        glyph: &PlacedGlyph,
        diagnostics: &mut Diagnostics,
    ) -> Presence {
        match self.face(run, diagnostics).drawn(&run.font, glyph) {
            Drawn::Path(_) => Presence::Marks,
            Drawn::Blank => Presence::Blank,
            Drawn::Missing => Presence::Missing,
        }
    }

    /// The face of `run`'s font, reported the first time this render shows
    /// it.
    fn face(&mut self, run: &TextRun, diagnostics: &mut Diagnostics) -> Arc<Face> {
        let key = Arc::as_ptr(&run.font);
        if let Some((_, face)) = self.entries.get(&key) {
            return face.clone();
        }
        let face = self.kept_face(&run.font);
        face.report(&run.font, &run.font_name, diagnostics);
        self.entries.insert(key, (run.font.clone(), face.clone()));
        face
    }

    /// The document's face for `font`, read now when it has none. A font
    /// that is not an indirect object is read for this render alone, and so
    /// is one that met a failed read, which may succeed the next time.
    fn kept_face(&self, font: &Font) -> Arc<Face> {
        let Some(id) = font.id() else {
            return Arc::new(self.open(font).0);
        };
        let key = (self.doc.serial(), id, self.list.map(FontList::id));
        if let Some(face) = lock(self.doc.font_faces()).get(&key) {
            return face;
        }
        // Read without the lock: renders of other pages go on meanwhile.
        let (face, read_failed) = self.open(font);
        let face = Arc::new(face);
        if read_failed {
            return face;
        }
        lock(self.doc.font_faces()).insert(key, face)
    }

    /// The face for `font`, and whether a file could not be read for it: the
    /// document's own or a substitute's.
    fn open(&self, font: &Font) -> (Face, bool) {
        let mut read_failed = false;
        let cid_to_gid = font.cid_to_gid(self.doc).unwrap_or_else(|e| {
            read_failed |= matches!(e, PdfError::Fs(_));
            None
        });
        let (embedded, unreadable) = match font.embedded_program(self.doc) {
            Ok(Some(program)) => {
                match SharedProgram::parse(program.data.into(), 0, &Variations::new()) {
                    Ok(program) => (Some(program), false),
                    Err(_) => (None, true),
                }
            }
            Ok(None) => (None, false),
            Err(e) => {
                read_failed |= matches!(e, PdfError::Fs(_));
                (None, true)
            }
        };
        let origin = match embedded {
            Some(program) => Origin::Embedded(program),
            None => match self.substitute(font, &mut read_failed) {
                Some(Substitute {
                    program,
                    fit,
                    characters,
                    family,
                }) => Origin::Substitute {
                    program,
                    fit,
                    characters,
                    family,
                },
                None => Origin::Unavailable,
            },
        };
        let face = Face {
            origin,
            unreadable,
            cid_to_gid,
            glyphs: Mutex::new(HashMap::new()),
        };
        (face, read_failed)
    }

    /// The face that stands in for `font`: the list's, else the one the
    /// crate carries for it. `read_failed` is set when the list's could not
    /// be read.
    fn substitute(&self, font: &Font, read_failed: &mut bool) -> Option<Substitute> {
        let shipped = shipped::face_for(font);
        self.listed(font, shipped.is_some(), read_failed)
            .and_then(|source| Substitute::open(font, source))
            .or_else(|| Substitute::open(font, Source::shipped(shipped?)))
    }

    /// The list's face for `font`. A font the crate carries a face for takes
    /// one of the list only by the name of its family.
    fn listed(&self, font: &Font, has_shipped: bool, read_failed: &mut bool) -> Option<Source> {
        let list = self.list?;
        let wanted = wanted_style(font);
        let query = Query {
            families: wanted.families,
            weight: if wanted.bold { BOLD } else { REGULAR },
            width: NORMAL_WIDTH,
            italic: wanted.italic,
        };
        let face: &FaceInfo = list.best(&query).or_else(|| {
            // A symbol face is found by what it draws as well as by name:
            // its glyphs are reached by character (`substitute_glyph`).
            (wanted.symbols && !has_shipped)
                .then(|| list.covering_most(&encoded_characters(font), &query))
                .flatten()
        })?;
        let Ok(data) = self.face_file(&face.path) else {
            *read_failed = true;
            return None;
        };
        let variations = face
            .instance
            .as_ref()
            .map(kernkraft_font::Instance::variations)
            .unwrap_or_default();
        Some(Source {
            data,
            index: face.index,
            variations,
            weight: face.weight,
            italic: face.italic,
            family: face.families.first().cloned().unwrap_or_default(),
        })
    }

    /// The bytes of the face file at `path`: those a font of the document
    /// already holds, else read now.
    fn face_file(&self, path: &FilePath) -> std::io::Result<Arc<[u8]>> {
        if let Some(bytes) = lock(self.doc.font_faces()).file(path) {
            return Ok(bytes);
        }
        let bytes: Arc<[u8]> = std::fs::read(path)?.into();
        lock(self.doc.font_faces()).keep_file(path, &bytes);
        Ok(bytes)
    }
}

/// A face chosen for a font, not yet read as a program.
struct Source {
    data: Arc<[u8]>,
    /// The font's number in a collection.
    index: u32,
    variations: Variations,
    /// OpenType `usWeightClass`.
    weight: u16,
    italic: bool,
    /// The face's first family name.
    family: String,
}

impl Source {
    /// An upright face of regular weight, as the carried ones are.
    fn shipped(face: shipped::Shipped) -> Source {
        Source {
            data: face.data.into(),
            index: 0,
            variations: Variations::new(),
            weight: REGULAR,
            italic: false,
            family: face.family.to_owned(),
        }
    }
}

/// A face that stands in for a font.
struct Substitute {
    program: SharedProgram,
    fit: Fit,
    characters: Characters,
    /// The face's first family name.
    family: String,
}

impl Substitute {
    /// `source` read and fitted to `font`; `None` when its program cannot be
    /// read.
    fn open(font: &Font, source: Source) -> Option<Substitute> {
        let program = SharedProgram::parse(source.data, source.index, &source.variations).ok()?;
        let names_of = (wanted_style(font).families == DINGBATS).then_some(ZAPF_DINGBATS);
        let characters = Characters::of(program.get(), names_of);
        let fit = Fit::new(
            font,
            source.weight,
            source.italic,
            program.get(),
            &characters,
        );
        Some(Substitute {
            program,
            fit,
            characters,
            family: source.family,
        })
    }
}

/// How the glyphs of a substitute face are reached by character.
pub(super) enum Characters {
    /// Through the program's Unicode `cmap`.
    Cmap,
    /// A Type 1 or bare CFF program has no `cmap`: the glyph of each
    /// character that one of its glyph names stands for.
    Names(HashMap<char, GlyphId>),
}

impl Characters {
    /// The characters of `program`, its glyph names read as those of the font
    /// `names_of` where that font has names of its own.
    fn of(program: &Program<'_>, names_of: Option<&str>) -> Characters {
        if !matches!(program.format(), Format::Type1 | Format::Cff) {
            return Characters::Cmap;
        }
        let mut found = HashMap::new();
        // `A` is taken before `A.alt`, a variant of the same character.
        for suffixed in [false, true] {
            for glyph in (0..program.glyph_count()).map(GlyphId) {
                let Some(name) = program.glyph_name(glyph) else {
                    continue;
                };
                if name.contains('.') != suffixed {
                    continue;
                }
                let Some(text) = text_for_glyph(names_of, &name) else {
                    continue;
                };
                let mut characters = text.chars();
                if let (Some(c), None) = (characters.next(), characters.next()) {
                    found.entry(c).or_insert(glyph);
                }
            }
        }
        Characters::Names(found)
    }

    fn glyph(&self, program: &Program<'_>, c: char) -> Option<GlyphId> {
        match self {
            Characters::Cmap => program.glyph_by_unicode(c),
            Characters::Names(found) => found.get(&c).copied(),
        }
    }
}

/// What a font has for a character.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Presence {
    Marks,
    Blank,
    Missing,
}

#[derive(Clone)]
enum Drawn {
    Path(Arc<Path>),
    /// A glyph with no marks.
    Blank,
    Missing,
}

fn draw(face: &Face, font: &Font, glyph: &PlacedGlyph) -> Drawn {
    let (program, found, fit) = match &face.origin {
        Origin::Embedded(program) => {
            let program = program.get();
            let found = embedded_glyph(font, program, glyph, face.cid_to_gid.as_deref());
            (program, found, None)
        }
        Origin::Substitute {
            program,
            fit,
            characters,
            ..
        } => {
            let program = program.get();
            (
                program,
                substitute_glyph(program, characters, glyph),
                Some(fit),
            )
        }
        Origin::Unavailable => return Drawn::Blank,
    };
    let Some(id) = found else {
        return Drawn::Missing;
    };
    let Ok(mut outline) = program.outline(id) else {
        return Drawn::Missing;
    };
    if let Some(fit) = fit {
        outline = fit.apply(
            &outline,
            program,
            program.advance(id),
            stated_width(font, glyph),
        );
    }
    if outline.is_empty() {
        return Drawn::Blank;
    }
    let Some(path) = shape::outline(&outline) else {
        return Drawn::Blank;
    };
    let [a, b, c, d, e, f] = program.font_matrix();
    match path.transform(Transform::from_row(a, b, c, d, e, f)) {
        Some(path) => Drawn::Path(Arc::new(path)),
        None => Drawn::Missing,
    }
}

/// The width the PDF states for `glyph`, in thousandths of an em: a simple
/// font's `Widths` or the metrics of the standard font it is, and a
/// horizontal composite font's `W` or `DW` (9.7.4.3). `None` for a code a
/// simple font leaves to `MissingWidth`, and for a vertical font, whose
/// glyphs are not placed by it.
fn stated_width(font: &Font, glyph: &PlacedGlyph) -> Option<f64> {
    let stated = match font.kind() {
        FontKind::Type0 => !font.is_vertical(),
        _ => u8::try_from(glyph.code).is_ok_and(|code| font.has_width(code)),
    };
    stated.then_some(glyph.width)
}

/// The glyph of an embedded program for `glyph`.
fn embedded_glyph(
    font: &Font,
    program: &Program<'_>,
    glyph: &PlacedGlyph,
    cid_to_gid: Option<&[u16]>,
) -> Option<GlyphId> {
    if font.kind() == FontKind::Type0 {
        return by_cid(program, glyph.cid, cid_to_gid);
    }
    match font.descriptor().and_then(|d| d.font_file).map(|f| f.kind) {
        Some(ProgramKind::TrueType) => truetype_glyph(font, program, glyph),
        _ if program.format() == Format::TrueType => truetype_glyph(font, program, glyph),
        _ => named_glyph(program, glyph),
    }
}

/// A CID's glyph (9.7.4.2): a TrueType program through `CIDToGIDMap`, a
/// CID-keyed CFF program through its charset, and a CFF program that is not
/// CID-keyed by the CID taken as the glyph number.
fn by_cid(program: &Program<'_>, cid: u32, map: Option<&[u16]>) -> Option<GlyphId> {
    let cid = u16::try_from(cid).ok()?;
    match program.format() {
        Format::TrueType => match map {
            Some(map) => map.get(usize::from(cid)).copied().map(GlyphId),
            None => Some(GlyphId(cid)),
        },
        _ => program.glyph_by_cid(cid).or(Some(GlyphId(cid))),
    }
}

/// A Type 1 or CFF glyph (9.6.6.2): by the name the encoding gives the
/// code, else by the program's own encoding.
fn named_glyph(program: &Program<'_>, glyph: &PlacedGlyph) -> Option<GlyphId> {
    if let Some(found) = glyph
        .glyph_name
        .as_deref()
        .and_then(|name| program.glyph_by_name(name))
    {
        return Some(found);
    }
    let code = u8::try_from(glyph.code).ok()?;
    program.glyph_by_builtin_code(code).or_else(|| {
        glyph
            .glyph_name
            .as_deref()
            .and_then(text_for_name)
            .and_then(|text| text.chars().next())
            .and_then(|c| program.glyph_by_unicode(c))
    })
}

/// A simple TrueType font's glyph (9.6.6.4).
fn truetype_glyph(font: &Font, program: &Program<'_>, glyph: &PlacedGlyph) -> Option<GlyphId> {
    let code = glyph.code;
    let by_symbol_cmap = || {
        SYMBOL_OFFSETS
            .iter()
            .find_map(|offset| program.glyph_by_cmap(WINDOWS_SYMBOL, offset + code))
            .or_else(|| program.glyph_by_cmap(MACINTOSH_ROMAN, code))
    };
    if font.truetype_uses_cmap_directly() {
        return by_symbol_cmap().or_else(|| program.glyph_by_unicode(char::from_u32(code)?));
    }
    let name = glyph.glyph_name.as_deref();
    let by_unicode = name
        .and_then(text_for_name)
        .and_then(|text| text.chars().next())
        .and_then(|c| program.glyph_by_unicode(c));
    let by_mac = || {
        let mac = BaseEncoding::MacRoman.code_of(name?)?;
        program.glyph_by_cmap(MACINTOSH_ROMAN, u32::from(mac))
    };
    by_unicode
        .or_else(by_mac)
        .or_else(|| name.and_then(|n| program.glyph_by_name(n)))
        .or_else(by_symbol_cmap)
}

/// The glyph of a substitute face: by the character's Unicode value, and in a
/// program with no `cmap`, failing that, by the name the encoding gives the
/// code.
fn substitute_glyph(
    program: &Program<'_>,
    characters: &Characters,
    glyph: &PlacedGlyph,
) -> Option<GlyphId> {
    let by_character = character_of(glyph).and_then(|c| characters.glyph(program, c));
    match characters {
        Characters::Cmap => by_character,
        Characters::Names(_) => by_character.or_else(|| {
            glyph
                .glyph_name
                .as_deref()
                .filter(|name| *name != NOTDEF)
                .and_then(|name| program.glyph_by_name(name))
        }),
    }
}

/// The character `glyph` stands for.
fn character_of(glyph: &PlacedGlyph) -> Option<char> {
    glyph
        .unicode
        .as_deref()
        .and_then(|text| text.chars().next())
        .or_else(|| {
            glyph
                .glyph_name
                .as_deref()
                .and_then(text_for_name)
                .and_then(|text| text.chars().next())
        })
}

/// The characters with marks that the codes of a simple font stand for. None
/// for a composite font, whose codes are not one byte each.
fn encoded_characters(font: &Font) -> Vec<char> {
    if font.kind() == FontKind::Type0 {
        return Vec::new();
    }
    let codes: Vec<u8> = (0..=u8::MAX).collect();
    let characters: BTreeSet<char> = font
        .chars(&codes)
        .filter_map(|shown| shown.unicode.and_then(|text| text.chars().next()))
        .filter(|c| !c.is_whitespace())
        .collect();
    characters.into_iter().collect()
}

/// What a descriptor and a name ask of a substitute.
pub(crate) struct Wanted {
    pub families: &'static [&'static str],
    /// A symbol font (`Symbol`, `ZapfDingbats`), by its name.
    pub symbols: bool,
    pub bold: bool,
    pub italic: bool,
}

impl Wanted {
    /// A regular sans serif face: what new text takes when there is no font
    /// to follow.
    pub(crate) fn plain_sans() -> Wanted {
        Wanted {
            families: SANS,
            symbols: false,
            bold: false,
            italic: false,
        }
    }
}

/// The family list and style for a font with no program of its own: the
/// standard 14 names, then the descriptor's flags (Table 123).
pub(crate) fn wanted_style(font: &Font) -> Wanted {
    let full = font.base_font().unwrap_or_default();
    let base = match full.split_once('+') {
        Some((prefix, rest))
            if prefix.len() == SUBSET_PREFIX_LETTERS
                && prefix.bytes().all(|b| b.is_ascii_uppercase()) =>
        {
            rest
        }
        _ => full,
    };
    let name: String = base
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase();
    let flags = font.descriptor().map(|d| d.flags).unwrap_or_default();
    let dingbats = name.contains("zapfdingbats") || name.contains("dingbats");
    let symbols = dingbats || name.contains("symbol");
    let families = if dingbats {
        DINGBATS
    } else if symbols {
        SYMBOL
    } else if name.contains("courier") || name.contains("mono") || flags.fixed_pitch() {
        MONO
    } else if name.contains("arial") || name.contains("helvetica") || name.contains("sans") {
        SANS
    } else if name.contains("times") || name.contains("serif") || flags.serif() {
        SERIF
    } else {
        SANS
    };
    let angle = font.descriptor().map_or(0.0, |d| d.italic_angle);
    Wanted {
        families,
        symbols,
        bold: ["bold", "black", "heavy", "demi"]
            .iter()
            .any(|word| name.contains(word))
            || flags.force_bold(),
        italic: name.contains("italic")
            || name.contains("oblique")
            || flags.italic()
            || angle != 0.0,
    }
}
