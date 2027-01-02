// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! What a click on a shape or on text asks for (DrawingML `a:hlinkClick`,
//! ECMA-376 Part 1, 21.1.2.3.5, and the `ppaction:` addresses PowerPoint
//! writes there), the slide and section zooms of MS-PPTX, and what the
//! presentation says of its show (19.2.1, `p:showPr`).

use kernkraft_drawing::composed;
use kernkraft_opc::{NodeId, PartName, Target, XmlDoc};
use kernkraft_scene::{Rect, Transform};

use crate::deck::Part;
use crate::{shapes, xml, Deck, Origin, PptxError, SlideId};

/// What a click asks of the show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Action {
    Next,
    Previous,
    First,
    Last,
    LastViewed,
    End,
    Slide(SlideId),
    CustomShow {
        id: u32,
        returns: bool,
    },
    /// A zoom to a slide, or to the first of a section.
    Zoom {
        slide: SlideId,
        returns: Return,
    },
    /// A web or mail address, to open once the user agrees.
    Url(String),
    Media,
    /// Something the show never does of itself.
    Refused(Refusal),
}

/// Why a link is not followed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// It would run a program.
    Program,
    /// It names a macro, which runs only when the user asks to.
    Macro(String),
    /// It opens another file or an object's own program.
    File,
    /// It leads nowhere this deck has, or is of a kind not known.
    Unknown,
}

/// When a show that jumped comes back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Return {
    Never,
    /// When the show moves on from the slide jumped to.
    AfterSlide,
    /// When it moves on from the last slide of the section.
    AfterSection(Vec<SlideId>),
}

/// The schemes of addresses safe to hand to the system.
const SCHEMES: [&str; 3] = ["http://", "https://", "mailto:"];

/// The first element at or under `node` that `wanted` takes.
fn find(doc: &XmlDoc, node: NodeId, wanted: &dyn Fn(NodeId) -> bool) -> Option<NodeId> {
    if wanted(node) {
        return Some(node);
    }
    doc.children(node).find_map(|c| find(doc, c, wanted))
}

/// The slide the part `name` is.
fn slide_of(deck: &Deck, name: &PartName) -> Option<SlideId> {
    deck.presentation
        .slides
        .iter()
        .find(|s| s.part == *name)
        .map(|s| s.info.id)
}

/// What an `a:hlinkClick` in `part` asks.
fn read_link(deck: &Deck, part: &Part, link: NodeId) -> Option<Action> {
    let doc = &part.doc;
    let target = xml::related(doc, link, "id")
        .and_then(|id| part.rels.iter().find(|r| r.id == id))
        .map(|r| &r.target);
    let action = xml::attr(doc, link, "action").unwrap_or_default();
    let (address, query) = action.split_once('?').unwrap_or((action, ""));
    let asked = |name: &str| {
        query
            .split('&')
            .filter_map(|pair| pair.split_once('='))
            .find(|&(k, _)| k == name)
            .map(|(_, v)| v)
    };
    let slide = || match target {
        Some(Target::Part(name)) => slide_of(deck, name),
        _ => None,
    };
    Some(match address {
        "" => match target {
            Some(Target::External(url)) => {
                let lower = url.to_ascii_lowercase();
                if SCHEMES.iter().any(|s| lower.starts_with(s)) {
                    Action::Url(url.clone())
                } else {
                    Action::Refused(Refusal::File)
                }
            }
            Some(Target::Part(_)) => {
                slide().map_or(Action::Refused(Refusal::Unknown), Action::Slide)
            }
            _ => return None,
        },
        "ppaction://noaction" => return None,
        "ppaction://hlinksldjump" => {
            slide().map_or(Action::Refused(Refusal::Unknown), Action::Slide)
        }
        "ppaction://hlinkshowjump" => match asked("jump") {
            Some("nextslide") => Action::Next,
            Some("previousslide") => Action::Previous,
            Some("firstslide") => Action::First,
            Some("lastslide") => Action::Last,
            Some("lastslideviewed") => Action::LastViewed,
            Some("endshow") => Action::End,
            _ => Action::Refused(Refusal::Unknown),
        },
        "ppaction://customshow" => match asked("id").and_then(|v| v.parse().ok()) {
            Some(id) => Action::CustomShow {
                id,
                returns: asked("return") == Some("true"),
            },
            None => Action::Refused(Refusal::Unknown),
        },
        "ppaction://program" => Action::Refused(Refusal::Program),
        "ppaction://macro" => {
            Action::Refused(Refusal::Macro(asked("name").unwrap_or_default().to_owned()))
        }
        "ppaction://media" => Action::Media,
        "ppaction://hlinkpres" | "ppaction://hlinkfile" | "ppaction://ole" => {
            Action::Refused(Refusal::File)
        }
        _ => Action::Refused(Refusal::Unknown),
    })
}

