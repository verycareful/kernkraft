// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! New decks from Kern's own themes: a master, the eleven layouts
//! PowerPoint's own themes have (ECMA-376 Part 1, `ST_SlideLayoutType`) and
//! one title slide.

use std::path::Path;

use kernkraft_fs::Expect;
use kernkraft_opc::{Limits, Package, PartName, Relationship, Target};

use crate::edit::DeckKind;
use crate::xml::EMU_PER_POINT;
use crate::PptxError;

/// A look a new deck can have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeckTheme {
    pub name: &'static str,
    /// Light text on a dark background.
    pub dark: bool,
    /// `dk1`, `lt1`, `dk2`, `lt2`, `accent1` to `accent6`, `hlink` and
    /// `folHlink`, as RGB.
    pub colours: [u32; 12],
    /// The heading face and the text face.
    pub fonts: [&'static str; 2],
}

const THEMES: [DeckTheme; 8] = [
    DeckTheme {
        name: "Plain",
        dark: false,
        colours: [
            0x000000, 0xFFFFFF, 0x1F2933, 0xEEF0F2, 0x2563A8, 0xC2571A, 0x6B7280, 0xC99700,
            0x3B8EA5, 0x4D7C3A, 0x1D5FBF, 0x6E3E8F,
        ],
        fonts: ["Calibri", "Calibri"],
    },
    DeckTheme {
        name: "Slate",
        dark: true,
        colours: [
            0x1E252D, 0xF5F7FA, 0x2B3542, 0xCBD3DC, 0x5AA9E6, 0xFF9F5A, 0x9BD18B, 0xF2D15C,
            0xC39BE0, 0x63D2C6, 0x8CC8FF, 0xD0B0F0,
        ],
        fonts: ["Segoe UI", "Segoe UI"],
    },
    DeckTheme {
        name: "Paper",
        dark: false,
        colours: [
            0x2B2118, 0xFBF7EF, 0x4A3B2C, 0xEFE6D6, 0x8C3B2B, 0x2F6B5E, 0xB7791F, 0x5B6C8F,
            0x7A4E6D, 0x6E7F3A, 0x1F5C8B, 0x6B3F6E,
        ],
        fonts: ["Georgia", "Cambria"],
    },
    DeckTheme {
        name: "Grove",
        dark: false,
        colours: [
            0x14231A, 0xFFFFFF, 0x1F3D2B, 0xE7F0E4, 0x2F7D4F, 0x8AAE3E, 0xC9892B, 0x3D7A8C,
            0x8C5E3C, 0x5B4E8C, 0x1C6B8F, 0x6A4A86,
        ],
        fonts: ["Trebuchet MS", "Trebuchet MS"],
    },
    DeckTheme {
        name: "Harbour",
        dark: true,
        colours: [
            0x0E2238, 0xFFFFFF, 0x143352, 0xD6E4F0, 0x3FB4C8, 0xF4B942, 0xEF7A62, 0x8FD694,
            0xA9A2F0, 0xE38AB5, 0x7FD6F5, 0xC7B8FF,
        ],
        fonts: ["Cambria", "Calibri"],
    },
    DeckTheme {
        name: "Ember",
        dark: false,
        colours: [
            0x231414, 0xFFFFFF, 0x5A1E16, 0xF8ECE6, 0xC0392B, 0xE67E22, 0xF1B814, 0x7D3C98,
            0x1F8A80, 0x5D6D7E, 0xA93226, 0x6C3483,
        ],
        fonts: ["Arial", "Arial"],
    },
    DeckTheme {
        name: "Dusk",
        dark: true,
        colours: [
            0x231A33, 0xF8F4FF, 0x342650, 0xDCD3EE, 0xB18CFF, 0xFF7EA8, 0xFFC15E, 0x5FD3BC,
            0x74B3FF, 0xD6E86B, 0x9FC4FF, 0xD3AEFF,
        ],
        fonts: ["Verdana", "Verdana"],
    },
    DeckTheme {
        name: "Ink",
        dark: false,
        colours: [
            0x000000, 0xFFFFFF, 0x111111, 0xF2F2F2, 0x111111, 0x444444, 0x666666, 0x888888,
            0xAAAAAA, 0xB00020, 0x0B3D91, 0x4B2E83,
        ],
        fonts: ["Times New Roman", "Times New Roman"],
    },
];

/// The themes [`new_deck`] takes by name.
pub fn themes() -> &'static [DeckTheme] {
    &THEMES
}

