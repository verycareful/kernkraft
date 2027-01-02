// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The deck's package: the presentation, each main master with its theme and
//! the layouts its slides use, the slides and their pictures.

mod comments;
mod geometry;
mod links;
mod look;
mod notes;
mod pictures;
mod placeholder;
mod shapes;
mod table;
mod text;
mod timing;
mod transition;
mod xml;

use std::collections::{BTreeMap, BTreeSet};

use kernkraft_fs::Progress;
use kernkraft_opc::{Limits, Package, PartName, Relationship, Target};
use kernkraft_pptx::{theme_elements, DeckKind, SlideId};

use crate::document::{Document, Listed};
use crate::drawing::{Properties, Shape};
use crate::headers::HeadersFooters;
use crate::sheet::{scheme_slot, Scheme, Sheet};
use crate::style::{ParagraphStyle, TextStyle, LEVELS};
use crate::text::text_type;
use crate::{NotCarried, PptError};

use links::Links;
use placeholder::{DATE_INDEX, FOOTER_INDEX, NUMBER_INDEX};
use shapes::{Aim, Gallery, Relations, Role, Writer};
use text::Fields;
use xml::{emu, escape, NAMESPACES, PROLOG};

const RELATIONSHIP: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const KINDS: &str = "application/vnd.openxmlformats-officedocument.presentationml";
const THEME_TYPE: &str = "application/vnd.openxmlformats-officedocument.theme+xml";
const OVERRIDE_TYPE: &str = "application/vnd.openxmlformats-officedocument.themeOverride+xml";
const MAIN_PART: &str = "/ppt/presentation.xml";

/// The least id of masters and layouts (`ST_SlideMasterId`).
const FIRST_MASTER_ID: u32 = 1 << 31;
/// The ids a slide may have (`ST_SlideId`).
const SLIDE_IDS: std::ops::Range<u32> = 256..FIRST_MASTER_ID;

/// `SlideLayoutType` values of a slide (MS-PPT section 2.13.25).
const TITLE_SLIDE: u32 = 0;

const TREE: &str =
    "<p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>";

/// The colour map every master takes: the scheme's places are named as the
/// theme holds them.
const COLOUR_MAP: &str = "<p:clrMap bg1=\"lt1\" tx1=\"dk1\" bg2=\"lt2\" tx2=\"dk2\" accent1=\"accent1\" \
    accent2=\"accent2\" accent3=\"accent3\" accent4=\"accent4\" accent5=\"accent5\" accent6=\"accent6\" \
    hlink=\"hlink\" folHlink=\"folHlink\"/>";

/// The PowerPoint Document stream's records, read.
pub(crate) struct Source<'a> {
    pub document: Document<'a>,
    /// Each listed master with its records: a main master or a title master.
    pub masters: Vec<(Listed<'a>, Sheet<'a>, bool)>,
    pub slides: Vec<(Listed<'a>, Sheet<'a>)>,
    /// The Pictures stream.
    pub pictures: &'a [u8],
    pub notes_master: Option<Sheet<'a>>,
    /// What stands where there is no notes master, and the text a page
    /// without a slide list entry has.
    pub no_notes_master: Sheet<'a>,
    pub no_text: Listed<'a>,
    /// Each slide's notes page, in the slides' order.
    pub notes: Vec<Option<Sheet<'a>>>,
    /// The macro project's compound file, kept byte for byte.
    pub macros: Option<Vec<u8>>,
}

/// What the shapes of a page take from their master.
#[derive(Default)]
struct Look {
    /// The text styles by type, each level complete.
    styles: Box<[TextStyle; text_type::COUNT]>,
    /// The master's shapes by id, for those that take their look from one.
    shapes: BTreeMap<u32, Properties>,
}

/// Whose look a page takes.
#[derive(Clone, Copy)]
enum LookAt {
    Master(usize),
    Notes,
}

/// A main master as it is written.
struct Master {
    name: String,
    id: u32,
    look: Look,
    scheme: Scheme,
    /// The kinds of date, number and footer it has a place for.
    places: BTreeSet<u8>,
    layouts: Vec<(u32, String)>,
}

/// What a layout is told apart by: its master, the title master it was made
/// of, its type and its placeholders.
#[derive(PartialEq)]
struct LayoutKey {
    master: usize,
    title: Option<u32>,
    kind: u32,
    places: Vec<PlaceUsed>,
}