/// The slide or section zoom the frame `shape` holds. A zoom is newer
/// content with a picture beside it for older programs, so it is looked for
/// in all the slide holds.
fn zoom(deck: &Deck, doc: &XmlDoc, shape: u32) -> Option<Action> {
    let holds = |node: NodeId| {
        xml::local(doc, node) == "graphicFrame"
            && find(doc, node, &|n| {
                xml::local(doc, n) == "cNvPr" && xml::number(doc, n, "id") == Some(shape)
            })
            .is_some()
    };
    let frame = find(doc, doc.root(), &holds)?;
    let object = find(doc, frame, &|n| {
        matches!(xml::local(doc, n), "sldZmObj" | "sectionZmObj")
    })?;
    let returns = find(doc, object, &|n| {
        xml::flag(doc, n, "returnToParent") == Some(true)
    })
    .is_some();
    if xml::local(doc, object) == "sldZmObj" {
        let slide = SlideId(xml::number(doc, object, "sldId")?);
        deck.position(slide).ok()?;
        let returns = if returns {
            Return::AfterSlide
        } else {
            Return::Never
        };
        return Some(Action::Zoom { slide, returns });
    }
    let slides = section(deck, xml::attr(doc, object, "sectionId")?)?;
    let slide = *slides.first()?;
    let returns = if returns {
        Return::AfterSection(slides)
    } else {
        Return::Never
    };
    Some(Action::Zoom { slide, returns })
}

/// The slides of the section with this id.
fn section(deck: &Deck, id: &str) -> Option<Vec<SlideId>> {
    let doc = &deck.presentation.part.doc;
    let node = find(doc, doc.root(), &|n| {
        xml::local(doc, n) == "section" && xml::attr(doc, n, "id") == Some(id)
    })?;
    let list = doc
        .children(node)
        .find(|&c| xml::local(doc, c) == "sldIdLst")?;
    Some(
        doc.children(list)
            .filter_map(|n| xml::number(doc, n, "id").map(SlideId))
            .collect(),
    )
}

/// The slides of the custom show `id`, in its order (19.2.1.7).
pub(super) fn custom_show(deck: &Deck, id: u32) -> Option<Vec<SlideId>> {
    let part = &deck.presentation.part;
    let doc = &part.doc;
    let show = xml::child(doc, doc.root(), "custShowLst").and_then(|list| {
        doc.children(list)
            .find(|&c| xml::number(doc, c, "id") == Some(id))
    })?;
    let slides = xml::child(doc, show, "sldLst")?;
    Some(
        doc.children(slides)
            .filter_map(|n| slide_of(deck, part.target(xml::related(doc, n, "id")?)?))
            .collect(),
    )
}

/// What the presentation says of how it is shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Properties {
    pub endless: bool,
    pub kiosk: bool,
    pub timings: bool,
    /// The slides it shows, where not all of them.
    pub shown: Option<Vec<SlideId>>,
}

pub(super) fn properties(deck: &Deck) -> Result<Properties, PptxError> {
    let mut found = Properties {
        endless: false,
        kiosk: false,
        timings: true,
        shown: None,
    };
    let Some(name) = deck.presentation.part.of_kind("/presProps") else {
        return Ok(found);
    };
    let part = deck.part(name)?;
    let doc = &part.doc;
    let Some(show) = xml::child(doc, doc.root(), "showPr") else {
        return Ok(found);
    };
    found.kiosk = xml::child(doc, show, "kiosk").is_some();
    found.endless = found.kiosk || xml::flag(doc, show, "loop") == Some(true);
    found.timings = found.kiosk || xml::flag(doc, show, "useTimings") != Some(false);
    if let Some(range) = xml::child(doc, show, "sldRg") {
        // Slides are numbered from 1, both ends included.
        let first: usize = xml::number(doc, range, "st").unwrap_or(1);
        let last: usize = xml::number(doc, range, "end").unwrap_or(usize::MAX);
        let slides: Vec<SlideId> = deck
            .slides()
            .enumerate()
            .filter(|(i, _)| (first..=last).contains(&(i + 1)))
            .map(|(_, s)| s.id)
            .collect();
        found.shown = (!slides.is_empty()).then_some(slides);
    } else if let Some(custom) = xml::child(doc, show, "custShow") {
        found.shown = xml::number(doc, custom, "id")
            .and_then(|id| custom_show(deck, id))
            .filter(|slides| !slides.is_empty());
    }
    Ok(found)
}

