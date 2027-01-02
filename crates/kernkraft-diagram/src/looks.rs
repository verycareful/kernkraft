// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Kern's colour sets and quick styles (ECMA-376 Part 1, 21.4.4 and 21.4.5).
//! Both are looked up by a layout node's style label, so each definition is
//! written for the labels of the layout it is used with, and for the common
//! ones, by what part a shape of that label plays.

use std::collections::BTreeSet;

use kernkraft_opc::XmlDoc;

use crate::xml;

/// What every `uniqueId` of Kern's colour sets and styles starts with.
const COLOURS_ID: &str = "urn:kern:diagram/colours/";
const STYLE_ID: &str = "urn:kern:diagram/style/";

/// The labels layouts commonly name, so that a set chosen for one layout
/// still colours the next.
const COMMON: [&str; 9] = [
    "node0",
    "node1",
    "sibTrans2D1",
    "parChTrans1D2",
    "bgShp",
    "bgImgPlace1",
    "bgAccFollowNode1",
    "vennNode1",
    "revTx",
];

/// One of Kern's colour sets.
#[derive(Debug, Clone, Copy)]
pub struct ColourSet {
    pub key: &'static str,
    pub name: &'static str,
    kind: Palette,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Palette {
    /// Shades of one accent.
    Accent(&'static str),
    /// Each shape the next accent.
    Colourful,
    /// White shapes with accent edges.
    Outline,
    /// The theme's second dark colour.
    Dark,
}

const fn set(key: &'static str, name: &'static str, kind: Palette) -> ColourSet {
    ColourSet { key, name, kind }
}

/// The colour sets, in the order a menu shows them.
pub const COLOUR_SETS: [ColourSet; 9] = [
    set("accent1", "Accent 1", Palette::Accent("accent1")),
    set("accent2", "Accent 2", Palette::Accent("accent2")),
    set("accent3", "Accent 3", Palette::Accent("accent3")),
    set("accent4", "Accent 4", Palette::Accent("accent4")),
    set("accent5", "Accent 5", Palette::Accent("accent5")),
    set("accent6", "Accent 6", Palette::Accent("accent6")),
    set("colourful", "Colourful", Palette::Colourful),
    set("outline", "Outline", Palette::Outline),
    set("dark", "Dark", Palette::Dark),
];

/// One of Kern's quick styles.
#[derive(Debug, Clone, Copy)]
pub struct QuickStyle {
    pub key: &'static str,
    pub name: &'static str,
    /// The theme's line, fill and effect styles the shapes take (20.1.4.2).
    line: u32,
    fill: u32,
    effect: u32,
}

/// The quick styles, in the order a menu shows them.
pub const STYLES: [QuickStyle; 3] = [
    QuickStyle {
        key: "flat",
        name: "Flat",
        line: 2,
        fill: 1,
        effect: 0,
    },
    QuickStyle {
        key: "soft",
        name: "Soft",
        line: 1,
        fill: 2,
        effect: 1,
    },
    QuickStyle {
        key: "strong",
        name: "Strong",
        line: 3,
        fill: 3,
        effect: 3,
    },
];

/// The part a shape of a label plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    Node,
    /// An arrow between two shapes.
    Arrow,
    /// A line that joins two shapes.
    Line,
    /// Text on no shape.
    Words,
    /// A shape behind others, or one that goes with a node.
    Back,
    /// A shape others show through.
    Glass,
}

fn role(label: &str) -> Role {
    if label.contains("sibTrans") {
        Role::Arrow
    } else if label.contains("parChTrans") {
        Role::Line
    } else if label.starts_with("rev") {
        Role::Words
    } else if label.starts_with("bg") || label.starts_with("trBg") || label.contains("Acc") {
        Role::Back
    } else if label.starts_with("venn") {
        Role::Glass
    } else {
        Role::Node
    }
}

/// The style labels a layout definition names.
pub(crate) fn labels_of(layout: &XmlDoc) -> BTreeSet<String> {
    let mut found: BTreeSet<String> = COMMON.iter().map(|&l| l.to_owned()).collect();
    let mut open = vec![layout.root()];
    while let Some(node) = open.pop() {
        found.extend(
            xml::attr(layout, node, "styleLbl")
                .filter(|l| !l.is_empty())
                // It is written into an attribute again.
                .map(|l| {
                    l.replace('&', "&amp;")
                        .replace('<', "&lt;")
                        .replace('"', "&quot;")
                }),
        );
        open.extend(layout.children(node));
    }
    found
}

fn scheme(name: &str, changes: &[(&str, u32)]) -> String {
    let changes: String = changes
        .iter()
        .map(|(change, value)| format!("<a:{change} val=\"{value}\"/>"))
        .collect();
    format!("<a:schemeClr val=\"{name}\">{changes}</a:schemeClr>")
}

fn list(element: &str, colours: &[String]) -> String {
    if colours.is_empty() {
        format!("<dgm:{element}/>")
    } else {
        format!(
            "<dgm:{element} meth=\"repeat\">{}</dgm:{element}>",
            colours.concat()
        )
    }
}

impl ColourSet {
    pub fn id(&self) -> String {
        format!("{COLOURS_ID}{}", self.key)
    }