/// A place on a slide in thousandths of its width and height.
type Place = [i64; 4];

const TITLE_PLACE: Place = [69, 53, 862, 193];
const BODY_PLACE: Place = [69, 266, 862, 635];
const LEFT: Place = [69, 266, 425, 635];
const RIGHT: Place = [506, 266, 425, 635];
/// The date, footer and number, along the foot of every slide.
const FOOT: [(&str, u32, Place); 3] = [
    ("dt", 10, [69, 927, 225, 53]),
    ("ftr", 11, [331, 927, 338, 53]),
    ("sldNum", 12, [706, 927, 225, 53]),
];

/// A placeholder of a layout.
struct Held {
    kind: &'static str,
    index: u32,
    /// Further attributes of `p:ph`.
    extra: &'static str,
    place: Place,
}

const fn held(kind: &'static str, index: u32, extra: &'static str, place: Place) -> Held {
    Held {
        kind,
        index,
        extra,
        place,
    }
}

const TITLE: Held = held("title", 0, "", TITLE_PLACE);
const HALF: &str = " sz=\"half\"";
const QUARTER: &str = " sz=\"quarter\"";

/// Each layout's type, name and placeholders. `obj` is the type a `p:ph`
/// with none has.
const LAYOUTS: [(&str, &str, &[Held]); 11] = [
    (
        "title",
        "Title Slide",
        &[
            held("ctrTitle", 0, "", [125, 164, 750, 348]),
            held("subTitle", 1, "", [125, 525, 750, 242]),
        ],
    ),
    (
        "obj",
        "Title and Content",
        &[TITLE, held("obj", 1, "", BODY_PLACE)],
    ),
    (
        "secHead",
        "Section Header",
        &[
            held("title", 0, "", [68, 249, 862, 416]),
            held("body", 1, "", [68, 669, 862, 219]),
        ],
    ),
    (
        "twoObj",
        "Two Content",
        &[
            TITLE,
            held("obj", 1, HALF, LEFT),
            held("obj", 2, HALF, RIGHT),
        ],
    ),
    (
        "twoTxTwoObj",
        "Comparison",
        &[
            TITLE,
            held("body", 1, QUARTER, [69, 245, 423, 120]),
            held("obj", 2, HALF, [69, 365, 423, 536]),
            held("body", 3, QUARTER, [506, 245, 425, 120]),
            held("obj", 4, QUARTER, [506, 365, 425, 536]),
        ],
    ),
    ("titleOnly", "Title Only", &[TITLE]),
    ("blank", "Blank", &[]),
    (
        "objTx",
        "Content with Caption",
        &[
            held("title", 0, "", [69, 67, 322, 233]),
            held("obj", 1, "", [425, 144, 506, 711]),
            held("body", 2, HALF, [69, 300, 322, 556]),
        ],
    ),
    (
        "picTx",
        "Picture with Caption",
        &[
            held("title", 0, "", [69, 67, 322, 233]),
            held("pic", 1, "", [425, 144, 506, 711]),
            held("body", 2, HALF, [69, 300, 322, 556]),
        ],
    ),
    (
        "vertTx",
        "Title and Vertical Text",
        &[TITLE, held("body", 1, " orient=\"vert\"", BODY_PLACE)],
    ),
    (
        "vertTitleAndTx",
        "Vertical Title and Text",
        &[
            held("title", 0, " orient=\"vert\"", [716, 53, 215, 848]),
            held("body", 1, " orient=\"vert\"", [69, 53, 632, 848]),
        ],
    ),
];

const NAMESPACES: &str = "xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" \
    xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" \
    xmlns:p=\"http://schemas.openxmlformats.org/presentationml/2006/main\"";
const RELATIONSHIP: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const KINDS: &str = "application/vnd.openxmlformats-officedocument.presentationml";
const THEME_TYPE: &str = "application/vnd.openxmlformats-officedocument.theme+xml";
const PROLOG: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
/// The least id of masters and layouts (`ST_SlideMasterId`).
const FIRST_MASTER: u64 = 1 << 31;
const TREE: &str =
    "<p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>";

/// The size a slide's side may have in EMU (`ST_SlideSizeCoordinate`).
const SIDES: std::ops::RangeInclusive<i64> = 914_400..=51_206_400;