/// The map that undoes `map`, or none where it flattens the plane.
fn undone(map: &Transform) -> Option<Transform> {
    let determinant = map.xx * map.yy - map.xy * map.yx;
    if !determinant.is_normal() {
        return None;
    }
    let (xx, xy) = (map.yy / determinant, -map.xy / determinant);
    let (yx, yy) = (-map.yx / determinant, map.xx / determinant);
    Some(Transform {
        xx,
        xy,
        x0: -(xx * map.x0 + xy * map.y0),
        yx,
        yy,
        y0: -(yx * map.x0 + yy * map.y0),
    })
}

/// A run of the shape's text: the paragraph, and a byte of its text.
struct Spot {
    cell: Option<(usize, usize)>,
    paragraph: usize,
    byte: usize,
}

/// The text of the slide's own shape in the layer under `at`, a point of the
/// slide in points.
fn text_at(
    deck: &mut Deck,
    slide: SlideId,
    shape: u32,
    at: (f64, f64),
) -> Result<Vec<(u32, Spot)>, PptxError> {
    let drawing = deck.layers(slide)?;
    let Some(layer) = drawing
        .layers
        .iter()
        .find(|l| l.origin == Origin::Slide && l.shape == shape)
    else {
        return Ok(Vec::new());
    };
    // The app mirrors a layer and then turns it about its middle.
    let middle = (
        layer.rect.x + layer.rect.width / 2.0,
        layer.rect.y + layer.rect.height / 2.0,
    );
    let (sin, cos) = (-layer.rotation).to_radians().sin_cos();
    let (dx, dy) = (at.0 - middle.0, at.1 - middle.1);
    let (mut x, mut y) = (dx * cos - dy * sin, dx * sin + dy * cos);
    if layer.flip_horizontal {
        x = -x;
    }
    if layer.flip_vertical {
        y = -y;
    }
    let at = (x + middle.0, y + middle.1);
    let mut found = Vec::new();
    for placed in deck.layer_texts(slide, layer.scene.id.0)? {
        let layout = &placed.body.layout;
        let (Some(to_box), Some(to_lines)) = (undone(&placed.body.map), undone(&layout.to_box))
        else {
            continue;
        };
        let (x, y) = to_lines.apply(to_box.apply(at));
        for line in layout.lines.iter().take(layout.shown) {
            let r = line.rect;
            if y < r.y || y >= r.y + r.height {
                continue;
            }
            if let Some(cell) = line.cells.iter().find(|c| x >= c.x0 && x < c.x1) {
                let spot = Spot {
                    cell: placed.cell,
                    paragraph: line.paragraph,
                    byte: cell.start,
                };
                found.push((placed.shape, spot));
            }
        }
    }
    Ok(found)
}

/// The `a:hlinkClick` of the run that holds the spot.
fn run_link(
    doc: &XmlDoc,
    node: NodeId,
    spot: &Spot,
    fields: &dyn Fn(&str) -> Option<String>,
) -> Option<NodeId> {
    let body = match spot.cell {
        None => xml::child(doc, node, "txBody")?,
        Some((row, column)) => {
            let table = find(doc, node, &|n| xml::local(doc, n) == "tbl")?;
            let row = doc
                .children(table)
                .filter(|&c| xml::local(doc, c) == "tr")
                .nth(row)?;
            let cell = doc
                .children(row)
                .filter(|&c| xml::local(doc, c) == "tc")
                .nth(column)?;
            xml::a_child(doc, cell, "txBody")?
        }
    };
    let paragraph = doc
        .children(body)
        .filter(|&c| xml::local(doc, c) == "p")
        .nth(spot.paragraph)?;
    let stored = |run| xml::a_child(doc, run, "t").map_or(0, |t| doc.text(t).len());
    let mut end = 0;
    for run in kernkraft_drawing::alternate_children(doc, paragraph, &[]) {
        end += match xml::local(doc, run) {
            "r" => stored(run),
            // A field is laid out with what it shows now.
            "fld" => xml::attr(doc, run, "type")
                .and_then(fields)
                .map_or_else(|| stored(run), |shown| shown.len()),
            "br" => 1,
            _ => 0,
        };
        if spot.byte < end {
            let properties = xml::a_child(doc, run, "rPr")?;
            return xml::a_child(doc, properties, "hlinkClick");
        }
    }
    None
}