    /// The fill, line and text colours of a label; none where the list is
    /// empty.
    fn colours(&self, role: Role) -> [Vec<String>; 3] {
        let accents: Vec<&str> = match self.kind {
            Palette::Accent(accent) => vec![accent],
            Palette::Colourful => vec![
                "accent1", "accent2", "accent3", "accent4", "accent5", "accent6",
            ],
            Palette::Outline => vec!["accent1"],
            Palette::Dark => vec!["dk2"],
        };
        let each = |changes: &[(&str, u32)]| -> Vec<String> {
            accents.iter().map(|a| scheme(a, changes)).collect()
        };
        let one = |name: &str| vec![scheme(name, &[])];
        let outline = self.kind == Palette::Outline;
        match role {
            Role::Node if outline => [one("lt1"), each(&[]), one("dk1")],
            Role::Node => [each(&[]), one("lt1"), one("lt1")],
            Role::Glass => [each(&[("alpha", 55_000)]), one("lt1"), one("dk1")],
            Role::Arrow => [each(&[("tint", 60_000)]), Vec::new(), one("dk1")],
            Role::Line => [Vec::new(), each(&[("shade", 80_000)]), one("dk1")],
            Role::Back => [each(&[("tint", 25_000)]), each(&[]), one("dk1")],
            Role::Words => [Vec::new(), Vec::new(), one("dk1")],
        }
    }

    /// Its `colorsDef` part for a layout with these style labels.
    fn definition(&self, labels: &BTreeSet<String>, strict: bool) -> Vec<u8> {
        let labels: String = labels
            .iter()
            .map(|label| {
                let [fill, line, text] = self.colours(role(label));
                format!(
                    "<dgm:styleLbl name=\"{label}\">{}{}<dgm:effectClrLst/><dgm:txLinClrLst/>{}<dgm:txEffectClrLst/></dgm:styleLbl>",
                    list("fillClrLst", &fill),
                    list("linClrLst", &line),
                    list("txFillClrLst", &text),
                )
            })
            .collect();
        part("colorsDef", &self.id(), self.name, &labels, strict)
    }
}

impl QuickStyle {
    pub fn id(&self) -> String {
        format!("{STYLE_ID}{}", self.key)
    }

    /// Its `styleDef` part for a layout with these style labels.
    fn definition(&self, labels: &BTreeSet<String>, strict: bool) -> Vec<u8> {
        let black = "<a:scrgbClr r=\"0\" g=\"0\" b=\"0\"/>";
        let labels: String = labels
            .iter()
            .map(|label| {
                let (line, fill, effect) = match role(label) {
                    Role::Node | Role::Glass => (self.line, self.fill, self.effect),
                    Role::Arrow => (0, self.fill, 0),
                    Role::Line => (1, 0, 0),
                    Role::Back => (1, 1, 0),
                    Role::Words => (0, 0, 0),
                };
                format!(
                    "<dgm:styleLbl name=\"{label}\"><dgm:scene3d><a:camera prst=\"orthographicFront\"/>\
                     <a:lightRig rig=\"threePt\" dir=\"t\"/></dgm:scene3d><dgm:sp3d/><dgm:txPr/><dgm:style>\
                     <a:lnRef idx=\"{line}\">{black}</a:lnRef><a:fillRef idx=\"{fill}\">{black}</a:fillRef>\
                     <a:effectRef idx=\"{effect}\">{black}</a:effectRef>\
                     <a:fontRef idx=\"minor\"/></dgm:style></dgm:styleLbl>"
                )
            })
            .collect();
        part(
            "styleDef",
            &self.id(),
            self.name,
            &format!(
                "<dgm:scene3d><a:camera prst=\"orthographicFront\"/><a:lightRig rig=\"threePt\" dir=\"t\"/></dgm:scene3d>{labels}"
            ),
            strict,
        )
    }
}

/// A colour or style definition part.
fn part(root: &str, id: &str, name: &str, body: &str, strict: bool) -> Vec<u8> {
    let (diagram, drawing) = crate::namespaces(strict);
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
         <dgm:{root} xmlns:dgm=\"{diagram}\" xmlns:a=\"{drawing}\" uniqueId=\"{id}\">\
         <dgm:title val=\"{name}\"/><dgm:desc val=\"\"/><dgm:catLst/>{body}</dgm:{root}>"
    )
    .into_bytes()
}

/// The colour set whose `uniqueId` or key is `id`.
pub fn colour_set(id: &str) -> Option<&'static ColourSet> {
    let key = id.strip_prefix(COLOURS_ID).unwrap_or(id);
    COLOUR_SETS.iter().find(|c| c.key == key)
}

/// The quick style whose `uniqueId` or key is `id`.
pub fn quick_style(id: &str) -> Option<&'static QuickStyle> {
    let key = id.strip_prefix(STYLE_ID).unwrap_or(id);
    STYLES.iter().find(|s| s.key == key)
}

/// The `colorsDef` part of `set` for the layout definition `layout`.
pub fn colours_for(set: &ColourSet, layout: &XmlDoc, strict: bool) -> Vec<u8> {
    set.definition(&labels_of(layout), strict)
}

/// The `styleDef` part of `style` for the layout definition `layout`.
pub fn style_for(style: &QuickStyle, layout: &XmlDoc, strict: bool) -> Vec<u8> {
    style.definition(&labels_of(layout), strict)
}
