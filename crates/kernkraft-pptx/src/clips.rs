// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The audio and video of a slide: a picture whose `a:audioFile`,
//! `a:videoFile` or `p14:media` (MS-PPTX 2.3.3) names a part of the deck or a
//! file outside it, the captions of MS-PPTX's 2017/3 extension, and how the
//! timing plays it (ECMA-376 Part 1, 19.5.2 and 19.5.94). A file outside the
//! deck is named and never opened.

use std::collections::HashMap;
use std::sync::Arc;

use kernkraft_opc::{NodeId, PartName, Target, XmlDoc};

use crate::deck::Part;
use crate::{xml, Deck, PptxError, SlideId};

/// `ST_PositiveFixedPercentage` in thousandths of a percent.
const PERCENT: f64 = 100_000.0;
/// The volume a media node has where it says none (19.5.29, `vol`).
const VOLUME: f64 = 50_000.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipKind {
    Audio,
    Video,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClipSource {
    Embedded { content_type: String, size: u64 },
    Linked(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ClipStart {
    /// By a click on it, or by the user's controls.
    WhenClicked,
    /// By its click among the slide's animations.
    InClickSequence,
    /// With or after what comes before it.
    Automatically,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caption {
    pub label: String,
    pub language: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MediaClip {
    pub shape: u32,
    pub name: String,
    pub kind: ClipKind,
    pub source: ClipSource,
    /// Milliseconds cut from the start and from the end.
    pub trim_start: f64,
    pub trim_end: f64,
    /// Milliseconds.
    pub fade_in: f64,
    pub fade_out: f64,
    /// From 0 to 1.
    pub volume: f64,
    pub mute: bool,
    pub start: ClipStart,
    pub looping: bool,
    /// Slides it plays through, 1 for its own alone.
    pub across_slides: u32,
    pub hide_when_stopped: bool,
    pub full_screen: bool,
    pub captions: Vec<Caption>,
}

/// Every element at or under `node`, in document order.
fn walk(doc: &XmlDoc, node: NodeId, out: &mut Vec<NodeId>) {
    out.push(node);
    for child in doc.children(node) {
        walk(doc, child, out);
    }
}

fn under(doc: &XmlDoc, node: NodeId) -> Vec<NodeId> {
    let mut out = Vec::new();
    walk(doc, node, &mut out);
    out
}

fn named(doc: &XmlDoc, node: NodeId, name: &str) -> Option<NodeId> {
    under(doc, node)
        .into_iter()
        .find(|&n| xml::local(doc, n) == name)
}

const FILES: [(&str, ClipKind); 4] = [
    ("videoFile", ClipKind::Video),
    ("quickTimeFile", ClipKind::Video),
    ("audioFile", ClipKind::Audio),
    ("wavAudioFile", ClipKind::Audio),
];

/// A media picture: its shape, name and the elements that say what it plays.
pub(crate) struct Picture {
    pub shape: u32,
    name: String,
    pub kind: ClipKind,
    /// The `nvPr` element.
    pub settings: NodeId,
    pub file: NodeId,
}

pub(crate) fn pictures(doc: &XmlDoc) -> Vec<Picture> {
    under(doc, doc.root())
        .into_iter()
        .filter(|&n| xml::local(doc, n) == "nvPicPr")
        .filter_map(|n| {
            let identity = xml::child(doc, n, "cNvPr")?;
            let settings = xml::child(doc, n, "nvPr")?;
            let (file, kind) = doc.children(settings).find_map(|c| {
                FILES
                    .iter()
                    .find(|&&(name, _)| name == xml::local(doc, c))
                    .map(|&(_, kind)| (c, kind))
            })?;
            Some(Picture {
                shape: xml::number(doc, identity, "id")?,
                name: xml::attr(doc, identity, "name")
                    .unwrap_or_default()
                    .to_owned(),
                kind,
                settings,
                file,
            })
        })
        .collect()
}

/// What a relationship of `part` points at.
fn target<'a>(part: &'a Part, id: &str) -> Option<&'a Target> {
    part.rels.iter().find(|r| r.id == id).map(|r| &r.target)
}

/// Where the media of `picture` is: the link where one is written, else what
/// is embedded, of the `p14:media` before the file element.
fn source<'a>(part: &'a Part, picture: &Picture) -> Option<&'a Target> {
    let doc = &part.doc;
    let media = named(doc, picture.settings, "media");
    let ids = [
        media.and_then(|m| xml::related(doc, m, "link")),
        media.and_then(|m| xml::related(doc, m, "embed")),
        xml::related(doc, picture.file, "link"),
        xml::related(doc, picture.file, "embed"),
    ];
    ids.into_iter().flatten().find_map(|id| target(part, id))
}

/// The captions of `picture`, each with where it is.
fn tracks<'a>(part: &'a Part, picture: &Picture) -> Vec<(Caption, Option<&'a Target>)> {
    let doc = &part.doc;
    let Some(info) = named(doc, picture.settings, "tracksInfo") else {
        return Vec::new();
    };
    under(doc, info)
        .into_iter()
        .filter(|&n| xml::local(doc, n) == "track")
        .map(|n| {
            let caption = Caption {
                label: xml::attr(doc, n, "label").unwrap_or_default().to_owned(),
                language: xml::attr(doc, n, "lang").unwrap_or_default().to_owned(),
            };
            let at = xml::related(doc, n, "link")
                .or_else(|| xml::related(doc, n, "embed"))
                .and_then(|id| target(part, id));
            (caption, at)
        })
        .collect()
}

