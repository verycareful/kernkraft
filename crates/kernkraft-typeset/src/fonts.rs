// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The faces text is set in. For the family a text names, in order: the font
//! embedded in the document, the same family installed on the device, a free
//! font with the same letter widths, and the closest font that has the
//! characters. Whatever stands in for a family is listed for the user
//! ([`FontSet::replaced`]), and so are the characters no font has
//! ([`FontSet::missing`]).
//!
//! An embedded font is used only when its `OS/2` `fsType` permits editing
//! (OpenType 1.9, `OS/2`; with several permission bits set the least
//! restrictive holds) and it has outlines to draw.

mod bundled;
mod face;

use std::collections::{BTreeSet, HashMap};
use std::ops::Range;
use std::sync::{Arc, Mutex, PoisonError};

use kernkraft_font::{FontList, Query};

use unicode_segmentation::UnicodeSegmentation;

use crate::cjk::{has_cjk, Cjk};
use crate::TypesetError;

pub use face::{Embedding, Face, FaceId};

/// The CSS weights of a regular and a bold face.
const REGULAR: u16 = 400;
const BOLD: u16 = 700;
/// The fallback family of the last step: the bundled stand-in for Arial,
/// which every device therefore has.
const FALLBACK: &str = "Liberation Sans";

/// A font embedded in a document, unpacked to its font program.
#[derive(Debug, Clone)]
pub struct EmbeddedFont {
    pub family: String,
    pub bold: bool,
    pub italic: bool,
    pub data: Vec<u8>,
}

/// What is wanted of a run of text.
#[derive(Debug, Clone, Copy)]
pub struct FontRequest<'a> {
    pub family: &'a str,
    pub bold: bool,
    pub italic: bool,
    pub text: &'a str,
    /// The BCP 47 tag of the text's language, which picks among faces of
    /// Chinese, Japanese and Korean characters.
    pub language: Option<&'a str>,
}

/// Where the face of a run came from.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum FontSource {
    Embedded,
    Installed,
    /// A font with the same letter widths as the named family.
    SameWidths {
        instead_of: String,
    },
    /// The closest font that has the characters.
    Closest {
        instead_of: String,
    },
}

/// Why a family's own font was not used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Reason {
    /// The document has no such font and the device does not have it.
    NotFound,
    /// The font has no glyph for the text.
    LacksCharacters,
    /// The embedded font does not permit editing.
    Restricted,
    /// The embedded font cannot be read.
    Unreadable,
}

/// A family that something stands in for.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Replaced {
    pub family: String,
    /// The family that stands in.
    pub by: String,
    pub source: FontSource,
    pub reason: Reason,
}

/// One stretch of a request's text and the face that sets it.
pub type Choice = (Range<usize>, FaceId, FontSource);

/// The fonts of one document.
pub struct FontSet {
    embedded: Vec<Embedded>,
    installed: Arc<FontList>,
    state: Mutex<State>,
}

struct Embedded {
    font: EmbeddedFont,
    /// Why it may not be used.
    refused: Option<Reason>,
}

#[derive(Default)]
struct State {
    faces: face::Faces,
    /// The faces chosen for a family, weight and slant, in the order tried.
    chains: HashMap<(String, bool, bool), Arc<Chain>>,
    replaced: BTreeSet<Replaced>,
    missing: BTreeSet<char>,
    /// What was found among all faces for the characters no chosen one has,
    /// by bold, italic and language: walking them all for every cluster is
    /// slow.
    found: HashMap<FoundKey, Option<(FaceId, FontSource)>>,
}

type FoundKey = (String, bool, bool, Option<String>);

/// The faces a family is set with, best first, and why the family's own face
/// is not among them.
struct Chain {
    links: Vec<(FaceId, FontSource)>,
    refused: Option<Reason>,
}

impl FontSet {
    /// The fonts of a document that carries `embedded`, on a device with
    /// `installed`.
    pub fn new(embedded: Vec<EmbeddedFont>, installed: Arc<FontList>) -> FontSet {
        let embedded = embedded
            .into_iter()
            .map(|font| Embedded {
                refused: face::refusal(&font.data),
                font,
            })
            .collect();
        FontSet {
            embedded,
            installed,
            state: Mutex::default(),
        }
    }

    /// The face `id` names.
    pub fn face(&self, id: FaceId) -> Result<Arc<Face>, TypesetError> {
        self.lock().faces.get(id)
    }

    /// The families something stands in for, so far.
    pub fn replaced(&self) -> Vec<Replaced> {
        self.lock().replaced.iter().cloned().collect()
    }

