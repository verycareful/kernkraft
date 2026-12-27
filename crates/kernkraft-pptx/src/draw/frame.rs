// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Graphic frames (19.3.1.21): tables, and the stored pictures of what Kern
//! does not draw yet.

use kernkraft_chart::{Surface as ChartSurface, Workbook};
use kernkraft_diagram::{Diagram, DiagramError, Measure};
use kernkraft_drawing::{
    alternate_children, composed, table_steps, table_style, turn_of, turned, Frame, Surroundings,
    TableSource, TextContext,
};
use kernkraft_opc::{NodeId, PartName, XmlDoc};
use kernkraft_scene::{Rect, Transform};

use crate::deck::{load, Part};
use crate::parts::current;
use crate::shapes::{self, ShapeKind};
use crate::xml;
use crate::{Kind, PptxError};

use super::{translation, Canvas, Local, LocalText, Source};

/// The first element called `name` at or under `node`, in any namespace.
fn find(doc: &XmlDoc, node: NodeId, name: &str) -> Option<NodeId> {
    if xml::local(doc, node) == name {
        return Some(node);
    }
    doc.children(node).find_map(|c| find(doc, c, name))
}

impl Canvas<'_> {
    pub fn graphic(
        &self,
        source: Source<'_>,
        node: NodeId,
        size: Frame,
    ) -> Result<(Local, Kind), PptxError> {
        let doc = &source.part.doc;
        let data =
            xml::a_child(doc, node, "graphic").and_then(|g| xml::a_child(doc, g, "graphicData"));
        let Some(data) = data else {
            self.report("a frame holds nothing".to_owned());
            return Ok((self.outline("Object", size)?, Kind::Other));
        };
        let uri = xml::attr(doc, data, "uri").unwrap_or_default();
        if uri.ends_with("/table") {
            if let Some(table) = xml::a_child(doc, data, "tbl") {
                return Ok((self.table(source.part, table, size)?, Kind::Table));
            }
        }
        if uri.ends_with("/diagram") {
            if let Some(drawn) = self.diagram(source, data, size)? {
                return Ok((drawn, Kind::Diagram));
            }
            return Ok((self.stand_in("SmartArt", size)?, Kind::Diagram));
        }
        if uri.ends_with("/ole") {
            let picture = alternate_children(doc, data, &[])
                .into_iter()
                .filter(|&c| xml::local(doc, c) == "oleObj")
                .find_map(|object| xml::child(doc, object, "pic"));
            if let Some(picture) = picture {
                return Ok((self.pic(source, picture, size, None)?.0, Kind::Object));
            }
            return Ok((self.stand_in("Object", size)?, Kind::Object));
        }
        if uri == crate::model3d::NAMESPACE {
            if let Some(drawn) = self.model(source, data, size)? {
                return Ok((drawn, Kind::Model));
            }
            return Ok((self.stand_in("3-D model", size)?, Kind::Model));
        }
        if uri.ends_with("/chart") {
            if let Some(drawn) = self.chart(source, data, size)? {
                return Ok((drawn, Kind::Chart));
            }
            return Ok((self.stand_in("Chart", size)?, Kind::Chart));
        }
        // The newer kinds of chart (`cx:chart`).
        if uri.ends_with("/chartex") {
            if let Some(drawn) = self.chart(source, data, size)? {
                return Ok((drawn, Kind::Chart));
            }
            return Ok((self.stand_in("Chart", size)?, Kind::Chart));
        }
        Ok((self.stand_in("Object", size)?, Kind::Other))
    }

    fn stand_in(&self, what: &str, size: Frame) -> Result<Local, PptxError> {
        self.report(format!("{what}: shown as an outline"));
        self.outline(what, size)
    }

    fn table(&self, part: &Part, table: NodeId, size: Frame) -> Result<Local, PptxError> {
        let doc = &part.doc;
        let id = xml::a_child(doc, table, "tblPr")
            .and_then(|p| xml::a_child(doc, p, "tableStyleId"))
            .map(|n| doc.text(n));
        let styles = match self.presentation.part.of_kind("/tableStyles") {
            Some(name) => Some(current(self.package, self.edited, name, self.limits)?),
            None => None,
        };
        let style = id.as_deref().and_then(|id| {
            let styles = styles.as_ref()?;
            Some((&styles.doc, table_style(&styles.doc, id.trim())?))
        });
        if let (Some(id), None) = (&id, style) {
            self.report(format!("table style {}: not drawn", id.trim()));
        }
        let pictures = |id: &str| self.picture(part, id);
        let number = self.slide_number;
        let now = self.now;
        let fields = |kind: &str| crate::fields::text(kind, number, now);
        let inherited: Vec<_> = self.default_text().into_iter().collect();
        let around = Surroundings {
            palette: self.palette(),
            frame: size,
            group: None,
            pictures: &pictures,
        };
        let drawn = table_steps(
            &TableSource {
                doc,
                table,
                style,
                inherited: &inherited,
            },
            &TextContext {
                theme: self.theme,
                fonts: self.fonts,
                fields: &fields,
                pictures: &pictures,
            },
            self.fonts,
            &around,
        )?;
        for problem in drawn.texts.iter().flat_map(|cell| &cell.text.problems) {
            self.report(problem.clone());
        }
        let texts = drawn
            .texts
            .into_iter()
            .map(|cell| LocalText {
                at: translation(cell.rect.x, cell.rect.y),
                cell: Some((cell.row, cell.column)),
                size: (cell.rect.width, cell.rect.height),
                layout: cell.layout,
                text: cell.text,
            })
            .collect();
        Ok(Local {
            steps: drawn.steps,
            texts,
        })
    }

    /// A chart, from its part's cached values or its embedded workbook.
    /// `None` where the frame names no chart part.
    fn chart(
        &self,
        source: Source<'_>,
        data: NodeId,
        size: Frame,
    ) -> Result<Option<Local>, PptxError> {
        let doc = &source.part.doc;
        let name = doc
            .children(data)
            .find(|&c| xml::local(doc, c) == "chart")
            .and_then(|c| xml::related(doc, c, "id"))
            .and_then(|id| source.part.target(id));
        let Some(name) = name else {
            return Ok(None);
        };
        let part = current(self.package, self.edited, name, self.limits)?;
        // A workbook that cannot be read leaves the chart its caches.
        let workbook = match part.of_kind("/package") {
            Some(name) => {
                match Workbook::from_bytes(self.package.part(name)?.into_owned(), self.limits) {
                    Ok(book) => Some(book),
                    Err(_) => {
                        self.report("a chart's workbook cannot be read".to_owned());
                        None
                    }
                }
            }
            None => None,
        };
        let surface = ChartSurface {
            theme: self.theme,
            map: self.map,
            fonts: self.fonts,
        };
        let room = (size.rect.width, size.rect.height);
        let newer = xml::attr(doc, data, "uri").is_some_and(|u| u.ends_with("/chartex"));
        let drawn = if newer {
            kernkraft_chart::read_ex(&part.doc, workbook.as_ref(), self.short_date)
                .and_then(|model| kernkraft_chart::steps_ex(&model, room, surface))
        } else {
            kernkraft_chart::read(&part.doc, workbook.as_ref(), self.short_date)
                .and_then(|model| kernkraft_chart::steps(&model, room, surface))
        };
        match drawn {
            Ok((steps, problems)) => {
                for problem in problems {
                    self.report(format!("chart: {problem}"));
                }
                Ok(Some(Local {
                    steps,
                    texts: Vec::new(),
                }))
            }
            Err(error) => {
                self.report(format!("a chart cannot be drawn: {error}"));
                Ok(None)
            }
        }
    }

    /// A diagram, from the drawing PowerPoint keeps of it (MS-ODRAWXML,
    /// `dataModelExt`) or, where the file has none, laid out from its
    /// definition. `None` where neither can be had.
    fn diagram(
        &self,
        source: Source<'_>,
        data: NodeId,
        size: Frame,
    ) -> Result<Option<Local>, PptxError> {
        let doc = &source.part.doc;
        let ids = doc.children(data).find(|&c| xml::local(doc, c) == "relIds");
        let related = |name: &str| {
            ids.and_then(|r| xml::related(doc, r, name))
                .and_then(|id| source.part.target(id))
        };
        let Some(model) = related("dm") else {
            return Ok(None);
        };
        let model = current(self.package, self.edited, model, self.limits)?;
        let stored = find(&model.doc, model.doc.root(), "dataModelExt")
            .and_then(|e| xml::attr(&model.doc, e, "relId"))
            .and_then(|id| source.part.target(id));
        let drawing = match (stored, related("lo")) {
            (Some(stored), _) => current(self.package, self.edited, stored, self.limits)?,
            (None, Some(layout)) => {
                let definition = DiagramParts {
                    layout,
                    style: related("qs"),
                    colours: related("cs"),
                };
                match self.lay_out(&model, &definition, size)? {
                    Ok(drawing) => {
                        self.report(
                            "SmartArt: laid out by Kern, as the file stores no drawing of it"
                                .to_owned(),
                        );
                        drawing
                    }
                    Err(error) => {
                        self.report(format!("SmartArt cannot be laid out: {error}"));
                        return Ok(None);
                    }
                }
            }
            (None, None) => return Ok(None),
        };
        let Some(tree) = xml::child(&drawing.doc, drawing.doc.root(), "spTree") else {
            return Ok(None);
        };
        let within = Source {
            part: &drawing,
            origin: source.origin,
        };
        let mut out = Local::default();
        for shape in shapes::children(&drawing.doc, tree) {
            if shape.hidden || shape.kind != ShapeKind::Shape {
                continue;
            }
            let Some(own) = self.frame_of(within, &shape)? else {
                continue;
            };
            let inside = Frame {
                rect: Rect {
                    x: 0.0,
                    y: 0.0,
                    ..own.rect
                },
                ..own
            };
            let local = self.local(within, &shape, inside, None)?.0;
            let shift = translation(own.rect.x, own.rect.y);
            let turn = turn_of(&own);
            let moved = turned(local.steps, &shift);
            out.steps.extend(turned(moved, &turn));
            out.texts.extend(local.texts.into_iter().map(|t| LocalText {
                at: composed(
                    &Transform {
                        x0: t.at.x0 + own.rect.x,
                        y0: t.at.y0 + own.rect.y,
                        ..t.at
                    },
                    &turn,
                ),
                ..t
            }));
        }
        Ok(Some(out))
    }

    /// The drawing of a diagram as Kern lays it out, with the data part's
    /// relationships, where the text and pictures it copies point. The inner
    /// error says why the definition cannot be followed.
    pub(crate) fn lay_out(
        &self,
        model: &Part,
        definition: &DiagramParts<'_>,
        size: Frame,
    ) -> Result<Result<Part, DiagramError>, PptxError> {
        let read = |name: &PartName| load(self.package, name, self.limits);
        let layout = read(definition.layout)?;
        let style = definition.style.map(read).transpose()?;
        let colours = definition.colours.map(read).transpose()?;
        let measure = Measure {
            theme: self.theme,
            fonts: self.fonts,
        };
        let drawn = Diagram::read(
            model.doc.clone(),
            &layout.doc,
            style.map(|p| p.doc),
            colours.map(|p| p.doc),
        )
        .and_then(|d| d.drawing(size.rect.width, size.rect.height, &measure));
        Ok(match drawn {
            Ok(bytes) => Ok(Part {
                name: model.name.clone(),
                doc: xml::parse(&model.name, &bytes, self.limits)?,
                rels: model.rels.clone(),
            }),
            Err(error) => Err(error),
        })
    }
}

/// The parts that define a diagram's layout and looks.
pub(crate) struct DiagramParts<'a> {
    pub layout: &'a PartName,
    pub style: Option<&'a PartName>,
    pub colours: Option<&'a PartName>,
}
