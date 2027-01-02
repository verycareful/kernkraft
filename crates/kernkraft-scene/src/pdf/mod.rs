// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Drawn pages written as a PDF (ISO 32000-1): shapes as paths, letters as
//! text in the fonts they are drawn in, and only what PDF has no way to say
//! (a shadow, a blur) as pictures at 300 dots an inch. Pages are tagged in
//! the order their objects are given (14.8), with an outline and links.

mod content;
mod draw;
mod paint;
mod picture;
mod picture_of_page;
mod text;

use kernkraft_fs::Progress;
use kernkraft_pdf::doc::{ObjectBuilder, OpenOptions, StreamEncoding};
use kernkraft_pdf::file::ReadLimits;
use kernkraft_pdf::syntax::{Name, Object, ObjectId, Value};
use kernkraft_pdf::write::{compact, WriteOptions};
use kernkraft_pdf::{new_document, PageSize};

use crate::geometry::{Rect, Transform};
use crate::painter::Painter;
use crate::scene::Step;
use crate::SceneError;

pub use picture_of_page::{encode_picture, PictureFormat};

use content::{parsed, text_string, Content};
use draw::Writer;

/// How the blank document the pages are written into is opened: a catalog,
/// a page tree and the pages, so little is needed.
const BLANK: OpenOptions = OpenOptions {
    limits: ReadLimits {
        max_object_elements: 1 << 24,
        max_xref_entries: 1 << 24,
        max_object_stream_bytes: 1 << 26,
    },
    cached_objects: 64,
    cached_object_streams: 4,
    max_diagnostics: 1,
    memory_open_limit: 0,
};

/// What is written.
#[derive(Clone, Default)]
pub struct PdfDocument {
    pub pages: Vec<PdfPage>,
    pub title: Option<String>,
    /// The BCP 47 tag of the language the pages are in.
    pub language: Option<String>,
}

/// One page. Places on it are in points from its top left corner.
#[derive(Clone, Default)]
pub struct PdfPage {
    pub width: f64,
    pub height: f64,
    /// From the back to the front, which is also the order they are read in.
    pub objects: Vec<PdfObject>,
    pub links: Vec<PdfLink>,
    /// The page's name in the outline; none leaves it out.
    pub bookmark: Option<String>,
}

/// Steps drawn as one thing.
#[derive(Clone)]
pub struct PdfObject {
    pub steps: Vec<Step>,
    /// From the steps' space to the page.
    pub place: Transform,
    /// The part of the page outside which nothing of it shows.
    pub clip: Option<Rect>,
    pub tag: PdfTag,
}