fn placeholder(
    id: usize,
    kind: &str,
    index: u32,
    extra: &str,
    place: Option<[i64; 4]>,
    body: &str,
) -> String {
    let kind_attribute = match kind {
        "obj" => String::new(),
        other => format!(" type=\"{other}\""),
    };
    let index_attribute = match index {
        0 => String::new(),
        other => format!(" idx=\"{other}\""),
    };
    let properties = place.map_or_else(
        || "<p:spPr/>".to_owned(),
        |[x, y, cx, cy]| {
            format!(
                "<p:spPr><a:xfrm><a:off x=\"{x}\" y=\"{y}\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm></p:spPr>"
            )
        },
    );
    format!(
        "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"Placeholder {}\"/><p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr>\
         <p:nvPr><p:ph{kind_attribute}{extra}{index_attribute}/></p:nvPr></p:nvSpPr>{properties}{body}</p:sp>",
        id - 1
    )
}

const EMPTY_BODY: &str = "<p:txBody><a:bodyPr/><a:lstStyle/><a:p/></p:txBody>";

fn field(kind: &str) -> String {
    match kind {
        "dt" => "<a:fld id=\"{5B7A2F0E-6C1D-4E57-9C0A-2F6B1A9D3E41}\" type=\"datetime1\"><a:t></a:t></a:fld>".to_owned(),
        "sldNum" => "<a:fld id=\"{8D2C4B1A-3F6E-4A90-B7D5-1C9E0F2A6B73}\" type=\"slidenum\"><a:t></a:t></a:fld>".to_owned(),
        _ => String::new(),
    }
}

/// The placeholders as shapes, the foot of the slide last.
fn shapes(wanted: &[Held], size: (i64, i64)) -> String {
    let place = |[x, y, cx, cy]: Place| {
        [
            x * size.0 / 1000,
            y * size.1 / 1000,
            cx * size.0 / 1000,
            cy * size.1 / 1000,
        ]
    };
    let mut out = String::new();
    let mut id = 2;
    for one in wanted {
        out += &placeholder(
            id,
            one.kind,
            one.index,
            one.extra,
            Some(place(one.place)),
            EMPTY_BODY,
        );
        id += 1;
    }
    for (kind, index, at) in FOOT {
        let body = format!(
            "<p:txBody><a:bodyPr/><a:lstStyle/><a:p>{}</a:p></p:txBody>",
            field(kind)
        );
        out += &placeholder(id, kind, index, " sz=\"quarter\"", Some(place(at)), &body);
        id += 1;
    }
    out
}

fn layout(kind: &str, name: &str, wanted: &[Held], size: (i64, i64)) -> String {
    // The title slide and section header centre or anchor their text; the
    // rest follow the master.
    format!(
        "{PROLOG}<p:sldLayout {NAMESPACES} type=\"{kind}\" preserve=\"1\"><p:cSld name=\"{name}\"><p:spTree>{TREE}{}</p:spTree></p:cSld>\
         <p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>",
        shapes(wanted, size)
    )
}

/// One level of a text style: the size in hundredths of a point, and the
/// indent of its bullet where it has one.
fn level(at: i64, size: u32, font: &str, bullet: bool, align: &str) -> String {
    /// EMU between one level and the next, and from a bullet to its text.
    const STEP: i64 = 457_200;
    const HANG: i64 = 228_600;
    let (margin, indent, mark) = if bullet {
        (
            HANG + (at - 1) * STEP,
            -HANG,
            "<a:buFont typeface=\"Arial\"/><a:buChar char=\"\u{2022}\"/>",
        )
    } else {
        ((at - 1) * STEP, 0, "<a:buNone/>")
    };
    format!(
        "<a:lvl{at}pPr marL=\"{margin}\" indent=\"{indent}\" algn=\"{align}\">{mark}<a:defRPr sz=\"{size}\">\
         <a:solidFill><a:schemeClr val=\"tx1\"/></a:solidFill><a:latin typeface=\"+{font}-lt\"/>\
         <a:ea typeface=\"+{font}-ea\"/><a:cs typeface=\"+{font}-cs\"/></a:defRPr></a:lvl{at}pPr>"
    )
}

/// The names a colour map translates (19.3.1.6).
pub(crate) const MAP_NAMES: [&str; 12] = [
    "bg1", "tx1", "bg2", "tx2", "accent1", "accent2", "accent3", "accent4", "accent5", "accent6",
    "hlink", "folHlink",
];