/// A placeholder a slide uses: its kind, index and text type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PlaceUsed {
    pub placement: placeholder::PlaceholderKind,
    pub index: u32,
    pub text: u32,
}

/// A page's shapes and background as XML, the relationships they name and
/// the placeholders among them.
struct Page {
    tree: String,
    background: String,
    relations: Relations,
    used: Vec<PlaceUsed>,
    /// Each shape's id in the page by its id in the file, and the paragraph
    /// lengths of the texts, for the animations that name them.
    shapes: BTreeMap<u32, u32>,
    paragraphs: BTreeMap<u32, Vec<u32>>,
}

/// A part and its relationships, ready to add.
struct Made {
    name: String,
    content_type: String,
    text: String,
    relations: Vec<(&'static str, Aim)>,
}

pub(crate) fn package(
    source: &Source,
    limits: &Limits,
    progress: &dyn Progress,
) -> Result<(Package, Vec<NotCarried>), PptError> {
    let mut builder = Builder {
        source,
        limits,
        gallery: Gallery::new(&source.document.pictures, source.pictures),
        masters: Vec::new(),
        loose: TextStyle::default(),
        layouts: Vec::new(),
        notes_look: Look::default(),
        links: Links::new(
            &source.document,
            source
                .slides
                .iter()
                .enumerate()
                .map(|(n, (listed, _))| (listed.id, slide_part(n)))
                .collect(),
        ),
        authors: Vec::new(),
        parts: Vec::new(),
        lost: Vec::new(),
        next_id: FIRST_MASTER_ID,
    };
    for &what in &source.document.left_out {
        builder.note(None, what);
    }
    builder.loose = builder.whole(&source.document.text.other);
    builder.masters()?;
    let slides = builder.slides(progress)?;
    let notes_master = builder.notes(&slides, progress)?;
    builder.presentation(slides, notes_master)?;
    builder.comment_authors();
    builder.finish(limits)
}

struct Builder<'a, 'b> {
    limits: &'b Limits,
    source: &'b Source<'a>,
    gallery: Gallery<'a>,
    links: Links<'a>,
    masters: Vec<Master>,
    /// The style of "other" text outside any placeholder, which is the
    /// document's own (section 2.9.35); masters style their placeholders.
    loose: TextStyle,
    layouts: Vec<(LayoutKey, String)>,
    /// The notes master's look, set before any notes page is written.
    notes_look: Look,
    /// The authors of the comments written so far.
    authors: Vec<comments::Author>,
    parts: Vec<Made>,
    lost: Vec<NotCarried>,
    next_id: u32,
}

impl<'a, 'b: 'a> Builder<'a, 'b> {
    fn take_id(&mut self) -> u32 {
        self.next_id += 1;
        self.next_id - 1
    }

    fn note(&mut self, slide: Option<SlideId>, what: &str) {
        let entry = NotCarried {
            slide,
            what: what.to_owned(),
        };
        if !self.lost.contains(&entry) {
            self.lost.push(entry);
        }
    }

    /// A style with every level whole: its own over the document's defaults
    /// and ruler.
    fn whole(&self, style: &TextStyle) -> TextStyle {
        let text = &self.source.document.text;
        let ruler = &text.ruler;
        let mut out = TextStyle::default();
        for (level, slot) in out.iter_mut().enumerate() {
            let mut whole = text.level(style, level);
            let ruled = ParagraphStyle {
                left_margin: ruler.left_margin[level],
                indent: ruler.indent[level],
                tab_size: ruler.tab_size,
                ..ParagraphStyle::default()
            };
            whole.paragraph = whole.paragraph.over(&ruled);
            *slot = whole;
        }
        out
    }

