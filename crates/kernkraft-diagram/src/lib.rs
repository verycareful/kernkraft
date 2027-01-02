// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! SmartArt diagrams (ECMA-376 Part 1, 21.4): the data model and a layout
//! definition give the shapes of the diagram's drawing part, placed, coloured
//! and with their text fitted.

mod data;
pub mod edit;
mod error;
mod expand;
mod layout;
pub mod library;
pub mod looks;
mod place;
mod style;
mod text;
mod write;
mod xml;

use kernkraft_drawing::Theme;
use kernkraft_opc::XmlDoc;
use kernkraft_typeset::fonts::FontSet;

pub use data::{Custom, DataModel, Point, PointKind};
pub use error::DiagramError;
pub use layout::LayoutDefinition;

/// The diagram and drawing namespaces, transitional or strict.
fn namespaces(strict: bool) -> (&'static str, &'static str) {
    let form = usize::from(strict);
    (edit::DIAGRAM_NS[form], edit::DRAWING_NS[form])
}

/// What text is measured with.
#[derive(Clone, Copy)]
pub struct Measure<'a> {
    pub theme: &'a Theme,
    pub fonts: &'a FontSet,
}

/// A diagram's four parts, read.
pub struct Diagram {
    data: DataModel,
    layout: LayoutDefinition,
    style: Option<XmlDoc>,
    colours: Option<XmlDoc>,
}

impl Diagram {
    /// `data` is the `dataModel` part and `layout` the `layoutDef`; `style`
    /// and `colours` are the quick style and colour definitions, without
    /// which the shapes have no fill, line or theme style.
    pub fn read(
        data: XmlDoc,
        layout: &XmlDoc,
        style: Option<XmlDoc>,
        colours: Option<XmlDoc>,
    ) -> Result<Diagram, DiagramError> {
        Ok(Diagram {
            data: DataModel::read(data)?,
            layout: LayoutDefinition::read(layout)?,
            style,
            colours,
        })
    }

    pub fn data(&self) -> &DataModel {
        &self.data
    }

    /// The layout definition's `uniqueId`.
    pub fn layout_id(&self) -> &str {
        &self.layout.id
    }

    /// The drawing part for a diagram of `width` by `height` points.
    pub fn drawing(
        &self,
        width: f64,
        height: f64,
        measure: &Measure<'_>,
    ) -> Result<Vec<u8>, DiagramError> {
        let tree = expand::expand(&self.data, &self.layout)?;
        let mut placer = place::Placer::new(&self.data, &tree);
        placer.run(width.max(0.0), height.max(0.0));
        write::write(self, &tree, &placer, measure)
    }
}
