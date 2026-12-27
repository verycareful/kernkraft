// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Audio and video put on a slide as PowerPoint writes them: a picture whose
//! `a:videoFile` or `a:audioFile` and `p14:media` name the embedded part
//! (MS-PPTX 2.3.3), played by a click on it until changed.

use std::io::Cursor;

use image::{ImageFormat, Rgba, RgbaImage};
use kernkraft_opc::{NodeId, Target, XmlDoc};
use kernkraft_scene::Rect;

use super::slides::escape;
use super::timing::{build, change_media, under};
use super::timing_types::{MediaChange, NewCaption};
use super::{Changed, Drafts, EditSession};
use crate::clips;
use crate::deck::Part;
use crate::{xml, ClipStart, PptxError, SlideId};

/// The formats taken, by extension: the content type and whether video.
const FORMATS: [(&str, &str, bool); 13] = [
    ("mp4", "video/mp4", true),
    ("m4v", "video/mp4", true),
    ("mov", "video/quicktime", true),
    ("wmv", "video/x-ms-wmv", true),
    ("avi", "video/x-msvideo", true),
    ("webm", "video/webm", true),
    ("mkv", "video/x-matroska", true),
    ("mp3", "audio/mpeg", false),
    ("wav", "audio/wav", false),
    ("m4a", "audio/mp4", false),
    ("aac", "audio/aac", false),
    ("wma", "audio/x-ms-wma", false),
    ("ogg", "audio/ogg", false),
];

/// The relationship of an embedded clip that `p14:media` names.
const MEDIA_2007: &str = "http://schemas.microsoft.com/office/2007/relationships/media";

/// The side in pixels and the shade of the picture shown for a clip given
/// none.
/// Captions as PowerPoint writes them: a WebVTT part, listed in the
/// `p14:media` extension of this URI (MS-PPTX 2017/3).
const TRACK_REL: &str = "http://schemas.microsoft.com/office/2017/04/relationships/track";
const TRACKS_URI: &str = "{3AFAAA56-56D3-431D-BCD4-E75A35582382}";
const P14: &str = "http://schemas.microsoft.com/office/powerpoint/2010/main";
const P173: &str = "http://schemas.microsoft.com/office/powerpoint/2017/3/main";
const WEBVTT: &[u8] = b"WEBVTT";
const BOM: &[u8] = b"\xEF\xBB\xBF";

/// Whether the file opens as WebVTT does.
fn is_webvtt(data: &[u8]) -> bool {
    let text = data.strip_prefix(BOM).unwrap_or(data);
    text.strip_prefix(WEBVTT)
        .is_some_and(|rest| matches!(rest.first(), None | Some(b' ' | b'\t' | b'\r' | b'\n')))
}

const BLANK_SIDE: u32 = 16;
const BLANK: Rgba<u8> = Rgba([64, 64, 64, 255]);

fn blank_poster() -> Result<Vec<u8>, PptxError> {
    let mut bytes = Cursor::new(Vec::new());
    RgbaImage::from_pixel(BLANK_SIDE, BLANK_SIDE, BLANK)
        .write_to(&mut bytes, ImageFormat::Png)
        .map_err(|e| PptxError::Unsupported(e.to_string()))?;
    Ok(bytes.into_inner())
}

const EMU_PER_POINT: f64 = 12_700.0;

fn emu(points: f64) -> i64 {
    (points * EMU_PER_POINT).round() as i64
}