    /// A master's styles by text type, each level whole: its own over the
    /// type it is a variant of, over the document's defaults.
    fn styles(&self, sheet: &Sheet) -> Box<[TextStyle; text_type::COUNT]> {
        let text = &self.source.document.text;
        let base = |style: &TextStyle| self.whole(style);
        let own = |kind: u32| sheet.styles[kind as usize].clone().unwrap_or_default();
        // A level of a title, body or "other" style takes what it leaves
        // unsaid from the level above it, as PowerPoint does.
        let stepped = |kind: u32| {
            let mut out = own(kind);
            for n in 1..LEVELS {
                out[n] = out[n].over(&out[n - 1]);
            }
            out
        };
        let over = |top: TextStyle, under: &TextStyle| {
            let mut out = TextStyle::default();
            for (n, slot) in out.iter_mut().enumerate() {
                *slot = top[n].over(&under[n]);
            }
            out
        };
        let other = {
            let mut merged = TextStyle::default();
            for (n, slot) in merged.iter_mut().enumerate() {
                *slot = stepped(text_type::OTHER)[n].over(&text.other[n]);
            }
            merged
        };
        let mut out: Box<[TextStyle; text_type::COUNT]> = Box::default();
        let title = stepped(text_type::TITLE);
        let body = stepped(text_type::BODY);
        for (kind, slot) in out.iter_mut().enumerate() {
            let kind = kind as u32;
            *slot = base(&match kind {
                text_type::TITLE => title.clone(),
                text_type::CENTER_TITLE => over(own(kind), &title),
                text_type::BODY => body.clone(),
                text_type::CENTER_BODY | text_type::HALF_BODY | text_type::QUARTER_BODY => {
                    over(own(kind), &body)
                }
                text_type::OTHER => other.clone(),
                _ => over(own(kind), &other),
            });
        }
        out
    }

    fn masters(&mut self) -> Result<(), PptError> {
        let source = self.source;
        for (listed, sheet, main) in &source.masters {
            if !main {
                continue;
            }
            let n = self.masters.len() + 1;
            let name = format!("/ppt/slideMasters/slideMaster{n}.xml");
            let scheme = sheet.scheme.unwrap_or_default();
            let look = self.look(sheet);
            let places = sheet
                .drawing
                .shapes
                .iter()
                .filter_map(|shape| shape.placeholder.map(|p| p.kind))
                .collect();
            let id = self.take_id();
            let master = Master {
                name,
                id,
                look,
                scheme,
                places,
                layouts: Vec::new(),
            };
            self.masters.push(master);
            let at = self.masters.len() - 1;
            let fields = Fields {
                slide_number: 1,
                footer: String::new(),
                header: String::new(),
                today: None,
                date: String::new(),
            };
            let Page {
                tree,
                background,
                mut relations,
                shapes,
                paragraphs,
                ..
            } = self.page(
                sheet,
                Role::Master,
                LookAt::Master(at),
                listed,
                fields,
                None,
            )?;
            let timing = self.timing(sheet, &shapes, &paragraphs, &mut relations, None)?;
            let styles = &self.masters[at].look.styles;
            let fonts = &source.document.fonts;
            let text_styles = format!(
                "<p:txStyles><p:titleStyle>{}</p:titleStyle><p:bodyStyle>{}</p:bodyStyle><p:otherStyle>{}</p:otherStyle></p:txStyles>",
                text::list_levels(&styles[text_type::TITLE as usize], fonts),
                text::list_levels(&styles[text_type::BODY as usize], fonts),
                text::list_levels(&styles[text_type::OTHER as usize], fonts),
            );
            // The layout list is added once the slides have made their
            // layouts.
            let text = format!(
                "{PROLOG}<p:sldMaster {NAMESPACES}><p:cSld>{background}<p:spTree>{TREE}{tree}</p:spTree></p:cSld>{COLOUR_MAP}{LAYOUT_LIST}{timing}{text_styles}</p:sldMaster>"
            );
            let theme = format!("/ppt/theme/theme{n}.xml");
            let elements = self.theme(&self.masters[at].look, at + 1, scheme);
            self.theme_part(&theme, n, &elements);
            let mut relations = relations.0;
            relations.push(("theme", Aim::Part(theme)));
            self.parts.push(Made {
                name: self.masters[at].name.clone(),
                content_type: format!("{KINDS}.slideMaster+xml"),
                text,
                relations,
            });
        }
        if self.masters.is_empty() {
            return Err(PptError::Malformed("it has no main master"));
        }
        Ok(())
    }

    fn look(&self, sheet: &Sheet) -> Look {
        Look {
            styles: self.styles(sheet),
            shapes: sheet
                .drawing
                .shapes
                .iter()
                .map(|shape| (shape.id, shape.properties.clone()))
                .collect(),
        }
    }