/// The `cMediaNode` of each shape that plays, and the element around it: the
/// first of each shape.
fn nodes(doc: &XmlDoc) -> HashMap<u32, (NodeId, NodeId)> {
    let mut found = HashMap::new();
    for outer in under(doc, doc.root()) {
        if !matches!(xml::local(doc, outer), "video" | "audio") {
            continue;
        }
        let Some(inner) = xml::child(doc, outer, "cMediaNode") else {
            continue;
        };
        let shape = named(doc, inner, "spTgt").and_then(|t| xml::number::<u32>(doc, t, "spid"));
        if let Some(shape) = shape {
            found.entry(shape).or_insert((outer, inner));
        }
    }
    found
}

/// The `cMediaNode` that plays `shape`, and the element around it.
pub(crate) fn node(doc: &XmlDoc, shape: u32) -> Option<(NodeId, NodeId)> {
    nodes(doc).remove(&shape)
}

/// How the first `playFrom` command of each shape under `at` starts it: under
/// an interactive sequence by a click on it, else as the effect holding the
/// command says.
fn starts(
    doc: &XmlDoc,
    at: NodeId,
    interactive: bool,
    kind: &str,
    found: &mut HashMap<u32, ClipStart>,
) {
    let mut interactive = interactive;
    let mut kind = kind;
    if xml::local(doc, at) == "cTn" {
        match xml::attr(doc, at, "nodeType") {
            Some("interactiveSeq") => interactive = true,
            Some(effect @ ("clickEffect" | "withEffect" | "afterEffect")) => kind = effect,
            _ => {}
        }
    }
    let plays = xml::local(doc, at) == "cmd"
        && xml::attr(doc, at, "cmd").is_some_and(|c| c.starts_with("playFrom"));
    let shape = plays
        .then(|| named(doc, at, "spTgt"))
        .flatten()
        .and_then(|t| xml::number::<u32>(doc, t, "spid"));
    if let Some(shape) = shape {
        found.entry(shape).or_insert(match kind {
            _ if interactive => ClipStart::WhenClicked,
            "clickEffect" => ClipStart::InClickSequence,
            _ => ClipStart::Automatically,
        });
    }
    // A cTn's own attributes hold for the elements beside its children.
    for child in doc.children(at) {
        starts(doc, child, interactive, kind, found);
    }
}

fn number(doc: &XmlDoc, node: Option<NodeId>, name: &str) -> f64 {
    node.and_then(|n| xml::number(doc, n, name)).unwrap_or(0.0)
}