/// What a click on the shape `shape` of the slide, its layout or its master
/// asks: the link of the text under `at`, else the shape's own.
pub(crate) fn action(
    deck: &mut Deck,
    slide: SlideId,
    origin: Origin,
    shape: u32,
    at: Option<(f64, f64)>,
) -> Result<Option<Action>, PptxError> {
    let spots = match at {
        Some(at) if origin == Origin::Slide => text_at(deck, slide, shape, at)?,
        _ => Vec::new(),
    };
    let problems = std::cell::RefCell::new(Vec::new());
    let mut held = None;
    deck.with_canvas(slide, &problems, |canvas, part| {
        held = Some(match origin {
            Origin::Layout => canvas.layout.part.clone(),
            Origin::Master => canvas.layout.master.part.clone(),
            Origin::Slide | Origin::Background => part.clone(),
        });
        Ok(())
    })?;
    let Some(part) = held else {
        return Ok(None);
    };
    let zoomed = zoom(deck, &part.doc, shape);
    if zoomed.is_some() {
        return Ok(zoomed);
    }
    let doc = &part.doc;
    let Some(tree) = shapes::tree(doc) else {
        return Ok(None);
    };
    let fields = deck.fields(slide)?;
    for (held, spot) in spots {
        let link = shapes::find_shown(doc, tree, held)
            .and_then(|(node, _)| run_link(doc, node, &spot, &fields));
        if let Some(action) = link.and_then(|l| read_link(deck, &part, l)) {
            return Ok(Some(action));
        }
    }
    let own = shapes::find_shown(doc, tree, shape)
        .and_then(|(node, _)| find(doc, node, &|n| xml::local(doc, n) == "cNvPr"));
    Ok(own
        .and_then(|c| xml::a_child(doc, c, "hlinkClick"))
        .and_then(|l| read_link(deck, &part, l)))
}

/// The links of the text of the slide's own shapes in `layer`: the area each
/// stretch of a line takes, in slide points before the layer is turned.
pub(crate) fn text_links(
    deck: &mut Deck,
    slide: SlideId,
    layer: u64,
) -> Result<Vec<(Rect, Action)>, PptxError> {
    let placed = deck.layer_texts(slide, layer)?;
    let fields = deck.fields(slide)?;
    let part = deck.part(deck.slide_part(slide)?)?;
    let doc = &part.doc;
    let Some(tree) = shapes::tree(doc) else {
        return Ok(Vec::new());
    };
    let mut found = Vec::new();
    for placed in placed {
        let Some((node, _)) = shapes::find_shown(doc, tree, placed.shape) else {
            continue;
        };
        let layout = &placed.body.layout;
        let to_layer = composed(&layout.to_box, &placed.body.map);
        for line in layout.lines.iter().take(layout.shown) {
            // Cells that stand in one run's link make one area.
            let mut spans: Vec<(NodeId, f64, f64)> = Vec::new();
            for cell in &line.cells {
                let spot = Spot {
                    cell: placed.cell,
                    paragraph: line.paragraph,
                    byte: cell.start,
                };
                let Some(link) = run_link(doc, node, &spot, &fields) else {
                    continue;
                };
                match spans.last_mut() {
                    Some((last, x0, x1)) if *last == link => {
                        (*x0, *x1) = (x0.min(cell.x0), x1.max(cell.x1));
                    }
                    _ => spans.push((link, cell.x0, cell.x1)),
                }
            }
            for (link, x0, x1) in spans {
                let Some(action) = read_link(deck, &part, link) else {
                    continue;
                };
                let corners = [
                    (x0, line.rect.y),
                    (x1, line.rect.y),
                    (x0, line.rect.y + line.rect.height),
                    (x1, line.rect.y + line.rect.height),
                ]
                .map(|p| to_layer.apply(p));
                found.push((around(&corners), action));
            }
        }
    }
    Ok(found)
}

/// The box of the points.
fn around(corners: &[(f64, f64); 4]) -> Rect {
    let [first, ..] = *corners;
    let (low, high) = corners.iter().fold((first, first), |(low, high), p| {
        (
            (low.0.min(p.0), low.1.min(p.1)),
            (high.0.max(p.0), high.1.max(p.1)),
        )
    });
    Rect {
        x: low.0,
        y: low.1,
        width: high.0 - low.0,
        height: high.1 - low.1,
    }
}