    fn theme_part(&mut self, name: &str, number: usize, elements: &str) {
        self.parts.push(Made {
            name: name.to_owned(),
            content_type: THEME_TYPE.to_owned(),
            text: format!(
                "{PROLOG}<a:theme xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" name=\"Theme {number}\"><a:themeElements>{elements}</a:themeElements></a:theme>"
            ),
            relations: Vec::new(),
        });
    }

    /// The theme of a colour scheme, with the look's title and body faces.
    fn theme(&self, look: &Look, number: usize, scheme: Scheme) -> String {
        let rgb = |[r, g, b]: [u8; 3]| u32::from_be_bytes([0, r, g, b]);
        let s = |slot: usize| rgb(scheme[slot]);
        use scheme_slot::*;
        // The four accents PowerPoint's themes add are taken from the
        // scheme's own colours.
        let colours = [
            s(TEXT),
            s(BACKGROUND),
            s(TITLE),
            s(SHADOW),
            s(FILL),
            s(ACCENT),
            s(BACKGROUND),
            s(TEXT),
            s(FILL),
            s(ACCENT),
            s(LINK),
            s(FOLLOWED_LINK),
        ];
        let fonts = &self.source.document.fonts;
        let face = |kind: u32| {
            look.styles[kind as usize][0]
                .character
                .font
                .and_then(|i| fonts.get(usize::from(i)))
                .map_or("Arial", |f| f.name.as_str())
        };
        theme_elements(
            &format!("Scheme {number}"),
            &colours,
            [face(text_type::TITLE), face(text_type::BODY)],
        )
    }

    /// The shapes, background and relationships of a master, title master or
    /// slide, with the placeholders it used.
    fn page(
        &mut self,
        sheet: &'b Sheet<'a>,
        role: Role,
        look: LookAt,
        listed: &'b Listed<'a>,
        fields: Fields,
        slide: Option<SlideId>,
    ) -> Result<Page, PptError> {
        let look = match look {
            LookAt::Master(at) => &self.masters[at].look,
            LookAt::Notes => &self.notes_look,
        };
        let mut writer = Writer {
            document: &self.source.document,
            role,
            styles: &look.styles,
            loose: &self.loose,
            masters: &look.shapes,
            outline: &listed.outline,
            outline_numbering: &listed.numbering,
            fields,
            gallery: &mut self.gallery,
            links: &mut self.links,
            limits: self.limits,
            relations: Relations::default(),
            lost: Vec::new(),
            next_index: 1,
            used: Vec::new(),
            ids: BTreeSet::new(),
            renamed: BTreeMap::new(),
            paragraphs: BTreeMap::new(),
        };
        let tree = writer.tree(&sheet.drawing.shapes)?;
        let background = match &sheet.drawing.background {
            Some(shape) if role.is_master() || !sheet.follows_background => {
                let properties = shape.properties.over(&self.source.document.shape_defaults);
                let fill = writer.fill(&properties)?;
                format!("<p:bg><p:bgPr>{fill}<a:effectLst/></p:bgPr></p:bg>")
            }
            _ => String::new(),
        };
        let Writer {
            relations,
            lost,
            used,
            renamed,
            paragraphs,
            ..
        } = writer;
        for what in lost {
            self.note(slide, &what);
        }
        if sheet.drawing.joined {
            self.note(slide, "the shapes a connector is tied to");
        }
        for shape in flattened(&sheet.drawing.shapes) {
            // A slide with a timing tree has its animations in that.
            if shape.animated && sheet.timing.is_none() {
                self.note(slide, "animations");
            }
            if shape.object.is_some() {
                self.note(
                    slide,
                    "an embedded object, movie or sound, kept as its picture",
                );
            }
        }
        Ok(Page {
            tree,
            background,
            relations,
            used,
            shapes: renamed,
            paragraphs,
        })
    }

