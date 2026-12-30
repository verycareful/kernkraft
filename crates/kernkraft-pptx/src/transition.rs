// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)
//! Slide transitions (ECMA-376 Part 1, 19.5, with the `p14`, `p15` and `p159`
//! kinds of MS-PPTX): each a function of a time that says where the pieces of
//! the slide being left and of the one arriving are drawn.
//!
//! The specifications name the kinds and their options, not how they move:
//! the motions here are this library's own, after what PowerPoint shows.

mod frames;
#[cfg(test)]
mod tests;

use kernkraft_opc::{NodeId, XmlDoc};

use crate::{xml, Deck, PptxError, SlideId};

pub use frames::{Piece, Side, TransitionFrame, Vertex};

/// What `spd` stands for where no duration is written, in milliseconds, as
/// PowerPoint plays it.
const SLOW: f64 = 1000.0;
const MEDIUM: f64 = 750.0;
pub(crate) const FAST: f64 = 500.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TransitionKind {
    #[default]
    None,
    Cut,
    Fade,
    Push,
    Wipe,
    Split,
    Cover,
    Uncover,
    RandomBars,
    Checkerboard,
    Blinds,
    Comb,
    Circle,
    Diamond,
    Plus,
    Dissolve,
    Newsflash,
    Random,
    Strips,
    Wedge,
    Wheel,
    WheelReverse,
    Zoom,
    Vortex,
    Switch,
    Flip,
    Ripple,
    Glitter,
    Honeycomb,
    Flash,
    Ferris,
    Gallery,
    Conveyor,
    Pan,
    Doors,
    Window,
    Warp,
    Reveal,
    Shred,
    FlyThrough,
    /// Cube, box, rotate and orbit, by the prism's options.
    Prism,
    FallOver,
    Drape,
    Curtains,
    Wind,
    Prestige,
    Fracture,
    Crush,
    PeelOff,
    PageCurlSingle,
    PageCurlDouble,
    Airplane,
    Origami,
    Morph,
    /// One this build does not know: it plays as a cut, and the file keeps it.
    Unknown,
}

/// The names of the elements inside `p:transition`, and of the presets of
/// `p15:prstTrans`.
const NAMES: [(&str, TransitionKind); 53] = {
    use TransitionKind as K;
    [
        ("cut", K::Cut),
        ("fade", K::Fade),
        ("push", K::Push),
        ("wipe", K::Wipe),
        ("split", K::Split),
        ("cover", K::Cover),
        ("pull", K::Uncover),
        ("randomBar", K::RandomBars),
        ("checker", K::Checkerboard),
        ("blinds", K::Blinds),
        ("comb", K::Comb),
        ("circle", K::Circle),
        ("diamond", K::Diamond),
        ("plus", K::Plus),
        ("dissolve", K::Dissolve),
        ("newsflash", K::Newsflash),
        ("random", K::Random),
        ("strips", K::Strips),
        ("wedge", K::Wedge),
        ("wheel", K::Wheel),
        ("wheelReverse", K::WheelReverse),
        ("zoom", K::Zoom),
        ("vortex", K::Vortex),
        ("switch", K::Switch),
        ("flip", K::Flip),
        ("ripple", K::Ripple),
        ("glitter", K::Glitter),
        ("honeycomb", K::Honeycomb),
        ("flash", K::Flash),
        ("ferris", K::Ferris),
        ("gallery", K::Gallery),
        ("conveyor", K::Conveyor),
        ("pan", K::Pan),
        ("doors", K::Doors),
        ("window", K::Window),
        ("warp", K::Warp),
        ("reveal", K::Reveal),
        ("shred", K::Shred),
        ("flythrough", K::FlyThrough),
        ("prism", K::Prism),
        ("fallOver", K::FallOver),
        ("drape", K::Drape),
        ("curtains", K::Curtains),
        ("wind", K::Wind),
        ("prestige", K::Prestige),
        ("fracture", K::Fracture),
        ("crush", K::Crush),
        ("peelOff", K::PeelOff),
        ("pageCurlSingle", K::PageCurlSingle),
        ("pageCurlDouble", K::PageCurlDouble),
        ("airplane", K::Airplane),
        ("origami", K::Origami),
        ("morph", K::Morph),
    ]
};

impl TransitionKind {
    /// Every kind a file can name.
    pub(crate) fn all() -> impl Iterator<Item = TransitionKind> {
        NAMES.iter().map(|&(_, kind)| kind)
    }

    /// The kind's name as the file's element or preset spells it, `none` for
    /// no transition and `unknown` for one this build does not know.
    pub fn name(self) -> &'static str {
        match NAMES.iter().find(|&&(_, kind)| kind == self) {
            Some(&(name, _)) => name,
            None if self == TransitionKind::None => "none",
            None => "unknown",
        }
    }
}