/// What an object is to someone who cannot see it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PdfTag {
    Text,
    /// A figure, with the text that stands for it.
    Figure(String),
    /// Decoration, which is not read out.
    Artifact,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PdfLink {
    pub area: Rect,
    pub target: PdfTarget,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PdfTarget {
    /// A web or mail address.
    Address(String),
    /// A page of this document, counted from 0.
    Page(usize),
}

/// The bytes of `document` as a PDF. `progress` counts pages; `painter`
/// draws what becomes a picture.
pub fn write_pdf(
    document: &PdfDocument,
    painter: &mut Painter,
    progress: &dyn Progress,
) -> Result<Vec<u8>, SceneError> {
    let first = document.pages.first().ok_or(SceneError::BadGeometry)?;
    let count = u32::try_from(document.pages.len()).map_err(|_| SceneError::TooLarge)?;
    let size = PageSize::new(first.width, first.height)?;
    let blank = new_document(size, count, &BLANK)?;
    let mut builder = ObjectBuilder::new(&blank);
    let resources = builder.reserve()?;
    let mut writer = Writer::new(builder, painter, progress, resources);

    // The blank document numbers its catalog 1, its page tree 2 and its
    // pages from 3.
    let page_ids: Vec<ObjectId> = (0..count).map(|n| numbered(3 + n)).collect();
    let tree = writer.builder.reserve()?;
    let root = writer.builder.reserve()?;

    let mut sections = Vec::new();
    let mut parents = String::new();
    for (index, page) in document.pages.iter().enumerate() {
        if progress.is_cancelled() {
            return Err(SceneError::Cancelled);
        }
        progress.report(index as u64, u64::from(count), "pages");
        let page_id = page_ids[index];
        let section = writer.builder.reserve()?;
        let (content, elements) = page_content(&mut writer, page, page_id, section)?;
        let content = writer.stream("<< >>", content.finish())?;
        let mut links = String::new();
        for link in &page.links {
            let id = writer.link(link, page.height, &page_ids)?;
            links.push_str(&reference(id));
        }
        writer.set(
            page_id,
            &format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] /Resources {} /Contents {} \
                 /Annots [{links}] /StructParents {index} /Tabs /S \
                 /Group << /S /Transparency /CS /DeviceRGB >> >>",
                number(page.width)?,
                number(page.height)?,
                reference(resources),
                reference(content),
            ),
        )?;
        let kids: String = elements.iter().copied().map(reference).collect();
        writer.set(
            section,
            &format!(
                "<< /Type /StructElem /S /Sect /P {} /K [{kids}] >>",
                reference(tree)
            ),
        )?;
        sections.push(section);
        parents.push_str(&format!("{index} [{kids}] "));
    }

    let kids: String = sections.iter().copied().map(reference).collect();
    writer.set(
        tree,
        &format!(
            "<< /Type /StructElem /S /Document /P {} /K [{kids}] >>",
            reference(root)
        ),
    )?;
    writer.set(
        root,
        &format!(
            "<< /Type /StructTreeRoot /K [{}] /ParentTree << /Nums [{parents}] >> \
             /ParentTreeNextKey {count} >>",
            reference(tree)
        ),
    )?;
    let outlines = outline(&mut writer, &document.pages, &page_ids)?;
    let language = match &document.language {
        Some(tag) => format!("/Lang {}", text_string(tag)),
        None => String::new(),
    };
    let shown = if document.title.is_some() {
        "/ViewerPreferences << /DisplayDocTitle true >>"
    } else {
        ""
    };
    writer.set(
        numbered(1),
        &format!(
            "<< /Type /Catalog /Pages 2 0 R /StructTreeRoot {} /MarkInfo << /Marked true >> \
             {outlines} {language} {shown} >>",
            reference(root)
        ),
    )?;
    if let Some(title) = &document.title {
        let id = writer.object(&format!("<< /Title {} >>", text_string(title)))?;
        writer
            .builder
            .set_trailer(Name::new(&b"Info"[..]), Some(parsed(&reference(id))?));
    }
    writer.finish_resources()?;

    let written = blank.apply(writer.builder.finish())?;
    let options = WriteOptions { seed: seed() };
    Ok(compact(&written, &options, progress)?)
}

/// The content of a page, and the structure elements it marks, in the order
/// of their ids in it.
fn page_content(
    writer: &mut Writer<'_>,
    page: &PdfPage,
    page_id: ObjectId,
    section: ObjectId,
) -> Result<(Content, Vec<ObjectId>), SceneError> {
    let mut out = Content::new();
    // Page space runs upwards from the bottom left; drawings run downwards
    // from the top left.
    out.op(&[1.0, 0.0, 0.0, -1.0, 0.0, page.height], "cm")?;
    let mut elements = Vec::new();
    for object in &page.objects {
        if writer.progress.is_cancelled() {
            return Err(SceneError::Cancelled);
        }
        match &object.tag {
            PdfTag::Artifact => {
                out.named("Artifact", "BMC")?;
            }
            tag => {
                let (kind, alt) = match tag {
                    PdfTag::Figure(alt) => ("Figure", format!("/Alt {}", text_string(alt))),
                    _ => ("P", String::new()),
                };
                let mcid = elements.len();
                out.marked(kind, &format!("<< /MCID {mcid} >>"))?;
                let element = writer.object(&format!(
                    "<< /Type /StructElem /S /{kind} /P {} /Pg {} /K {mcid} {alt} >>",
                    reference(section),
                    reference(page_id),
                ))?;
                elements.push(element);
            }
        }
        out.save()?;
        if let Some(clip) = object.clip {
            out.op(&[clip.x, clip.y, clip.width, clip.height], "re")?;
            out.op(&[], "W")?;
            out.op(&[], "n")?;
        }
        out.transform(&object.place)?;
        writer.steps(&mut out, &object.steps, &object.place)?;
        out.restore()?;
        out.op(&[], "EMC")?;
    }
    Ok((out, elements))
}