    /// The `p:timing` of a page's animations.
    fn timing(
        &mut self,
        sheet: &Sheet,
        shapes: &BTreeMap<u32, u32>,
        paragraphs: &BTreeMap<u32, Vec<u32>>,
        relations: &mut Relations,
        slide: Option<SlideId>,
    ) -> Result<String, PptError> {
        let Some(root) = &sheet.timing else {
            return Ok(String::new());
        };
        let mut timing = timing::Timing {
            shapes,
            paragraphs,
            links: &mut self.links,
            relations,
            last: 0,
            lost: BTreeSet::new(),
        };
        let element = timing.element(root, sheet.builds.as_ref())?;
        for what in timing.lost {
            self.note(slide, what);
        }
        Ok(element)
    }

    /// The layout a slide takes, made the first time one like it is wanted.
    /// Gives the part `relations` are of the colours `scheme` in place of
    /// those of master `at`.
    fn override_scheme(&mut self, at: usize, scheme: Scheme, relations: &mut Relations) {
        let number = self
            .parts
            .iter()
            .filter(|p| p.content_type == OVERRIDE_TYPE)
            .count()
            + 1;
        let name = format!("/ppt/theme/themeOverride{number}.xml");
        let colours = self.theme(&self.masters[at].look, at + 1, scheme);
        self.parts.push(Made {
            name: name.clone(),
            content_type: OVERRIDE_TYPE.to_owned(),
            text: format!(
                "{PROLOG}<a:themeOverride xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\">{colours}</a:themeOverride>"
            ),
            relations: Vec::new(),
        });
        relations.add("themeOverride", &name);
    }

    fn layout(&mut self, key: LayoutKey) -> Result<String, PptError> {
        if let Some((_, name)) = self.layouts.iter().find(|(k, _)| *k == key) {
            return Ok(name.clone());
        }
        let source = self.source;
        let name = format!(
            "/ppt/slideLayouts/slideLayout{}.xml",
            self.layouts.len() + 1
        );
        let at = key.master;
        let fonts = &source.document.fonts;
        let title = key.title.and_then(|id| {
            source
                .masters
                .iter()
                .find(|(l, _, main)| !main && l.id == id)
        });
        let (mut tree, mut background, mut relations, mut show) =
            (String::new(), String::new(), Relations::default(), true);
        let mut made = Vec::new();
        if let Some((listed, sheet, _)) = title {
            let fields = Fields {
                slide_number: 1,
                footer: String::new(),
                header: String::new(),
                today: None,
                date: String::new(),
            };
            let page = self.page(
                sheet,
                Role::Layout,
                LookAt::Master(at),
                listed,
                fields,
                None,
            )?;
            tree = page.tree;
            background = page.background;
            relations = page.relations;
            show = sheet.follows_objects;
            made = page.used;
            // A title master's own colours are the layout's.
            let own = sheet
                .scheme
                .filter(|_| !sheet.follows_scheme)
                .filter(|s| *s != self.masters[at].scheme);
            if let Some(scheme) = own {
                self.override_scheme(at, scheme, &mut relations);
            }
        }
        // Placeholders the title master does not give.
        for (n, place) in key.places.iter().enumerate() {
            if made
                .iter()
                .any(|m| m.placement.name == place.placement.name && m.index == place.index)
            {
                continue;
            }
            let style = match place.text {
                text_type::TITLE | text_type::BODY | text_type::OTHER => String::new(),
                kind => text::list_levels(&self.masters[at].look.styles[kind as usize], fonts),
            };
            // Ids past any the title master's shapes take.
            let id = 0x1_0000 + n;
            tree += &format!(
                "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"Placeholder {}\"/><p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr>\
                 <p:nvPr>{}</p:nvPr></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/><a:lstStyle>{style}</a:lstStyle><a:p/></p:txBody></p:sp>",
                n + 1,
                place.placement.element(place.index)
            );
        }
        let (kind, label) = layout_type(if title.is_some() {
            TITLE_SLIDE
        } else {
            key.kind
        });
        let label = match self
            .layouts
            .iter()
            .filter(|(k, _)| k.kind == key.kind)
            .count()
        {
            0 => label.to_owned(),
            n => format!("{label} {}", n + 1),
        };
        let show = if show { "" } else { " showMasterSp=\"0\"" };
        let text = format!(
            "{PROLOG}<p:sldLayout {NAMESPACES} type=\"{kind}\" preserve=\"1\"{show}><p:cSld name=\"{}\">{background}<p:spTree>{TREE}{tree}</p:spTree></p:cSld>\
             <p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>",
            escape(&label)
        );
        let mut relations = relations.0;
        relations.push(("slideMaster", Aim::Part(self.masters[at].name.clone())));
        // The master's own relationship is named first so that pictures keep
        // the ids the shapes gave them.
        self.parts.push(Made {
            name: name.clone(),
            content_type: format!("{KINDS}.slideLayout+xml"),
            text,
            relations,
        });
        let id = self.take_id();
        self.masters[at].layouts.push((id, name.clone()));
        self.layouts.push((key, name.clone()));
        Ok(name)
    }