/// The colour map of a master under a light or a dark theme.
pub(crate) fn colour_map(dark: bool) -> [(&'static str, &'static str); 12] {
    let mut map = MAP_NAMES.map(|name| (name, name));
    let first = if dark {
        ["dk1", "lt1", "dk2", "lt2"]
    } else {
        ["lt1", "dk1", "lt2", "dk2"]
    };
    for (entry, slot) in map.iter_mut().zip(first) {
        entry.1 = slot;
    }
    map
}

fn master(theme: &DeckTheme, size: (i64, i64)) -> String {
    let map: String = colour_map(theme.dark)
        .iter()
        .map(|(name, slot)| format!(" {name}=\"{slot}\""))
        .collect();
    let ids: String = (1..=LAYOUTS.len() as u64)
        .map(|n| {
            format!(
                "<p:sldLayoutId id=\"{}\" r:id=\"rId{n}\"/>",
                FIRST_MASTER + n
            )
        })
        .collect();
    let title = level(1, 4400, "mj", false, "l");
    let body: String = [2800, 2400, 2000, 1800, 1800]
        .into_iter()
        .zip(1..)
        .map(|(points, at)| level(at, points, "mn", true, "l"))
        .collect();
    let other = level(1, 1800, "mn", false, "l");
    let wanted = [
        held("title", 0, "", TITLE_PLACE),
        held("body", 1, "", BODY_PLACE),
    ];
    format!(
        "{PROLOG}<p:sldMaster {NAMESPACES}><p:cSld><p:bg><p:bgRef idx=\"1001\"><a:schemeClr val=\"bg1\"/></p:bgRef></p:bg>\
         <p:spTree>{TREE}{}</p:spTree></p:cSld><p:clrMap{map}/>\
         <p:sldLayoutIdLst>{ids}</p:sldLayoutIdLst><p:txStyles><p:titleStyle>{title}</p:titleStyle>\
         <p:bodyStyle>{body}</p:bodyStyle><p:otherStyle>{other}</p:otherStyle></p:txStyles></p:sldMaster>",
        shapes(&wanted, size)
    )
}

/// The elements of a theme (`a:themeElements`, ECMA-376 Part 1, 20.1.6.9):
/// `colours` as `dk1`, `lt1`, `dk2`, `lt2`, `accent1` to `accent6`, `hlink`
/// and `folHlink`, and the heading and text faces.
pub fn theme_elements(name: &str, colours: &[u32; 12], fonts: [&str; 2]) -> String {
    const NAMES: [&str; 12] = [
        "dk1", "lt1", "dk2", "lt2", "accent1", "accent2", "accent3", "accent4", "accent5",
        "accent6", "hlink", "folHlink",
    ];
    let colours: String = NAMES
        .iter()
        .zip(colours)
        .map(|(name, rgb)| format!("<a:{name}><a:srgbClr val=\"{rgb:06X}\"/></a:{name}>"))
        .collect();
    let face = |name: &str| {
        let name = escaped(name);
        format!("<a:latin typeface=\"{name}\"/><a:ea typeface=\"\"/><a:cs typeface=\"\"/>")
    };
    let solid = "<a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill>";
    // The three line widths PowerPoint's own themes use, in EMU.
    let lines: String = [6350, 12700, 19050]
        .iter()
        .map(|w| format!("<a:ln w=\"{w}\">{solid}<a:prstDash val=\"solid\"/></a:ln>"))
        .collect();
    let effect = "<a:effectStyle><a:effectLst/></a:effectStyle>";
    format!(
        "<a:clrScheme name=\"{name}\">{colours}</a:clrScheme><a:fontScheme name=\"{name}\"><a:majorFont>{}</a:majorFont>\
         <a:minorFont>{}</a:minorFont></a:fontScheme><a:fmtScheme name=\"{name}\"><a:fillStyleLst>{solid}{solid}{solid}</a:fillStyleLst>\
         <a:lnStyleLst>{lines}</a:lnStyleLst><a:effectStyleLst>{effect}{effect}{effect}</a:effectStyleLst>\
         <a:bgFillStyleLst>{solid}{solid}{solid}</a:bgFillStyleLst></a:fmtScheme>",
        face(fonts[0]),
        face(fonts[1]),
        name = escaped(name),
    )
}

/// A whole theme part of [`theme_elements`].
pub(crate) fn theme_part(theme: &DeckTheme) -> String {
    format!(
        "{PROLOG}<a:theme xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" name=\"{name}\"><a:themeElements>{}</a:themeElements></a:theme>",
        theme_elements(theme.name, &theme.colours, theme.fonts),
        name = theme.name,
    )
}

/// Text as an attribute's value.
fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('"', "&quot;")
}