/// The catalog's entry for the outline, empty where no page has a name.
fn outline(
    writer: &mut Writer<'_>,
    pages: &[PdfPage],
    page_ids: &[ObjectId],
) -> Result<String, SceneError> {
    let named: Vec<(&str, ObjectId)> = pages
        .iter()
        .zip(page_ids)
        .filter_map(|(page, &id)| Some((page.bookmark.as_deref()?, id)))
        .collect();
    if named.is_empty() {
        return Ok(String::new());
    }
    let root = writer.builder.reserve()?;
    let mut items = Vec::with_capacity(named.len());
    for _ in &named {
        items.push(writer.builder.reserve()?);
    }
    for (place, (title, page)) in named.iter().enumerate() {
        let mut links = String::new();
        if let Some(&before) = place.checked_sub(1).and_then(|p| items.get(p)) {
            links.push_str(&format!("/Prev {}", reference(before)));
        }
        if let Some(&after) = items.get(place + 1) {
            links.push_str(&format!("/Next {}", reference(after)));
        }
        writer.set(
            items[place],
            &format!(
                "<< /Title {} /Parent {} /Dest [{} /Fit] {links} >>",
                text_string(title),
                reference(root),
                reference(*page),
            ),
        )?;
    }
    writer.set(
        root,
        &format!(
            "<< /Type /Outlines /First {} /Last {} /Count {} >>",
            reference(items[0]),
            reference(items[items.len() - 1]),
            items.len()
        ),
    )?;
    Ok(format!("/Outlines {}", reference(root)))
}

fn numbered(number: u32) -> ObjectId {
    ObjectId {
        number,
        generation: 0,
    }
}

fn reference(id: ObjectId) -> String {
    format!("{} {} R ", id.number, id.generation)
}

/// A number as PDF writes one, which has no exponent.
fn number(value: f64) -> Result<String, SceneError> {
    if !value.is_finite() {
        return Err(SceneError::BadGeometry);
    }
    Ok(content::decimal(value))
}

/// What the file's identifier is made from: one export from another is all
/// it has to tell apart, as nothing is encrypted.
fn seed() -> [u8; 32] {
    let since = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let mut seed = [0; 32];
    seed[..16].copy_from_slice(&since.as_nanos().to_le_bytes());
    seed
}

impl Writer<'_> {
    fn object(&mut self, text: &str) -> Result<ObjectId, SceneError> {
        Ok(self.builder.add(parsed(text)?)?)
    }

    fn set(&mut self, id: ObjectId, text: &str) -> Result<(), SceneError> {
        self.builder.set(id, parsed(text)?);
        Ok(())
    }

    /// A stream with the entries `dictionary` gives, deflated.
    fn stream(&mut self, dictionary: &str, data: Vec<u8>) -> Result<ObjectId, SceneError> {
        let object: Object = parsed(dictionary)?;
        let Value::Dictionary(dictionary) = object.value() else {
            return Err(SceneError::BadGeometry);
        };
        Ok(self
            .builder
            .add_stream(dictionary.clone(), data, StreamEncoding::Flate)?)
    }

    fn link(
        &mut self,
        link: &PdfLink,
        height: f64,
        pages: &[ObjectId],
    ) -> Result<ObjectId, SceneError> {
        let to = match &link.target {
            PdfTarget::Address(address) => {
                let hex: String = address.bytes().map(|b| format!("{b:02X}")).collect();
                format!("/A << /S /URI /URI <{hex}> >>")
            }
            PdfTarget::Page(page) => {
                let page = pages.get(*page).ok_or(SceneError::BadGeometry)?;
                format!("/Dest [{} /Fit]", reference(*page))
            }
        };
        let area = link.area;
        self.object(&format!(
            "<< /Type /Annot /Subtype /Link /Rect [{} {} {} {}] /Border [0 0 0] /F 4 {to} >>",
            number(area.x)?,
            number(height - area.y - area.height)?,
            number(area.x + area.width)?,
            number(height - area.y)?,
        ))
    }
}