    fn slides(&mut self, progress: &dyn Progress) -> Result<Vec<(u32, String)>, PptError> {
        let source = self.source;
        let mut out: Vec<(u32, String)> = Vec::new();
        let total = source.slides.len() as u64;
        for (n, (listed, sheet)) in source.slides.iter().enumerate() {
            if progress.is_cancelled() {
                return Err(PptError::Cancelled);
            }
            progress.report(n as u64, total, "slides");
            let mut id = listed.id;
            if !SLIDE_IDS.contains(&id) || out.iter().any(|&(i, _)| i == id) {
                id = out
                    .iter()
                    .map(|&(i, _)| i + 1)
                    .max()
                    .unwrap_or(SLIDE_IDS.start);
            }
            let slide = Some(SlideId(id));
            let title = source
                .masters
                .iter()
                .find(|(l, _, main)| !main && l.id == sheet.master_id);
            let main_id = title.map_or(sheet.master_id, |(_, t, _)| t.master_id);
            let at = source
                .masters
                .iter()
                .filter(|(_, _, main)| *main)
                .position(|(l, _, _)| l.id == main_id)
                .unwrap_or(0);
            let headers = sheet
                .headers
                .clone()
                .or_else(|| source.document.headers.clone())
                .unwrap_or_default();
            let number = u32::try_from(n).unwrap_or(0) + u32::from(source.document.first_number);
            let fields = Fields {
                slide_number: number,
                footer: headers.footer.clone().unwrap_or_default(),
                header: String::new(),
                today: headers.today,
                date: headers.date.clone().unwrap_or_default(),
            };
            let Page {
                mut tree,
                background,
                mut relations,
                used,
                shapes,
                paragraphs,
            } = self.page(
                sheet,
                Role::Slide,
                LookAt::Master(at),
                listed,
                fields,
                slide,
            )?;
            let timing = self.timing(sheet, &shapes, &paragraphs, &mut relations, slide)?;
            let title_slide = sheet.layout == TITLE_SLIDE || title.is_some();
            if !(source.document.omit_title_places && title_slide) {
                tree += &self.footers(at, &headers, &used, number);
            }
            let layout = self.layout(LayoutKey {
                master: at,
                title: title.map(|(l, _, _)| l.id),
                kind: sheet.layout,
                places: used,
            })?;
            relations.add("slideLayout", &layout);
            self.comments(n, &sheet.comments, &mut relations);
            let own_scheme = sheet
                .scheme
                .filter(|_| !sheet.follows_scheme)
                .filter(|s| *s != self.masters[at].scheme);
            if let Some(scheme) = own_scheme {
                self.override_scheme(at, scheme, &mut relations);
            }
            let transition = sheet.show.map_or_else(String::new, |show| {
                let (element, lost) = transition::element(&show, &mut self.links, &mut relations);
                if let Some(what) = lost {
                    self.note(slide, what);
                }
                element
            });
            let mut attributes = String::new();
            if !sheet.follows_objects {
                attributes += " showMasterSp=\"0\"";
            }
            if sheet.hidden() {
                attributes += " show=\"0\"";
            }
            let name = slide_part(n);
            let text = format!(
                "{PROLOG}<p:sld {NAMESPACES}{attributes}><p:cSld>{background}<p:spTree>{TREE}{tree}</p:spTree></p:cSld>\
                 <p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr>{transition}{timing}</p:sld>"
            );
            self.parts.push(Made {
                name: name.clone(),
                content_type: format!("{KINDS}.slide+xml"),
                text,
                relations: relations.0,
            });
            out.push((id, name));
        }
        Ok(out)
    }