impl EditSession {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn insert_media(
        &mut self,
        drafts: &mut Drafts,
        changed: &mut Changed,
        slide: SlideId,
        data: &[u8],
        extension: &str,
        poster: Option<&[u8]>,
        at: Rect,
    ) -> Result<(), PptxError> {
        let extension = extension.to_ascii_lowercase();
        let &(_, content_type, video) = FORMATS
            .iter()
            .find(|f| f.0 == extension)
            .ok_or_else(|| PptxError::Unsupported(format!("a .{extension} clip")))?;
        let media = self
            .deck
            .add_part("media", data, &extension, content_type)?;
        let poster = match poster {
            Some(picture) => self.keep_picture(picture)?,
            None => self.deck.add_media(&blank_poster()?, "png", "image/png")?,
        };
        let name = self.deck.slide_part(slide)?.clone();
        let part = self.draft_part(drafts, &name)?;
        let base = super::RELATIONSHIPS[usize::from(xml::is_strict(&part.doc))];
        let kind = if video { "video" } else { "audio" };
        let embed = super::relate(part, MEDIA_2007.to_owned(), Target::Part(media.clone()));
        let link = super::relate(part, format!("{base}/{kind}"), Target::Part(media));
        let image = super::relate(part, format!("{base}/image"), Target::Part(poster));
        let mut made = 0;
        self.on_tree(drafts, changed, slide, |tree| {
            let (id, name) = tree.next(if video { "Video" } else { "Audio" });
            let node = tree.build_one(&format!(
                "<p:pic><p:nvPicPr><p:cNvPr id=\"{id}\" name=\"{name}\"><a:hlinkClick r:id=\"\" action=\"ppaction://media\"/></p:cNvPr>\
                 <p:cNvPicPr><a:picLocks noChangeAspect=\"1\"/></p:cNvPicPr><p:nvPr><a:{kind}File r:link=\"{link}\"/>\
                 <p:extLst><p:ext uri=\"{{DAA4B4D4-6D71-4841-9C94-3DE7FCFB9230}}\">\
                 <p14:media xmlns:p14=\"http://schemas.microsoft.com/office/powerpoint/2010/main\" r:embed=\"{embed}\"/>\
                 </p:ext></p:extLst></p:nvPr></p:nvPicPr>\
                 <p:blipFill><a:blip r:embed=\"{image}\"/><a:stretch><a:fillRect/></a:stretch></p:blipFill>\
                 <p:spPr><a:xfrm><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr></p:pic>",
                emu(at.x),
                emu(at.y),
                emu(at.width),
                emu(at.height)
            ))?;
            let end = tree
                .doc
                .children(tree.root)
                .position(|c| xml::local(tree.doc, c) == "extLst")
                .unwrap_or_else(|| tree.doc.children(tree.root).count());
            tree.doc.insert(tree.root, end, node)?;
            made = id;
            Ok(vec![id])
        })?;
        let start = MediaChange {
            start: Some(ClipStart::WhenClicked),
            ..MediaChange::default()
        };
        change_media(&mut self.draft_part(drafts, &name)?.doc, made, &start)?;
        changed.shapes.push(made);
        Ok(())
    }

    pub(super) fn set_media(
        &mut self,
        drafts: &mut Drafts,
        changed: &mut Changed,
        slide: SlideId,
        shape: u32,
        change: &MediaChange,
    ) -> Result<(), PptxError> {
        if change
            .caption
            .as_ref()
            .is_some_and(|c| !is_webvtt(&c.track))
        {
            return Err(PptxError::Unsupported(
                "a caption file that is not WebVTT".to_owned(),
            ));
        }
        let name = self.deck.slide_part(slide)?.clone();
        change_media(&mut self.draft_part(drafts, &name)?.doc, shape, change)?;
        if change.remove_captions {
            remove_captions(self.draft_part(drafts, &name)?, shape)?;
        }
        if let Some(caption) = &change.caption {
            let track = self
                .deck
                .add_part("track", &caption.track, "vtt", "text/vtt")?;
            let part = self.draft_part(drafts, &name)?;
            let id = super::relate(part, TRACK_REL.to_owned(), Target::Part(track));
            list_caption(&mut part.doc, shape, caption, &id)?;
        }
        if let Some(poster) = &change.poster {
            let poster = self.keep_picture(poster)?;
            let part = self.draft_part(drafts, &name)?;
            let base = super::RELATIONSHIPS[usize::from(xml::is_strict(&part.doc))];
            let image = super::relate(part, format!("{base}/image"), Target::Part(poster));
            let doc = &mut part.doc;
            let settings = clips::pictures(doc)
                .into_iter()
                .find(|p| p.shape == shape)
                .ok_or(PptxError::NoShape(shape))?
                .settings;
            let blip = doc
                .children(doc.root())
                .flat_map(|c| super::timing::under(doc, c))
                .filter(|&n| xml::local(doc, n) == "pic")
                .find(|&n| super::timing::under(doc, n).contains(&settings))
                .and_then(|pic| {
                    super::timing::under(doc, pic)
                        .into_iter()
                        .find(|&n| xml::local(doc, n) == "blip")
                })
                .ok_or(PptxError::BadPosition)?;
            let namespace = base;
            doc.set_attr(
                blip,
                kernkraft_opc::Name {
                    namespace: Some(namespace),
                    prefix: "r",
                    local: "embed",
                },
                &image,
            )?;
        }
        changed.slides.push(slide);
        Ok(())
    }
}

