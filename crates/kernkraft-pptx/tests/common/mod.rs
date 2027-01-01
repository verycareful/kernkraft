// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Decks written by hand.

#![allow(clippy::unwrap_used, dead_code)]

pub mod controls;

use std::io::{Cursor, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use kernkraft_fs::NoProgress;
use kernkraft_pptx::{Deck, OpenOptions};
use zip::write::SimpleFileOptions;

pub const P: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
pub const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
pub const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const KINDS: &str = "application/vnd.openxmlformats-officedocument.presentationml";

fn namespaces() -> String {
    format!("xmlns:a=\"{A}\" xmlns:p=\"{P}\" xmlns:r=\"{R}\"")
}

/// A shape tree holding `shapes`, as the content of `cSld`.
pub fn tree(shapes: &str) -> String {
    format!(
        "<p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr>\
         <p:grpSpPr/>{shapes}</p:spTree>"
    )
}

pub fn xfrm(x: i64, y: i64, cx: i64, cy: i64) -> String {
    format!(
        "<a:xfrm><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></a:xfrm>",
        x * 12700,
        y * 12700,
        cx * 12700,
        cy * 12700
    )
}

/// A rectangle of solid colour, with a placeholder, a place and text where
/// given.
pub fn shape(id: u32, ph: &str, properties: &str, text: &str) -> String {
    let body = if text.is_empty() {
        String::new()
    } else {
        format!("<p:txBody><a:bodyPr/><a:p><a:r><a:t>{text}</a:t></a:r></a:p></p:txBody>")
    };
    format!(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"Shape {id}\"/><p:cNvSpPr/><p:nvPr>{ph}</p:nvPr></p:nvSpPr>\
         <p:spPr>{properties}</p:spPr>{body}</p:sp>"
    )
}

pub const RED: &str = "<a:solidFill><a:srgbClr val=\"FF0000\"/></a:solidFill>";

pub struct Slide {
    pub attributes: String,
    pub shapes: String,
    /// Extra relationships: id, type suffix, target.
    pub rels: Vec<(String, String, String)>,
    /// Written after `cSld`, such as a transition or the timing.
    pub after: String,
}

impl Slide {
    pub fn with(shapes: &str) -> Slide {
        Slide {
            attributes: String::new(),
            shapes: shapes.to_owned(),
            rels: Vec::new(),
            after: String::new(),
        }
    }
}

#[derive(Default)]
pub struct Builder {
    pub slides: Vec<Slide>,
    pub layout: String,
    pub master: String,
    pub master_text_styles: String,
    pub presentation_extra: String,
    pub parts: Vec<(String, Vec<u8>)>,
    /// Layouts after the first: the name and the shapes of each.
    pub more_layouts: Vec<(String, String)>,
    /// The `ST_SlideLayoutType` of the first layout, none where empty.
    pub layout_kind: String,
    /// Relationships of the presentation after the usual ones.
    pub presentation_rels: Vec<(String, String, String)>,
    /// Written in the first slide's `cSld` after its shapes, such as its
    /// controls.
    pub controls: String,
}

fn rels(list: &[(String, String, String)]) -> String {
    let body: String = list
        .iter()
        .map(|(id, kind, target)| {
            // A kind with a scheme is written as it is.
            let kind = if kind.starts_with("http") {
                kind.clone()
            } else {
                format!("{R}/{kind}")
            };
            format!("<Relationship Id=\"{id}\" Type=\"{kind}\" Target=\"{target}\"/>")
        })
        .collect();
    format!("<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{body}</Relationships>")
}

fn rel(id: &str, kind: &str, target: &str) -> (String, String, String) {
    (id.to_owned(), kind.to_owned(), target.to_owned())
}

/// A theme of black on white with pure accents and the bundled fonts.
fn theme() -> String {
    let colours: String = [
        ("dk1", "000000"),
        ("lt1", "FFFFFF"),
        ("dk2", "000080"),
        ("lt2", "C0C0C0"),
        ("accent1", "00FF00"),
        ("accent2", "FF0000"),
        ("accent3", "0000FF"),
        ("accent4", "FFFF00"),
        ("accent5", "00FFFF"),
        ("accent6", "FF00FF"),
        ("hlink", "0000EE"),
        ("folHlink", "551A8B"),
    ]
    .iter()
    .map(|(name, rgb)| format!("<a:{name}><a:srgbClr val=\"{rgb}\"/></a:{name}>"))
    .collect();
    let fonts = "<a:latin typeface=\"Carlito\"/><a:ea typeface=\"\"/><a:cs typeface=\"\"/>";
    let solid = "<a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill>";
    format!(
        "<a:theme xmlns:a=\"{A}\"><a:themeElements><a:clrScheme name=\"t\">{colours}</a:clrScheme>\
         <a:fontScheme name=\"t\"><a:majorFont>{fonts}</a:majorFont><a:minorFont>{fonts}</a:minorFont></a:fontScheme>\
         <a:fmtScheme name=\"t\"><a:fillStyleLst>{solid}{solid}{solid}</a:fillStyleLst>\
         <a:lnStyleLst><a:ln w=\"12700\"/><a:ln w=\"25400\"/><a:ln w=\"38100\"/></a:lnStyleLst>\
         <a:effectStyleLst><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/>\
         <a:scene3d><a:camera prst=\"orthographicFront\"/><a:lightRig rig=\"threePt\" dir=\"t\"/></a:scene3d>\
         <a:sp3d><a:bevelT w=\"127000\" h=\"63500\"/></a:sp3d></a:effectStyle></a:effectStyleLst>\
         <a:bgFillStyleLst>{solid}{solid}{solid}</a:bgFillStyleLst></a:fmtScheme></a:themeElements></a:theme>"
    )
}

impl Builder {
    pub fn new(slides: Vec<Slide>) -> Builder {
        Builder {
            slides,
            ..Builder::default()
        }
    }

    pub fn bytes(&self) -> Vec<u8> {
        let ns = namespaces();
        let mut parts: Vec<(String, Vec<u8>)> = Vec::new();
        let mut add = |name: &str, text: String| parts.push((name.to_owned(), text.into_bytes()));
        let mut types = format!(
            "<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
             <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
             <Default Extension=\"xml\" ContentType=\"application/xml\"/>\
             <Default Extension=\"png\" ContentType=\"image/png\"/>\
             <Default Extension=\"bin\" ContentType=\"application/vnd.openxmlformats-officedocument.oleObject\"/>\
             <Default Extension=\"mp4\" ContentType=\"video/mp4\"/>\
             <Default Extension=\"vtt\" ContentType=\"text/vtt\"/>\
             <Override PartName=\"/ppt/presentation.xml\" ContentType=\"{KINDS}.presentation.main+xml\"/>"
        );
        for (name, _) in &self.parts {
            if name.starts_with("ppt/activeX/") && !name.contains("_rels") {
                let kind = if name.ends_with(".bin") {
                    "application/vnd.ms-office.activeX"
                } else {
                    "application/vnd.ms-office.activeX+xml"
                };
                types.push_str(&format!(
                    "<Override PartName=\"/{name}\" ContentType=\"{kind}\"/>"
                ));
            }
            if name.starts_with("ppt/ink/") {
                types.push_str(&format!(
                    "<Override PartName=\"/{name}\" ContentType=\"application/inkml+xml\"/>"
                ));
            }
        }
        types.push_str("</Types>");
        add("[Content_Types].xml", types);
        add(
            "_rels/.rels",
            rels(&[rel("rId1", "officeDocument", "ppt/presentation.xml")]),
        );
        let mut presentation_rels =
            vec![rel("rId1", "slideMaster", "slideMasters/slideMaster1.xml")];
        let mut ids = String::new();
        for (at, slide) in self.slides.iter().enumerate() {
            let n = at + 1;
            presentation_rels.push(rel(
                &format!("rId{}", n + 1),
                "slide",
                &format!("slides/slide{n}.xml"),
            ));
            ids.push_str(&format!(
                "<p:sldId id=\"{}\" r:id=\"rId{}\"/>",
                255 + n,
                n + 1
            ));
            add(
                &format!("ppt/slides/slide{n}.xml"),
                format!(
                    "<p:sld {ns} {}><p:cSld>{}{}</p:cSld>{}</p:sld>",
                    slide.attributes,
                    tree(&slide.shapes),
                    if n == 1 { self.controls.as_str() } else { "" },
                    slide.after
                ),
            );
            let mut list = vec![rel(
                "rId1",
                "slideLayout",
                "../slideLayouts/slideLayout1.xml",
            )];
            list.extend(slide.rels.clone());
            add(&format!("ppt/slides/_rels/slide{n}.xml.rels"), rels(&list));
        }
        add(
            "ppt/presentation.xml",
            format!(
                "<p:presentation {ns}><p:sldMasterIdLst><p:sldMasterId id=\"2147483648\" r:id=\"rId1\"/></p:sldMasterIdLst>\
                 <p:sldIdLst>{ids}</p:sldIdLst><p:sldSz cx=\"9144000\" cy=\"6858000\"/>{}</p:presentation>",
                self.presentation_extra
            ),
        );
        presentation_rels.extend(self.presentation_rels.clone());
        add("ppt/_rels/presentation.xml.rels", rels(&presentation_rels));
        let layout_ids: String = (1..=1 + self.more_layouts.len())
            .map(|n| {
                format!(
                    "<p:sldLayoutId id=\"{}\" r:id=\"rId{}\"/>",
                    2_147_483_648_u64 + n as u64,
                    if n == 1 { 1 } else { n + 1 }
                )
            })
            .collect();
        add(
            "ppt/slideMasters/slideMaster1.xml",
            format!(
                "<p:sldMaster {ns}><p:cSld>{}</p:cSld><p:clrMap bg1=\"lt1\" tx1=\"dk1\" bg2=\"lt2\" tx2=\"dk2\" \
                 accent1=\"accent1\" accent2=\"accent2\" accent3=\"accent3\" accent4=\"accent4\" accent5=\"accent5\" \
                 accent6=\"accent6\" hlink=\"hlink\" folHlink=\"folHlink\"/><p:sldLayoutIdLst>{layout_ids}</p:sldLayoutIdLst>\
                 <p:txStyles>{}</p:txStyles></p:sldMaster>",
                tree(&self.master),
                self.master_text_styles
            ),
        );
        let mut master_rels = vec![
            rel("rId1", "slideLayout", "../slideLayouts/slideLayout1.xml"),
            rel("rId2", "theme", "../theme/theme1.xml"),
        ];
        for (at, (name, shapes)) in self.more_layouts.iter().enumerate() {
            let n = at + 2;
            master_rels.push(rel(
                &format!("rId{}", n + 1),
                "slideLayout",
                &format!("../slideLayouts/slideLayout{n}.xml"),
            ));
            add(
                &format!("ppt/slideLayouts/slideLayout{n}.xml"),
                format!(
                    "<p:sldLayout {ns}><p:cSld name=\"{name}\">{}</p:cSld></p:sldLayout>",
                    tree(shapes)
                ),
            );
            add(
                &format!("ppt/slideLayouts/_rels/slideLayout{n}.xml.rels"),
                rels(&[rel(
                    "rId1",
                    "slideMaster",
                    "../slideMasters/slideMaster1.xml",
                )]),
            );
        }
        add(
            "ppt/slideMasters/_rels/slideMaster1.xml.rels",
            rels(&master_rels),
        );
        add(
            "ppt/slideLayouts/slideLayout1.xml",
            format!(
                "<p:sldLayout {ns}{}><p:cSld>{}</p:cSld></p:sldLayout>",
                if self.layout_kind.is_empty() {
                    String::new()
                } else {
                    format!(" type=\"{}\"", self.layout_kind)
                },
                tree(&self.layout)
            ),
        );
        add(
            "ppt/slideLayouts/_rels/slideLayout1.xml.rels",
            rels(&[rel(
                "rId1",
                "slideMaster",
                "../slideMasters/slideMaster1.xml",
            )]),
        );
        add("ppt/theme/theme1.xml", theme());
        parts.extend(self.parts.clone());

        let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in parts {
            out.start_file(name, SimpleFileOptions::default()).unwrap();
            out.write_all(&data).unwrap();
        }
        out.finish().unwrap().into_inner()
    }

    /// Writes the deck to a file of this test's own.
    pub fn file(&self) -> PathBuf {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
        let path = folder.join(format!(
            "{}-{}.pptx",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::write(&path, self.bytes()).unwrap();
        path
    }

    pub fn open(&self) -> Deck {
        self.open_with(&OpenOptions::default())
    }

    pub fn open_with(&self, options: &OpenOptions) -> Deck {
        Deck::open(&self.file(), options, &NoProgress).unwrap()
    }
}