    /// The date, footer and number a slide shows, each a placeholder that
    /// takes its place from the master's.
    fn footers(
        &self,
        master: usize,
        headers: &HeadersFooters,
        used: &[PlaceUsed],
        number: u32,
    ) -> String {
        let places = &self.masters[master].places;
        let fields = Fields {
            slide_number: number,
            footer: headers.footer.clone().unwrap_or_default(),
            header: String::new(),
            today: headers.today,
            date: headers.date.clone().unwrap_or_default(),
        };
        let wanted: [(u8, &str, u32, bool, crate::text::Field); 3] = [
            (
                7,
                "dt",
                DATE_INDEX,
                headers.today.is_some() || headers.date.is_some(),
                crate::text::Field::GenericDate,
            ),
            (
                9,
                "ftr",
                FOOTER_INDEX,
                headers.footer.is_some(),
                crate::text::Field::Footer,
            ),
            (
                8,
                "sldNum",
                NUMBER_INDEX,
                headers.number,
                crate::text::Field::SlideNumber,
            ),
        ];
        let writing = text::Writing {
            fonts: &self.source.document.fonts,
            inherited: &self.masters[master].look.styles[text_type::OTHER as usize],
            flatten: false,
            fields: &fields,
            links: &[],
        };
        let mut out = String::new();
        for (n, (place, kind, index, shown, field)) in wanted.into_iter().enumerate() {
            if !shown || !places.contains(&place) || used.iter().any(|u| u.placement.name == kind) {
                continue;
            }
            let body = crate::text::TextBody {
                kind: text_type::OTHER,
                chars: vec![u16::from(b'*')],
                fields: vec![(0, field)],
                ..crate::text::TextBody::default()
            };
            let paragraphs = text::paragraphs(&body, &writing);
            // Ids past any the drawing's shapes take.
            let id = 0x10_0000 + n;
            out += &format!(
                "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"{kind} {id}\"/><p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr>\
                 <p:nvPr><p:ph type=\"{kind}\" idx=\"{index}\"/></p:nvPr></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/><a:lstStyle/>{paragraphs}</p:txBody></p:sp>"
            );
        }
        out
    }

    fn presentation(
        &mut self,
        slides: Vec<(u32, String)>,
        notes_master: Option<String>,
    ) -> Result<(), PptError> {
        let document = &self.source.document;
        let mut relations = Relations::default();
        let masters: String = self
            .masters
            .iter()
            .map(|m| {
                let rel = relations.add("slideMaster", &m.name);
                format!("<p:sldMasterId id=\"{}\" r:id=\"{rel}\"/>", m.id)
            })
            .collect();
        let listed: String = slides
            .iter()
            .map(|(id, name)| {
                let rel = relations.add("slide", name);
                format!("<p:sldId id=\"{id}\" r:id=\"{rel}\"/>")
            })
            .collect();
        let notes_ids = notes_master.map_or_else(String::new, |name| {
            let rel = relations.add("notesMaster", &name);
            format!("<p:notesMasterIdLst><p:notesMasterId r:id=\"{rel}\"/></p:notesMasterIdLst>")
        });
        relations.add("theme", "/ppt/theme/theme1.xml");
        let slide_ids = if listed.is_empty() {
            String::new()
        } else {
            format!("<p:sldIdLst>{listed}</p:sldIdLst>")
        };
        let text = format!(
            "{PROLOG}<p:presentation {NAMESPACES} firstSlideNum=\"{}\"><p:sldMasterIdLst>{masters}</p:sldMasterIdLst>{notes_ids}{slide_ids}\
             <p:sldSz cx=\"{}\" cy=\"{}\"/><p:notesSz cx=\"{}\" cy=\"{}\"/><p:defaultTextStyle>{}</p:defaultTextStyle></p:presentation>",
            document.first_number,
            emu(document.width),
            emu(document.height),
            emu(document.notes_width),
            emu(document.notes_height),
            text::list_levels(&self.loose, &document.fonts),
        );
        let kind = if self.source.macros.is_some() {
            relations.add(VBA_RELATION, VBA_PART);
            DeckKind::Pptm
        } else {
            DeckKind::Pptx
        };
        self.parts.push(Made {
            name: MAIN_PART.to_owned(),
            content_type: kind.content_type().to_owned(),
            text,
            relations: relations.0,
        });
        Ok(())
    }

