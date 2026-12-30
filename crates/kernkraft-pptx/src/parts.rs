// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Masters and layouts, read once and shared by their slides, and the
//! placeholders a shape takes its looks from (ECMA-376 Part 1, 19.3.1.36).

use std::collections::BTreeMap;
use std::sync::Arc;

use kernkraft_drawing::{ColourMap, Theme};
use kernkraft_opc::{Limits, NodeId, Package, PartName};

use crate::deck::{load, Part};
use crate::shapes::{self, Placeholder};
use crate::xml;
use crate::PptxError;

pub struct Master {
    pub part: Part,
    pub theme: Theme,
    /// The theme as written, for what of its effect styles `theme` does not
    /// hold.
    pub theme_part: Part,
    pub map: ColourMap,
}

pub struct Layout {
    pub part: Part,
    pub master: Arc<Master>,
    /// The layout's own colour map, where it has one.
    pub map: Option<ColourMap>,
    /// The layout's own theme, where it overrides the master's.
    pub theme: Option<Theme>,
}

#[derive(Default)]
pub struct Parts {
    masters: BTreeMap<PartName, Arc<Master>>,
    layouts: BTreeMap<PartName, Arc<Layout>>,
}

fn missing(part: &Part, what: &str) -> PptxError {
    PptxError::Malformed {
        part: part.name.as_str().to_owned(),
        why: format!("it has no {what}"),
    }
}

/// The colour map a `clrMapOvr` of this part's root brings.
pub fn map_override(part: &Part) -> Result<Option<ColourMap>, PptxError> {
    let doc = &part.doc;
    Ok(xml::child(doc, doc.root(), "clrMapOvr")
        .map(|node| ColourMap::read_override(doc, node))
        .transpose()?
        .flatten())
}

/// `theme` as this part overrides it, if it does.
pub fn theme_override(
    package: &Package,
    part: &Part,
    theme: &Theme,
    limits: &Limits,
) -> Result<Option<Theme>, PptxError> {
    let Some(name) = part.of_kind("/themeOverride") else {
        return Ok(None);
    };
    let overriding = load(package, name, limits)?;
    Ok(Some(theme.overridden(&overriding.doc)?))
}

/// The part as it stands: edited, or as the package has it.
pub(crate) fn current(
    package: &Package,
    edited: &BTreeMap<PartName, Arc<Part>>,
    name: &PartName,
    limits: &Limits,
) -> Result<Part, PptxError> {
    match edited.get(name) {
        Some(part) => Ok(Part::clone(part)),
        None => load(package, name, limits),
    }
}

impl Parts {
    pub fn layout(
        &mut self,
        package: &Package,
        edited: &BTreeMap<PartName, Arc<Part>>,
        name: &PartName,
        limits: &Limits,
    ) -> Result<Arc<Layout>, PptxError> {
        if let Some(found) = self.layouts.get(name) {
            return Ok(found.clone());
        }
        let part = current(package, edited, name, limits)?;
        let master_name = part
            .of_kind("/slideMaster")
            .ok_or_else(|| missing(&part, "slide master"))?;
        let master = self.master(package, edited, master_name, limits)?;
        let layout = Arc::new(Layout {
            map: map_override(&part)?,
            theme: theme_override(package, &part, &master.theme, limits)?,
            master,
            part,
        });
        self.layouts.insert(name.clone(), layout.clone());
        Ok(layout)
    }

    /// A master drawn as a page of its own, in the place of a layout.
    pub(crate) fn master_page(
        &mut self,
        package: &Package,
        edited: &BTreeMap<PartName, Arc<Part>>,
        name: &PartName,
        limits: &Limits,
    ) -> Result<Arc<Layout>, PptxError> {
        let master = self.master(package, edited, name, limits)?;
        Ok(Arc::new(Layout {
            part: master.part.clone(),
            master,
            map: None,
            theme: None,
        }))
    }

    fn master(
        &mut self,
        package: &Package,
        edited: &BTreeMap<PartName, Arc<Part>>,
        name: &PartName,
        limits: &Limits,
    ) -> Result<Arc<Master>, PptxError> {
        if let Some(found) = self.masters.get(name) {
            return Ok(found.clone());
        }
        let part = current(package, edited, name, limits)?;
        let theme_name = part
            .of_kind("/theme")
            .ok_or_else(|| missing(&part, "theme"))?;
        let theme_part = current(package, edited, theme_name, limits)?;
        let theme = Theme::read(&theme_part.doc)?;
        let map = xml::child(&part.doc, part.doc.root(), "clrMap")
            .ok_or_else(|| missing(&part, "clrMap"))?;
        let master = Arc::new(Master {
            map: ColourMap::read(&part.doc, map)?,
            theme,
            theme_part,
            part,
        });
        self.masters.insert(name.clone(), master.clone());
        Ok(master)
    }
}

/// The group of placeholder types a master holds one placeholder for.
pub(crate) fn family(kind: &str) -> &str {
    match kind {
        "title" | "ctrTitle" => "title",
        "body" | "obj" | "subTitle" | "chart" | "tbl" | "pic" | "clipArt" | "dgm" | "media" => {
            "body"
        }
        other => other,
    }
}

/// Which of the master's text styles a placeholder of this type takes.
pub fn text_style(kind: &str) -> &'static str {
    match family(kind) {
        "title" => "titleStyle",
        "body" => "bodyStyle",
        _ => "otherStyle",
    }
}

fn placeholders(part: &Part) -> Vec<(NodeId, Placeholder)> {
    let doc = &part.doc;
    shapes::tree(doc)
        .map(|tree| shapes::children(doc, tree))
        .unwrap_or_default()
        .into_iter()
        .filter_map(|s| Some((s.node, s.placeholder?)))
        .collect()
}

/// The placeholders a slide's placeholder takes after, the layout's before
/// the master's, and the type that decides its text style.
pub fn chain<'a>(layout: &'a Layout, of: &Placeholder) -> (Vec<(&'a Part, NodeId)>, String) {
    let mut chain = Vec::new();
    let mut kind = of.kind.clone();
    // A master standing as its own layout, as a notes master does for a notes
    // slide, is matched by type alone, below: the `idx` of a notes slide's
    // placeholder is not the master's.
    let on_layout = if layout.part.name == layout.master.part.name {
        Vec::new()
    } else {
        placeholders(&layout.part)
    };
    let found = on_layout
        .iter()
        .find(|(_, p)| p.index == of.index && family(&p.kind) == family(&of.kind))
        .or_else(|| {
            on_layout
                .iter()
                .find(|(_, p)| p.index == of.index && of.index != 0)
        })
        .or_else(|| {
            on_layout
                .iter()
                .find(|(_, p)| family(&p.kind) == family(&of.kind))
        });
    if let Some((node, p)) = found {
        chain.push((&layout.part, *node));
        kind = p.kind.clone();
    }
    let master = &layout.master.part;
    if let Some((node, _)) = placeholders(master)
        .iter()
        .find(|(_, p)| family(&p.kind) == family(&kind))
    {
        chain.push((master, *node));
    }
    (chain, kind)
}