/// The `p14:media` of the clip `shape` shows.
fn media_of(doc: &XmlDoc, shape: u32) -> Result<NodeId, PptxError> {
    let picture = clips::pictures(doc)
        .into_iter()
        .find(|p| p.shape == shape)
        .ok_or(PptxError::NoShape(shape))?;
    under(doc, picture.settings)
        .into_iter()
        .find(|&n| xml::local(doc, n) == "media")
        .ok_or_else(|| {
            PptxError::Unsupported("a clip with no p14:media takes no captions".to_owned())
        })
}

/// The child of that local name, whatever its namespace: `p14`'s own list.
fn named_child(doc: &XmlDoc, node: NodeId, name: &str) -> Option<NodeId> {
    doc.children(node).find(|&c| xml::local(doc, c) == name)
}

/// The `p14:extLst` of `media`, the extension in it that lists captions, and
/// that list's `p173:trackLst`.
fn caption_list(doc: &XmlDoc, media: NodeId) -> Option<(NodeId, NodeId, NodeId)> {
    let extensions = named_child(doc, media, "extLst")?;
    let (extension, list) = doc.children(extensions).find_map(|extension| {
        under(doc, extension)
            .into_iter()
            .find(|&n| xml::local(doc, n) == "trackLst")
            .map(|list| (extension, list))
    })?;
    Some((extensions, extension, list))
}

/// Writes a track into the clip's list, making the list if there is none.
fn list_caption(
    doc: &mut XmlDoc,
    shape: u32,
    caption: &NewCaption,
    relationship: &str,
) -> Result<(), PptxError> {
    let media = media_of(doc, shape)?;
    if caption_list(doc, media).is_none() {
        let extensions = match named_child(doc, media, "extLst") {
            Some(found) => found,
            None => {
                let made = build(doc, &format!("<p14:extLst xmlns:p14=\"{P14}\"/>"))?;
                let end = doc.children(media).count();
                doc.insert(media, end, made)?;
                made
            }
        };
        let extension = build(
            doc,
            &format!(
                "<p:ext uri=\"{TRACKS_URI}\"><p173:tracksInfo xmlns:p173=\"{P173}\" \
                 displayLoc=\"media\"><p173:trackLst/></p173:tracksInfo></p:ext>"
            ),
        )?;
        let end = doc.children(extensions).count();
        doc.insert(extensions, end, extension)?;
    }
    let (_, _, list) = caption_list(doc, media).ok_or(PptxError::BadPosition)?;
    let track = build(
        doc,
        &format!(
            "<p173:track xmlns:p173=\"{P173}\" id=\"{}\" label=\"{}\" lang=\"{}\" r:embed=\"{relationship}\"/>",
            super::guid(),
            escape(&caption.label),
            escape(&caption.language),
        ),
    )?;
    let end = doc.children(list).count();
    doc.insert(list, end, track)?;
    Ok(())
}

/// Takes the clip's caption list away, and the relationships only it used.
fn remove_captions(part: &mut Part, shape: u32) -> Result<(), PptxError> {
    let media = media_of(&part.doc, shape)?;
    let Some((extensions, extension, list)) = caption_list(&part.doc, media) else {
        return Ok(());
    };
    let dropped: Vec<String> = part
        .doc
        .children(list)
        .filter_map(|track| xml::related(&part.doc, track, "embed").map(str::to_owned))
        .collect();
    part.doc.remove(extension)?;
    if part.doc.children(extensions).next().is_none() {
        part.doc.remove(extensions)?;
    }
    let held: Vec<String> = under(&part.doc, part.doc.root())
        .into_iter()
        .filter_map(|n| xml::related(&part.doc, n, "embed").map(str::to_owned))
        .collect();
    part.rels
        .retain(|r| r.kind != TRACK_REL || !dropped.contains(&r.id) || held.contains(&r.id));
    Ok(())
}