impl Deck {
    /// The audio and video of a slide, those inside groups included.
    pub fn media(&self, id: SlideId) -> Result<Vec<MediaClip>, PptxError> {
        let part = self.part(self.slide_part(id)?)?;
        let doc = &part.doc;
        let mut found = Vec::new();
        let playing_nodes = nodes(doc);
        let mut start_of = HashMap::new();
        starts(doc, doc.root(), false, "", &mut start_of);
        for picture in pictures(doc) {
            let source = match source(&part, &picture) {
                Some(Target::Part(name)) => ClipSource::Embedded {
                    content_type: self
                        .package
                        .content_type(name)
                        .unwrap_or_default()
                        .to_owned(),
                    size: self.package.part_size(name).unwrap_or(0),
                },
                Some(Target::External(address) | Target::Broken(address)) => {
                    ClipSource::Linked(address.clone())
                }
                None => ClipSource::Linked(String::new()),
            };
            let media = named(doc, picture.settings, "media");
            let trim = media.and_then(|m| named(doc, m, "trim"));
            let fade = media.and_then(|m| named(doc, m, "fade"));
            let playing = playing_nodes.get(&picture.shape).copied();
            let settings = playing.map(|(_, inner)| inner);
            let time = settings.and_then(|s| xml::child(doc, s, "cTn"));
            let flag = |name: &str| settings.and_then(|s| xml::flag(doc, s, name));
            found.push(MediaClip {
                shape: picture.shape,
                name: picture.name.clone(),
                kind: picture.kind,
                source,
                trim_start: number(doc, trim, "st"),
                trim_end: number(doc, trim, "end"),
                fade_in: number(doc, fade, "in"),
                fade_out: number(doc, fade, "out"),
                volume: settings
                    .and_then(|s| xml::number(doc, s, "vol"))
                    .unwrap_or(VOLUME)
                    / PERCENT,
                mute: flag("mute").unwrap_or(false),
                start: start_of
                    .get(&picture.shape)
                    .copied()
                    .unwrap_or(ClipStart::WhenClicked),
                looping: time.and_then(|t| xml::attr(doc, t, "repeatCount")) == Some("indefinite"),
                across_slides: settings
                    .and_then(|s| xml::number(doc, s, "numSld"))
                    .unwrap_or(1),
                hide_when_stopped: flag("showWhenStopped") == Some(false),
                full_screen: playing
                    .is_some_and(|(outer, _)| xml::flag(doc, outer, "fullScrn") == Some(true)),
                captions: tracks(&part, &picture).into_iter().map(|t| t.0).collect(),
            });
        }
        Ok(found)
    }

    fn media_picture(&self, id: SlideId, shape: u32) -> Result<(Arc<Part>, Picture), PptxError> {
        let part = self.part(self.slide_part(id)?)?;
        let picture = pictures(&part.doc)
            .into_iter()
            .find(|p| p.shape == shape)
            .ok_or(PptxError::NoShape(shape))?;
        Ok((part, picture))
    }

    /// The bytes of a part of the deck, never of anything outside it.
    fn embedded(&self, found: Option<&Target>) -> Result<PartName, PptxError> {
        match found {
            Some(Target::Part(name)) => Ok(name.clone()),
            _ => Err(PptxError::Unsupported(
                "the file is outside the deck, and is not opened".to_owned(),
            )),
        }
    }

    /// Up to `length` bytes of the media of `shape` from byte `from`, which
    /// must lie within it.
    pub fn media_bytes(
        &mut self,
        id: SlideId,
        shape: u32,
        from: u64,
        length: u64,
    ) -> Result<Vec<u8>, PptxError> {
        let (part, picture) = self.media_picture(id, shape)?;
        let name = self.embedded(source(&part, &picture))?;
        let data = match &self.held {
            Some((held, data)) if *held == name => data.clone(),
            _ => {
                let data: Arc<[u8]> = self.package.part(&name)?.into_owned().into();
                self.held = Some((name, data.clone()));
                data
            }
        };
        let size = data.len() as u64;
        if from >= size {
            return Err(PptxError::BadValue(format!(
                "byte {from} is past the end of the {size} byte file"
            )));
        }
        let to = from.saturating_add(length).min(size);
        // Both are within `data`, whose length is a `usize`.
        Ok(data[from as usize..to as usize].to_vec())
    }

    /// The WebVTT bytes of caption `index` of the media of `shape`.
    pub fn caption_bytes(
        &self,
        id: SlideId,
        shape: u32,
        index: usize,
    ) -> Result<Vec<u8>, PptxError> {
        let (part, picture) = self.media_picture(id, shape)?;
        let found = tracks(&part, &picture)
            .into_iter()
            .nth(index)
            .ok_or_else(|| PptxError::BadValue(format!("there is no caption {index}")))?;
        let name = self.embedded(found.1)?;
        Ok(self.package.part(&name)?.into_owned())
    }
}