/// Adds a part and its relationships, the first of them `rId1`.
fn add(
    package: &mut Package,
    name: &str,
    content_type: &str,
    text: String,
    links: &[(&str, &str)],
) -> Result<(), PptxError> {
    let name = PartName::new(name)?;
    package.set_part(name.clone(), content_type, text.into_bytes())?;
    let rels = links
        .iter()
        .zip(1..)
        .map(|(&(kind, target), n): (_, u32)| {
            Ok(Relationship {
                id: format!("rId{n}"),
                kind: format!("{RELATIONSHIP}/{kind}"),
                target: Target::Part(PartName::new(target)?),
            })
        })
        .collect::<Result<Vec<_>, PptxError>>()?;
    Ok(package.set_relationships(Some(&name), &rels)?)
}

/// Writes a new deck of one title slide to `path`, where nothing may be yet.
/// The size is in points.
pub fn new_deck(theme: &str, width: f64, height: f64, path: &Path) -> Result<(), PptxError> {
    let theme = THEMES
        .iter()
        .find(|t| t.name == theme)
        .ok_or_else(|| PptxError::BadValue(theme.to_owned()))?;
    // Points to EMU; a value out of range is refused below.
    let size = (
        (width * EMU_PER_POINT).round() as i64,
        (height * EMU_PER_POINT).round() as i64,
    );
    if !SIDES.contains(&size.0) || !SIDES.contains(&size.1) {
        return Err(PptxError::BadValue(format!("{width} by {height} points")));
    }
    let limits = Limits::default();
    let mut package = Package::empty(&limits)?;
    let main = "/ppt/presentation.xml";
    package.set_relationships(
        None,
        &[Relationship {
            id: "rId1".to_owned(),
            kind: format!("{RELATIONSHIP}/officeDocument"),
            target: Target::Part(PartName::new(main)?),
        }],
    )?;
    let text = level(1, 1800, "mn", false, "l");
    let presentation = format!(
        "{PROLOG}<p:presentation {NAMESPACES}><p:sldMasterIdLst><p:sldMasterId id=\"{FIRST_MASTER}\" r:id=\"rId1\"/></p:sldMasterIdLst>\
         <p:sldIdLst><p:sldId id=\"256\" r:id=\"rId2\"/></p:sldIdLst><p:sldSz cx=\"{}\" cy=\"{}\"/>\
         <p:notesSz cx=\"6858000\" cy=\"9144000\"/><p:defaultTextStyle>{text}</p:defaultTextStyle></p:presentation>",
        size.0, size.1
    );
    let master_name = "/ppt/slideMasters/slideMaster1.xml";
    let theme_name = "/ppt/theme/theme1.xml";
    add(
        &mut package,
        main,
        DeckKind::Pptx.content_type(),
        presentation,
        &[
            ("slideMaster", master_name),
            ("slide", "/ppt/slides/slide1.xml"),
            ("theme", theme_name),
        ],
    )?;
    let layout_names: Vec<String> = (1..=LAYOUTS.len())
        .map(|n| format!("/ppt/slideLayouts/slideLayout{n}.xml"))
        .collect();
    let mut links: Vec<(&str, &str)> = layout_names
        .iter()
        .map(|n| ("slideLayout", n.as_str()))
        .collect();
    links.push(("theme", theme_name));
    add(
        &mut package,
        master_name,
        &format!("{KINDS}.slideMaster+xml"),
        master(theme, size),
        &links,
    )?;
    for ((kind, name, wanted), part) in LAYOUTS.iter().zip(&layout_names) {
        add(
            &mut package,
            part,
            &format!("{KINDS}.slideLayout+xml"),
            layout(kind, name, wanted, size),
            &[("slideMaster", master_name)],
        )?;
    }
    add(&mut package, theme_name, THEME_TYPE, theme_part(theme), &[])?;
    let slide = format!(
        "{PROLOG}<p:sld {NAMESPACES}><p:cSld><p:spTree>{TREE}{}{}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>",
        placeholder(2, "ctrTitle", 0, "", None, EMPTY_BODY),
        placeholder(3, "subTitle", 1, "", None, EMPTY_BODY)
    );
    add(
        &mut package,
        "/ppt/slides/slide1.xml",
        &format!("{KINDS}.slide+xml"),
        slide,
        &[("slideLayout", &layout_names[0])],
    )?;
    package.save(path, Expect::Nothing, &|_| Ok(()))?;
    Ok(())
}