    fn finish(mut self, limits: &Limits) -> Result<(Package, Vec<NotCarried>), PptError> {
        // Each master's list of the layouts its slides made. A master none
        // made one for has a blank one, as every master must have.
        for at in 0..self.masters.len() {
            if self.masters[at].layouts.is_empty() {
                self.layout(LayoutKey {
                    master: at,
                    title: None,
                    kind: 16,
                    places: Vec::new(),
                })?;
            }
        }
        for master in &self.masters {
            let Some(part) = self.parts.iter_mut().find(|p| p.name == master.name) else {
                continue;
            };
            let list: String = master
                .layouts
                .iter()
                .map(|(id, name)| {
                    part.relations
                        .push(("slideLayout", Aim::Part(name.clone())));
                    format!(
                        "<p:sldLayoutId id=\"{id}\" r:id=\"rId{}\"/>",
                        part.relations.len()
                    )
                })
                .collect();
            part.text = part.text.replacen(
                LAYOUT_LIST,
                &format!("<p:sldLayoutIdLst>{list}</p:sldLayoutIdLst>"),
                1,
            );
        }
        let mut package = Package::empty(limits)?;
        package.set_relationships(
            None,
            &[Relationship {
                id: "rId1".to_owned(),
                kind: format!("{RELATIONSHIP}/officeDocument"),
                target: Target::Part(PartName::new(MAIN_PART)?),
            }],
        )?;
        for (name, picture) in std::mem::take(&mut self.gallery.parts) {
            package.set_part(PartName::new(&name)?, picture.content_type, picture.data)?;
        }
        for (name, content_type, data) in std::mem::take(&mut self.links.parts) {
            package.set_part(PartName::new(&name)?, content_type, data)?;
        }
        if let Some(project) = &self.source.macros {
            package.set_part(PartName::new(VBA_PART)?, VBA_TYPE, project.clone())?;
        }
        for part in self.parts {
            let name = PartName::new(&part.name)?;
            package.set_part(name.clone(), &part.content_type, part.text.into_bytes())?;
            let relations = part
                .relations
                .iter()
                .zip(1..)
                .map(|((kind, aim), n): (_, u32)| {
                    Ok(Relationship {
                        id: format!("rId{n}"),
                        // A relationship of another namespace is whole.
                        kind: if kind.contains("://") {
                            (*kind).to_owned()
                        } else {
                            format!("{RELATIONSHIP}/{kind}")
                        },
                        target: match aim {
                            Aim::Part(name) => Target::Part(PartName::new(name)?),
                            Aim::Outside(address) => Target::External(address.clone()),
                        },
                    })
                })
                .collect::<Result<Vec<_>, PptError>>()?;
            if !relations.is_empty() {
                package.set_relationships(Some(&name), &relations)?;
            }
        }
        Ok((package, self.lost))
    }
}

const VBA_PART: &str = "/ppt/vbaProject.bin";
const VBA_TYPE: &str = "application/vnd.ms-office.vbaProject";
const VBA_RELATION: &str = "http://schemas.microsoft.com/office/2006/relationships/vbaProject";

/// Where a master's list of layouts goes, once they are made.
const LAYOUT_LIST: &str = "<!--layouts-->";

/// The part of the slide at place `n` of the list.
fn slide_part(n: usize) -> String {
    format!("/ppt/slides/slide{}.xml", n + 1)
}

/// Every shape of a tree, groups' own shapes included.
fn flattened<'a, 's>(shapes: &'s [Shape<'a>]) -> Vec<&'s Shape<'a>> {
    let mut out = Vec::new();
    let mut waiting: Vec<&Shape> = shapes.iter().collect();
    while let Some(shape) = waiting.pop() {
        out.push(shape);
        waiting.extend(shape.children.iter());
    }
    out
}

/// The `ST_SlideLayoutType` and name of a layout like a slide's.
fn layout_type(kind: u32) -> (&'static str, &'static str) {
    match kind {
        TITLE_SLIDE => ("title", "Title Slide"),
        1 => ("obj", "Title and Content"),
        7 => ("titleOnly", "Title Only"),
        8 => ("twoObj", "Two Content"),
        15 => ("objOnly", "Content"),
        16 => ("blank", "Blank"),
        17 => ("vertTitleAndTx", "Vertical Title and Text"),
        _ => ("cust", "Custom Layout"),
    }
}