/// What a Morph carries from place to place (`p159:morph`'s `option`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MorphBy {
    /// Each object whole, its text with it.
    #[default]
    Object,
    /// Objects, and within their text each word.
    Word,
    /// Objects, and within their text each letter.
    Character,
}

/// How a slide arrives.
#[derive(Debug, Clone, PartialEq)]
pub struct Transition {
    pub kind: TransitionKind,
    /// Milliseconds; 0 for none.
    pub duration: f64,
    /// Whether a click moves on from the slide.
    pub on_click: bool,
    /// Milliseconds after which the show moves on by itself.
    pub after: Option<f64>,
    /// `dir`: `l`, `u`, `rd`, `in`, `horz` and the like; empty where unwritten.
    pub direction: String,
    /// `orient` of a split or doors: `horz` or `vert`.
    pub orientation: String,
    /// `pattern` of glitter or shred.
    pub pattern: String,
    /// `spokes` of a wheel.
    pub spokes: u32,
    /// `thruBlk` of a cut, fade or reveal.
    pub through_black: bool,
    /// `isContent` and `isInverted` of a prism.
    pub content_only: bool,
    pub inverted: bool,
    /// `invX` of a `p15` preset.
    pub mirrored: bool,
    /// What a Morph matches.
    pub morph_by: MorphBy,
}

impl Default for Transition {
    fn default() -> Self {
        Transition {
            kind: TransitionKind::None,
            duration: 0.0,
            on_click: true,
            after: None,
            direction: String::new(),
            orientation: String::new(),
            pattern: String::new(),
            spokes: 4,
            through_black: false,
            content_only: false,
            inverted: false,
            mirrored: false,
            morph_by: MorphBy::Object,
        }
    }
}

/// The elements inside `node`, taking the newer choice of any
/// `mc:AlternateContent` among them.
fn elements(doc: &XmlDoc, node: NodeId) -> Vec<NodeId> {
    let mut found = Vec::new();
    for child in doc.children(node) {
        if xml::local(doc, child) == "AlternateContent" {
            if let Some(choice) = doc.children(child).next() {
                found.extend(elements(doc, choice));
            }
        } else {
            found.push(child);
        }
    }
    found
}

/// Reads the `p:transition` of a slide.
fn read(doc: &XmlDoc) -> Transition {
    let mut transition = Transition::default();
    let Some(node) = elements(doc, doc.root())
        .into_iter()
        .find(|&c| xml::local(doc, c) == "transition")
    else {
        return transition;
    };
    // `p14:dur` is the only attribute of that name, whatever its namespace.
    let written = doc
        .attr(
            node,
            Some("http://schemas.microsoft.com/office/powerpoint/2010/main"),
            "dur",
        )
        .or_else(|| xml::attr(doc, node, "dur"))
        .and_then(|v| v.parse::<f64>().ok())
        .filter(|v| v.is_finite() && *v >= 0.0);
    transition.duration = written.unwrap_or(match xml::attr(doc, node, "spd") {
        Some("slow") => SLOW,
        Some("med") => MEDIUM,
        _ => FAST,
    });
    transition.on_click = xml::flag(doc, node, "advClick") != Some(false);
    transition.after = xml::number(doc, node, "advTm");
    let effect = elements(doc, node)
        .into_iter()
        .find(|&c| !matches!(xml::local(doc, c), "sndAc" | "extLst"));
    let Some(effect) = effect else {
        transition.duration = 0.0;
        return transition;
    };
    let preset = xml::local(doc, effect) == "prstTrans";
    let name = if preset {
        xml::attr(doc, effect, "prst").unwrap_or_default()
    } else {
        xml::local(doc, effect)
    };
    transition.kind = NAMES
        .iter()
        .find(|(n, _)| *n == name)
        .map_or(TransitionKind::Unknown, |&(_, kind)| kind);
    let text = |name| xml::attr(doc, effect, name).unwrap_or_default().to_owned();
    let flag = |name| xml::flag(doc, effect, name) == Some(true);
    transition.direction = text("dir");
    transition.orientation = text("orient");
    transition.pattern = text("pattern");
    transition.spokes = xml::number(doc, effect, "spokes").unwrap_or(transition.spokes);
    transition.through_black = flag("thruBlk");
    transition.content_only = flag("isContent");
    transition.inverted = flag("isInverted");
    transition.mirrored = flag("invX");
    transition.morph_by = match xml::attr(doc, effect, "option") {
        Some("byWord") => MorphBy::Word,
        Some("byChar") => MorphBy::Character,
        _ => MorphBy::Object,
    };
    transition
}

impl Deck {
    /// How the show arrives at a slide.
    pub fn transition(&self, id: SlideId) -> Result<Transition, PptxError> {
        let part = self.part(self.slide_part(id)?)?;
        Ok(read(&part.doc))
    }
}