    /// The characters asked for that no font has, so far. They are drawn as
    /// the missing glyph of the family's face.
    pub fn missing(&self) -> Vec<char> {
        self.lock().missing.iter().copied().collect()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The face the request's family is set in, whatever its text: the first
    /// of the family's faces.
    pub(crate) fn primary(&self, request: &FontRequest<'_>) -> Result<Arc<Face>, TypesetError> {
        let mut state = self.lock();
        let chain = self.chain(&mut state, request)?;
        let (id, _) = chain.links.first().ok_or(TypesetError::NoFont)?;
        state.faces.get(*id)
    }

    /// The faces of the stretches of the request's text, in order, joined
    /// where they are the same. Each grapheme cluster (UAX #29) is set in one
    /// face.
    pub fn choose(&self, request: &FontRequest<'_>) -> Result<Vec<Choice>, TypesetError> {
        let mut state = self.lock();
        let chain = self.chain(&mut state, request)?;
        let mut choices: Vec<Choice> = Vec::new();
        for (at, cluster) in request.text.grapheme_indices(true) {
            let range = at..at + cluster.len();
            let (face, source) = self.cluster_face(&mut state, &chain, request, cluster)?;
            match choices.last_mut() {
                Some((last, id, s)) if *id == face && *s == source => last.end = range.end,
                _ => choices.push((range, face, source)),
            }
        }
        Ok(choices)
    }

    /// The faces of the family, best first. Never empty: the fallback family
    /// is bundled.
    fn chain(
        &self,
        state: &mut State,
        request: &FontRequest<'_>,
    ) -> Result<Arc<Chain>, TypesetError> {
        let (family, bold, italic) = (request.family, request.bold, request.italic);
        let key = (family.to_lowercase(), bold, italic);
        if let Some(chain) = state.chains.get(&key) {
            return Ok(chain.clone());
        }
        let named = |e: &&Embedded| e.font.family.eq_ignore_ascii_case(family);
        let mut refused = self.embedded.iter().filter(named).find_map(|e| e.refused);
        let usable = || {
            self.embedded
                .iter()
                .filter(named)
                .filter(|e| e.refused.is_none())
        };
        let exact = |e: &&Embedded| e.font.bold == bold && e.font.italic == italic;
        // The other styles of an embedded family, the upright or slanted
        // ones that match first.
        let mut others: Vec<&Embedded> = usable().filter(|e| !exact(e)).collect();
        others.sort_by_key(|e| (e.font.italic != italic, e.font.bold != bold));

        let query = Query {
            families: &[family],
            weight: if bold { BOLD } else { REGULAR },
            italic,
            ..Query::default()
        };
        let installed = self.installed.best(&query);
        let installed_exact =
            installed.filter(|face| (face.weight >= BOLD) == bold && face.italic == italic);

        let mut links: Vec<(FaceId, FontSource)> = Vec::new();
        for embedded in usable().filter(exact) {
            match state.faces.embedded(&embedded.font) {
                Ok(id) => links.push((id, FontSource::Embedded)),
                Err(_) => refused = Some(Reason::Unreadable),
            }
        }
        if let Some(face) = installed_exact {
            match state.faces.installed(face) {
                Ok(id) => links.push((id, FontSource::Installed)),
                Err(_) => refused = Some(Reason::Unreadable),
            }
        }
        for embedded in others {
            match state.faces.embedded(&embedded.font) {
                Ok(id) => links.push((id, FontSource::Embedded)),
                Err(_) => refused = Some(Reason::Unreadable),
            }
        }
        if let Some(face) = installed {
            match state.faces.installed(face) {
                Ok(id) => links.push((id, FontSource::Installed)),
                Err(_) => refused = Some(Reason::Unreadable),
            }
        }
        // A bundled face by the family's own name counts as installed.
        if let Some(data) = bundled::face(family, bold, italic) {
            links.push((state.faces.bundled(data)?, FontSource::Installed));
        }
        let instead_of = family.to_owned();
        if let Some(data) = bundled::same_widths(family, bold, italic) {
            links.push((
                state.faces.bundled(data)?,
                FontSource::SameWidths {
                    instead_of: instead_of.clone(),
                },
            ));
        } else if let Some(data) = bundled::related(family, bold, italic) {
            links.push((
                state.faces.bundled(data)?,
                FontSource::Closest {
                    instead_of: instead_of.clone(),
                },
            ));
        }
        if let Some(data) = bundled::face(FALLBACK, bold || bundled::heavy(family), italic) {
            links.push((
                state.faces.bundled(data)?,
                FontSource::Closest { instead_of },
            ));
        }
        let chain = Arc::new(Chain { links, refused });
        state.chains.insert(key, chain.clone());
        Ok(chain)
    }

    /// The face of one cluster, recording what stands in for the family.
    fn cluster_face(
        &self,
        state: &mut State,
        chain: &Chain,
        request: &FontRequest<'_>,
        cluster: &str,
    ) -> Result<(FaceId, FontSource), TypesetError> {
        let needed: Vec<char> = cluster.chars().filter(|&c| is_drawn(c)).collect();
        let mut chosen = None;
        for (id, source) in &chain.links {
            if state.faces.get(*id)?.covers_all(&needed) {
                chosen = Some((*id, source.clone()));
                break;
            }
        }
        if chosen.is_none() {
            let key = (
                needed.iter().collect(),
                request.bold,
                request.italic,
                request.language.map(str::to_owned),
            );
            chosen = match state.found.get(&key) {
                Some(found) => found.clone(),
                None => {
                    let found = self.any_face(state, request, &needed)?;
                    state.found.insert(key, found.clone());
                    found
                }
            };
        }
        let first = chain.links.first().cloned();
        let (id, source) = match chosen {
            Some(chosen) => chosen,
            // The family's face draws its missing glyph.
            None => {
                state.missing.extend(needed.iter().copied());
                first.clone().ok_or(TypesetError::NoFont)?
            }
        };
        if !matches!(source, FontSource::Embedded | FontSource::Installed) {
            // The family's best face, when it is not the one chosen, lacks
            // the characters; when it is, the family itself is not there.
            let reason = chain.refused.unwrap_or(match first {
                Some((best, _)) if best != id => Reason::LacksCharacters,
                _ => Reason::NotFound,
            });
            let by = state.faces.get(id)?.family().to_owned();
            state.replaced.insert(Replaced {
                family: request.family.to_owned(),
                by,
                source: source.clone(),
                reason,
            });
        }
        Ok((id, source))
    }

    /// A face of the device with every character: one made for the text's
    /// language first, then the closest in style, then any bundled face.
    fn any_face(
        &self,
        state: &mut State,
        request: &FontRequest<'_>,
        needed: &[char],
    ) -> Result<Option<(FaceId, FontSource)>, TypesetError> {
        let query = Query {
            weight: if request.bold { BOLD } else { REGULAR },
            italic: request.italic,
            ..Query::default()
        };
        let text: String = needed.iter().collect();
        let suited = request
            .language
            .and_then(Cjk::of_tag)
            .filter(|_| has_cjk(&text))
            .and_then(|language| {
                self.installed
                    .in_style_order(&query)
                    .into_iter()
                    .filter_map(|face| Some((language.rank(face)?, face)))
                    .filter(|(_, face)| needed.iter().all(|&c| face.covers(c)))
                    .min_by_key(|&(rank, _)| rank)
                    .map(|(_, face)| face)
            });
        let installed = suited.or_else(|| self.installed.covering_all(&text, &query));
        let source = FontSource::Closest {
            instead_of: request.family.to_owned(),
        };
        // A face that cannot be read leaves the bundled ones to try.
        if let Some(Ok(id)) = installed.map(|face| state.faces.installed(face)) {
            return Ok(Some((id, source)));
        }
        for data in bundled::all(request.bold, request.italic) {
            let id = state.faces.bundled(data)?;
            if state.faces.get(id)?.covers_all(needed) {
                return Ok(Some((id, source)));
            }
        }
        Ok(None)
    }
}

/// Whether a character needs a glyph: not a control, a line or paragraph
/// separator, a soft hyphen, a join control, a variation selector or another
/// character that only shapes its neighbours.
fn is_drawn(c: char) -> bool {
    !(c.is_control()
        || is_joiner(c)
        || is_selector(c)
        || matches!(c, '\u{00AD}' | '\u{2028}' | '\u{2029}'))
}

fn is_joiner(c: char) -> bool {
    matches!(c, '\u{200C}' | '\u{200D}')
}

/// Variation selectors (Unicode 16.0, 23.4), their supplement, and the emoji
/// skin tone modifiers.
fn is_selector(c: char) -> bool {
    matches!(c, '\u{FE00}'..='\u{FE0F}' | '\u{E0100}'..='\u{E01EF}' | '\u{1F3FB}'..='\u{1F3FF}')
}
