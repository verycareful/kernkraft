// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Shapes, connectors and pictures, each in its own box (19.3.1.43,
//! 19.3.1.19, 19.3.1.37), with what a placeholder takes after.

use std::sync::Arc;

use kernkraft_drawing::{
    composed, line_step, outline, picture_steps, read_effects, read_text, set_text, shape_effects,
    shape_steps, text_steps, turn_of, with_effects, Adjustments, Colour, EffectSpec, Fill, Frame,
    Geometry, Inherited, Line, Outline, Palette, Picture, PictureFill, ShapeStyle, Size, StyleText,
    Surroundings, TextContext, TextPlace, TextSource, ThemeFont,
};
use kernkraft_opc::{NodeId, XmlDoc};
use kernkraft_scene::{BlendMode, Path, Rect, Step, Transform};

use crate::deck::Part;
use crate::emphasis::{self, Emphasis};
use crate::media::is_vector;
use crate::parts;
use crate::pieces::{reveal, run_starts};
use crate::shapes::{self, Shape, ShapeKind};
use crate::xml;
use crate::{Kind, Origin, PptxError, TargetPart};

use super::{Canvas, GroupLook, Local, LocalText, Page, Source};

/// The transform of a content part, in the namespace of its extension.
pub(crate) fn content_xfrm(doc: &XmlDoc, node: NodeId) -> Option<NodeId> {
    doc.children(node).find(|&c| xml::local(doc, c) == "xfrm")
}

/// A shape and the placeholders it takes after, nearest first.
pub(super) struct Levels<'a> {
    own: (&'a Part, NodeId),
    after: Vec<(&'a Part, NodeId)>,
    /// The master's text style, for a placeholder.
    style: Option<&'static str>,
}

impl<'a> Levels<'a> {
    pub(super) fn all(&self) -> impl Iterator<Item = (&'a Part, NodeId)> + '_ {
        std::iter::once(self.own).chain(self.after.iter().copied())
    }

    pub(super) fn properties(&self) -> impl Iterator<Item = (&'a XmlDoc, NodeId)> + '_ {
        self.all()
            .filter_map(|(part, node)| Some((&part.doc, xml::child(&part.doc, node, "spPr")?)))
    }
}

impl<'c> Canvas<'c> {
    pub(super) fn levels<'a>(&'a self, source: Source<'a>, shape: &Shape) -> Levels<'a> {
        let own = (source.part, shape.node);
        match &shape.placeholder {
            Some(placeholder) if source.origin == Origin::Slide => {
                let (mut after, kind) = parts::chain(self.layout, placeholder);
                // A layout takes after its master alone, and a master after
                // nothing but its text styles.
                match self.page {
                    Page::Slide => {}
                    Page::Layout => after.retain(|(p, _)| p.name != self.layout.part.name),
                    Page::Master => after.clear(),
                }
                Levels {
                    own,
                    after,
                    style: Some(parts::text_style(&kind)),
                }
            }
            _ => Levels {
                own,
                after: Vec::new(),
                style: None,
            },
        }
    }

    /// Where the shape stands, from its own transform or its placeholder's.
    pub fn frame_of(&self, source: Source<'_>, shape: &Shape) -> Result<Option<Frame>, PptxError> {
        let doc = &source.part.doc;
        Ok(match shape.kind {
            ShapeKind::Frame => {
                xml::child(doc, shape.node, "xfrm").and_then(|x| shapes::frame(doc, x))
            }
            ShapeKind::ContentPart => {
                content_xfrm(doc, shape.node).and_then(|x| shapes::frame(doc, x))
            }
            ShapeKind::Group => xml::child(doc, shape.node, "grpSpPr")
                .and_then(|p| xml::a_child(doc, p, "xfrm"))
                .and_then(|x| shapes::frame(doc, x)),
            _ => self
                .levels(source, shape)
                .properties()
                .find_map(|(doc, p)| shapes::frame(doc, xml::a_child(doc, p, "xfrm")?)),
        })
    }

    /// The shape drawn in a box of `size`'s width and height at the origin.
    pub fn local(
        &self,
        source: Source<'_>,
        shape: &Shape,
        size: Frame,
        group: Option<GroupLook<'_>>,
    ) -> Result<(Local, Kind), PptxError> {
        match shape.kind {
            ShapeKind::Shape => Ok((self.sp(source, shape, size, group)?, Kind::Shape)),
            ShapeKind::Connector => Ok((self.sp(source, shape, size, group)?, Kind::Connector)),
            ShapeKind::Picture => self.pic(source, shape.node, size, group),
            ShapeKind::Frame => self.graphic(source, shape.node, size),
            ShapeKind::ContentPart => self.ink(source, shape, size),
            ShapeKind::Group => Ok((Local::default(), Kind::Group)),
        }
    }

    /// The raster picture a relationship of `part` names.
    pub fn picture(&self, part: &Part, id: &str) -> Option<Picture> {
        let target = part.target(id)?;
        if is_vector(self.package.content_type(target), target) {
            self.report(format!(
                "{}: a metafile is drawn only as a picture, not as a fill",
                target.as_str()
            ));
            return None;
        }
        match self.media.picture(self.package, target) {
            Ok(picture) => Some(picture),
            Err(why) => {
                self.report(why);
                None
            }
        }
    }

    fn geometry(&self, levels: &[(&XmlDoc, NodeId)], size: Frame) -> Result<Outline, PptxError> {
        let mut found = None;
        for &(doc, properties) in levels {
            found = Geometry::read(doc, properties)?;
            if found.is_some() {
                break;
            }
        }
        let (geometry, adjustments) =
            found.unwrap_or_else(|| (Geometry::Preset("rect".to_owned()), Adjustments::default()));
        let size = Size {
            width: size.rect.width,
            height: size.rect.height,
        };
        Ok(outline(&geometry, size, &adjustments)?)
    }

    /// The fill, line and effects of a shape: its own, else its
    /// placeholders', else its style's.
    pub(super) fn looks(
        &'c self,
        levels: &[(&XmlDoc, NodeId)],
        style: Option<&ShapeStyle>,
    ) -> Result<Looks<'c>, PptxError> {
        let base = self.palette();
        let mut fill = None;
        for &(doc, properties) in levels {
            fill = Fill::inside(doc, properties)?;
            if fill.is_some() {
                break;
            }
        }
        let fill = match (fill, style) {
            (Some(fill), _) => (fill, base),
            (None, Some(style)) => match self.theme.styled_fill(&style.fill, base)? {
                Some((fill, palette)) => (fill.clone(), palette),
                None => (Fill::None, base),
            },
            (None, None) => (Fill::None, base),
        };
        let mut line: Option<(Line, Palette<'c>)> = match style {
            Some(style) => self
                .theme
                .styled_line(&style.line, base)?
                .map(|(line, palette)| (line.clone(), palette)),
            None => None,
        };
        for &(doc, properties) in levels.iter().rev() {
            let Some(node) = xml::a_child(doc, properties, "ln") else {
                continue;
            };
            let own = Line::read(doc, node)?;
            line = Some(match line {
                Some((under, palette)) => (own.over(&under), palette),
                None => (own, base),
            });
        }
        let mut effects = None;
        for &(doc, properties) in levels {
            effects = read_effects(doc, properties)?.map(|e| (e, base));
            if effects.is_some() {
                break;
            }
        }
        if effects.is_none() {
            if let Some(reference) = style.and_then(|s| s.effect.as_ref()) {
                effects = self
                    .theme
                    .styled_effects(reference, base)?
                    .map(|(e, palette)| (e.to_vec(), palette));
            }
        }
        Ok(Looks {
            fill,
            line,
            effects,
        })
    }

    /// `steps` with the fill overlay of the shape's effects laid over its
    /// fill (20.1.8.29), and what else its effects ask that is not drawn
    /// reported.
    fn overlaid(
        &self,
        mut steps: Vec<Step>,
        levels: &[(&XmlDoc, NodeId)],
        outline: &Outline,
        around: &Surroundings<'_>,
    ) -> Result<Vec<Step>, PptxError> {
        for &(doc, properties) in levels {
            if xml::a_child(doc, properties, "effectDag").is_some() {
                self.report("an effect graph is not drawn".to_owned());
            }
            let Some(list) = xml::a_child(doc, properties, "effectLst") else {
                continue;
            };
            if xml::a_child(doc, list, "prstShdw").is_some() {
                self.report("a preset shadow is not drawn".to_owned());
            }
            let Some(overlay) = xml::a_child(doc, list, "fillOverlay") else {
                break;
            };
            let Some(fill) = Fill::inside(doc, overlay)? else {
                break;
            };
            let blend = match xml::attr(doc, overlay, "blend") {
                Some("mult") => BlendMode::Multiply,
                Some("screen") => BlendMode::Screen,
                Some("darken") => BlendMode::Darken,
                Some("lighten") => BlendMode::Lighten,
                _ => BlendMode::Normal,
            };
            let over = shape_steps(outline, &fill, None, around)?;
            steps.push(Step::Group {
                steps: over,
                opacity: 1.0,
                blend,
                clip: None,
                effects: Vec::new(),
            });
            // The overlay blends with the shape's fill, not with what is
            // behind the shape.
            return Ok(vec![group(steps, None)]);
        }
        Ok(steps)
    }

    fn effected(
        &self,
        steps: Vec<Step>,
        effects: Option<(Vec<EffectSpec>, Palette<'_>)>,
        size: Frame,
    ) -> Result<Vec<Step>, PptxError> {
        let Some((specs, palette)) = effects else {
            return Ok(steps);
        };
        let effects = shape_effects(&specs, size.rect, &palette)?;
        Ok(with_effects(steps, effects))
    }

    fn sp(
        &self,
        source: Source<'_>,
        shape: &Shape,
        size: Frame,
        group: Option<GroupLook<'_>>,
    ) -> Result<Local, PptxError> {
        let levels = self.levels(source, shape);
        let properties: Vec<_> = levels.properties().collect();
        let mut style = None;
        for (part, node) in levels.all() {
            style = Canvas::style(part, node)?;
            if style.is_some() {
                break;
            }
        }
        let outline = self.geometry(&properties, size)?;
        let mut looks = self.looks(&properties, style.as_ref())?;
        let part = source.part;
        let pictures = |id: &str| self.picture(part, id);
        // A picture fill's relationship belongs to the part that says it.
        if let Fill::Picture(_) = looks.fill.0 {
            let owner = levels.all().find(|&(p, n)| {
                xml::child(&p.doc, n, "spPr")
                    .is_some_and(|s| xml::a_child(&p.doc, s, "blipFill").is_some())
            });
            if let Some((owner, _)) = owner.filter(|&(p, _)| !std::ptr::eq(p, part)) {
                let pictures = |id: &str| self.picture(owner, id);
                return self.sp_drawn(
                    source, shape, size, group, &levels, outline, looks, style, &pictures,
                );
            }
        }
        // The background shows through, with anything that lies between.
        if xml::flag(&part.doc, shape.node, "useBgFill") == Some(true) {
            self.report(format!(
                "{}: filled with the background, shown as see-through",
                shape.name
            ));
            looks.fill = (Fill::None, self.palette());
        }
        self.sp_drawn(
            source, shape, size, group, &levels, outline, looks, style, &pictures,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn sp_drawn(
        &self,
        source: Source<'_>,
        shape: &Shape,
        size: Frame,
        group: Option<GroupLook<'_>>,
        levels: &Levels<'_>,
        outline: Outline,
        looks: Looks<'_>,
        style: Option<ShapeStyle>,
        pictures: &dyn Fn(&str) -> Option<Picture>,
    ) -> Result<Local, PptxError> {
        let (fill, fill_palette) = &looks.fill;
        let blank = Fill::Solid(Colour::srgb([0; 3]));
        let emphasis = self.emphasis;
        let fill = match fill {
            Fill::None if emphasis.is_some_and(Emphasis::fills) => &blank,
            own => own,
        };
        let themed = self.styled_three_d(style.as_ref());
        let around = Surroundings {
            palette: *fill_palette,
            frame: size,
            group: group.map(|g| (g.fill, self.palette(), Frame::upright(g.rect))),
            pictures,
        };
        let text_only = matches!(
            self.part,
            TargetPart::Paragraphs(..) | TargetPart::Characters(..)
        );
        let mut steps = Vec::new();
        if !text_only {
            steps = shape_steps(&outline, fill, None, &around)?;
            steps = self.overlaid(
                steps,
                &levels.properties().collect::<Vec<_>>(),
                &outline,
                &around,
            )?;
            if let Some(emphasis) = emphasis {
                emphasis.recolour(emphasis::FILL, &mut steps, false);
            }
            if let Some((line, palette)) = &looks.line {
                let around = Surroundings {
                    palette: *palette,
                    ..around
                };
                let mut lines = shape_steps(&outline, &Fill::None, Some(line), &around)?;
                if let Some(emphasis) = emphasis {
                    emphasis.recolour(emphasis::LINE, &mut lines, false);
                }
                steps.extend(lines);
            }
        }
        let face = steps.len();
        let mut texts = Vec::new();
        let doc = &source.part.doc;
        let body = xml::child(doc, shape.node, "txBody");
        if let Some(body) = body {
            if has_text_effects(doc, body) {
                self.report("effects on text are not drawn".to_owned());
            }
            // A diagram's drawing says where its text stands in the diagram,
            // and how it is turned from the shape.
            let said = xml::child(doc, shape.node, "txXfrm").and_then(|x| shapes::frame(doc, x));
            let rect =
                said.zip(self.frame_of(source, shape)?)
                    .map_or(outline.text_box, |(text, own)| Rect {
                        x: text.rect.x - own.rect.x,
                        y: text.rect.y - own.rect.y,
                        ..text.rect
                    });
            let mut place = if size.flip_horizontal != size.flip_vertical {
                TextPlace::mirrored(rect)
            } else {
                TextPlace::upright(rect)
            };
            if let Some(turn) = said.map(|t| t.rotation).filter(|&r| r != 0.0) {
                let about = Frame {
                    rect,
                    rotation: turn,
                    flip_horizontal: false,
                    flip_vertical: false,
                };
                place.transform = composed(&place.transform, &turn_of(&about));
            }
            let style_text = style.map(style_text).unwrap_or_default();
            let inherited = self.inherited(levels);
            let number = self.slide_number;
            let now = self.now;
            let fields = |kind: &str| crate::fields::text(kind, number, now);
            let mut text = read_text(
                &TextSource {
                    doc,
                    body,
                    inherited: &inherited,
                    style: &style_text,
                },
                &TextContext {
                    theme: self.theme,
                    fonts: self.fonts,
                    fields: &fields,
                    pictures,
                },
            )?;
            for problem in &text.problems {
                self.report(problem.clone());
            }
            if let Some(emphasis) = emphasis {
                emphasis.restyle(&mut text, self.part);
            }
            let layout = set_text(&text, place.rect, self.fonts)?;
            // A body with no text draws nothing, and is kept for the caret.
            let letters = self.part != TargetPart::Background
                && !shapes::plain_text(doc, body).trim().is_empty();
            if letters {
                let shown = reveal(&layout, &run_starts(&text), self.part);
                let mut drawn = text_steps(&text, &shown, self.fonts, &place, &around)?;
                if let Some(emphasis) = emphasis {
                    let marked = text.looks.iter().flatten().any(|l| l.highlight.is_some());
                    emphasis.recolour(emphasis::LETTERS, &mut drawn, marked);
                }
                steps.extend(drawn);
            }
            texts.push(LocalText {
                layout,
                at: place.transform,
                cell: None,
                text,
                size: (place.rect.width, place.rect.height),
            });
        }
        let levels: Vec<_> = levels.properties().chain(themed).collect();
        if let Some(depth) = self.depth(&levels, *fill_palette)? {
            let on_face = depth.face(&size);
            for text in &mut texts {
                text.at = composed(&text.at, &on_face);
            }
            let mut left_out = false;
            steps = depth.draw(steps, face, &outline, &size, &mut left_out)?;
            if left_out {
                self.report("3-D effects are not drawn".to_owned());
            }
        }
        // A shape's effects fall on its letters where it has no fill or line
        // to take them.
        let bare = matches!(fill, Fill::None) && looks.line.is_none();
        let steps = if text_only && !bare {
            steps
        } else {
            self.effected(steps, looks.effects, size)?
        };
        Ok(Local { steps, texts })
    }

    /// What a shape's text inherits from, nearest first: its placeholders,
    /// the master's text style and the presentation's default (19.7.10).
    fn inherited<'a>(&'a self, levels: &Levels<'a>) -> Vec<Inherited<'a>> {
        let mut inherited: Vec<Inherited<'a>> = levels
            .after
            .iter()
            .filter_map(|&(part, node)| {
                let body = xml::child(&part.doc, node, "txBody")?;
                Some(Inherited {
                    doc: &part.doc,
                    body_properties: xml::a_child(&part.doc, body, "bodyPr"),
                    list_style: xml::a_child(&part.doc, body, "lstStyle"),
                })
            })
            .collect();
        if let Some(name) = levels.style {
            let doc = &self.layout.master.part.doc;
            // A notes master has one style, for the notes themselves.
            let node = if xml::local(doc, doc.root()) == "notesMaster" {
                (name == "bodyStyle")
                    .then(|| xml::child(doc, doc.root(), "notesStyle"))
                    .flatten()
            } else {
                xml::path(doc, doc.root(), &["txStyles", name])
            };
            if let Some(node) = node {
                inherited.push(Inherited {
                    doc,
                    body_properties: None,
                    list_style: Some(node),
                });
            }
        }
        inherited.extend(self.default_text());
        inherited
    }

    pub fn default_text(&self) -> Option<Inherited<'_>> {
        let doc = &self.presentation.part.doc;
        Some(Inherited {
            doc,
            body_properties: None,
            list_style: Some(xml::child(doc, doc.root(), "defaultTextStyle")?),
        })
    }

    pub fn pic(
        &self,
        source: Source<'_>,
        node: NodeId,
        size: Frame,
        group: Option<GroupLook<'_>>,
    ) -> Result<(Local, Kind), PptxError> {
        let part = source.part;
        let doc = &part.doc;
        let properties: Vec<_> = xml::child(doc, node, "spPr")
            .map(|p| (doc, p))
            .into_iter()
            .collect();
        let style = Canvas::style(part, node)?;
        let outline = self.geometry(&properties, size)?;
        let looks = self.looks(&properties, style.as_ref())?;
        let pictures = |id: &str| self.picture(part, id);
        let around = Surroundings {
            palette: looks.fill.1,
            frame: size,
            group: group.map(|g| (g.fill, self.palette(), Frame::upright(g.rect))),
            pictures: &pictures,
        };
        let line = looks.line.as_ref();
        let picture = xml::child(doc, node, "blipFill")
            .map(|b| Fill::read(doc, b))
            .transpose()?
            .flatten();
        let media = xml::child(doc, node, "nvPicPr")
            .and_then(|n| xml::child(doc, n, "nvPr"))
            .is_some_and(|n| {
                ["videoFile", "audioFile", "quickTimeFile", "wavAudioFile"]
                    .iter()
                    .any(|name| xml::a_child(doc, n, name).is_some())
            });
        let kind = if media { Kind::Media } else { Kind::Picture };
        let Some(Fill::Picture(picture)) = picture else {
            self.report("a picture names no picture".to_owned());
            return Ok((self.outline("Picture", size)?, kind));
        };
        let vector = part
            .target(&picture.relationship)
            .filter(|t| is_vector(self.package.content_type(t), t));
        let mut steps = match vector {
            Some(target) => {
                let mut steps = shape_steps(&outline, &looks.fill.0, None, &around)?;
                steps.push(self.metafile(&self.package.part(target)?, &picture, size.rect)?);
                steps
            }
            None => picture_steps(
                &outline,
                &Fill::Picture(picture),
                &looks.fill.0,
                None,
                &around,
            )?,
        };
        if let Some((line, palette)) = line {
            let around = Surroundings {
                palette: *palette,
                ..around
            };
            for one in outline.paths.iter().filter(|p| p.stroke) {
                steps.extend(line_step(line, one.path.clone(), &around)?);
            }
        }
        let solid: Vec<_> = properties
            .iter()
            .copied()
            .chain(self.styled_three_d(style.as_ref()))
            .collect();
        if let Some(depth) = self.depth(&solid, looks.fill.1)? {
            // A picture is placed as a whole, so a perspective does not narrow
            // its far side.
            let mut left_out = depth.in_perspective();
            let face = steps.len();
            steps = depth.draw(steps, face, &outline, &size, &mut left_out)?;
            if left_out {
                self.report("3-D effects are not drawn".to_owned());
            }
        }
        Ok((
            Local {
                steps: self.effected(steps, looks.effects, size)?,
                texts: Vec::new(),
            },
            kind,
        ))
    }

    /// A metafile or SVG stretched over `rect`, less what is cropped.
    fn metafile(&self, bytes: &[u8], fill: &PictureFill, rect: Rect) -> Result<Step, PptxError> {
        let read = kernkraft_metafile::read(
            bytes,
            self.fonts,
            &Default::default(),
            &kernkraft_fs::NoProgress,
        );
        let picture = match read {
            Ok(picture) => picture,
            Err(error) => {
                self.report(format!("a metafile cannot be read: {error}"));
                let outline = self.outline("Picture", Frame::upright(rect))?;
                return Ok(group(outline.steps, None));
            }
        };
        for skipped in &picture.skipped {
            self.report(format!("in a metafile, not drawn: {}", skipped.what));
        }
        let crop = fill.source;
        let scale = |whole: f64, size: f64, cut: f64| {
            let shown = size * (1.0 - cut);
            if shown > 0.0 {
                whole / shown
            } else {
                0.0
            }
        };
        let sx = scale(rect.width, picture.width, crop.left + crop.right);
        let sy = scale(rect.height, picture.height, crop.top + crop.bottom);
        let by = Transform {
            xx: sx,
            yy: sy,
            x0: rect.x - crop.left * picture.width * sx,
            y0: rect.y - crop.top * picture.height * sy,
            ..Transform::default()
        };
        Ok(group(
            kernkraft_drawing::turned(picture.steps, &by),
            Some(Path::rect(rect)),
        ))
    }

    /// A grey frame naming what is not drawn.
    pub fn outline(&self, label: &str, size: Frame) -> Result<Local, PptxError> {
        let grey = "<a:solidFill><a:srgbClr val=\"808080\"/></a:solidFill>";
        let text = format!(
            "<a:sp xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\">\
             <a:spPr><a:ln w=\"9525\">{grey}<a:prstDash val=\"dash\"/></a:ln></a:spPr>\
             <a:txBody><a:bodyPr anchor=\"ctr\"/><a:p><a:pPr algn=\"ctr\"/>\
             <a:r><a:rPr sz=\"1400\">{grey}</a:rPr><a:t>{label}</a:t></a:r></a:p></a:txBody></a:sp>"
        );
        let doc = XmlDoc::parse(Arc::from(text.into_bytes()), self.limits)?;
        let missing = |what: &str| PptxError::Malformed {
            part: "outline".to_owned(),
            why: what.to_owned(),
        };
        let properties = xml::a_child(&doc, doc.root(), "spPr").ok_or_else(|| missing("spPr"))?;
        let body = xml::a_child(&doc, doc.root(), "txBody").ok_or_else(|| missing("txBody"))?;
        let looks = self.looks(&[(&doc, properties)], None)?;
        let outline = self.geometry(&[], size)?;
        let pictures = |_: &str| None;
        let around = Surroundings {
            palette: self.palette(),
            frame: size,
            group: None,
            pictures: &pictures,
        };
        let line = looks.line.as_ref().map(|(line, _)| line);
        let mut steps = shape_steps(&outline, &Fill::None, line, &around)?;
        let style = StyleText::default();
        let text = read_text(
            &TextSource {
                doc: &doc,
                body,
                inherited: &[],
                style: &style,
            },
            &TextContext {
                theme: self.theme,
                fonts: self.fonts,
                fields: &|_| None,
                pictures: &pictures,
            },
        )?;
        let place = TextPlace::upright(outline.text_box);
        let layout = set_text(&text, place.rect, self.fonts)?;
        steps.extend(text_steps(&text, &layout, self.fonts, &place, &around)?);
        Ok(Local {
            steps,
            texts: Vec::new(),
        })
    }
}

pub(super) struct Looks<'a> {
    pub(super) fill: (Fill, Palette<'a>),
    pub(super) line: Option<(Line, Palette<'a>)>,
    pub(super) effects: Option<(Vec<EffectSpec>, Palette<'a>)>,
}

fn group(steps: Vec<Step>, clip: Option<Path>) -> Step {
    Step::Group {
        steps,
        opacity: 1.0,
        blend: BlendMode::Normal,
        clip,
        effects: Vec::new(),
    }
}

/// What a shape's style says of its text (19.3.1.46, `fontRef`).
fn style_text(style: ShapeStyle) -> StyleText {
    StyleText {
        typeface: match style.font {
            ThemeFont::Major => Some("+mj-lt".to_owned()),
            ThemeFont::Minor => Some("+mn-lt".to_owned()),
            ThemeFont::None => None,
        },
        colour: style.font_colour,
        ..StyleText::default()
    }
}

/// Whether any run under `node` asks for effects of its own.
fn has_text_effects(doc: &XmlDoc, node: NodeId) -> bool {
    let asks = xml::local(doc, node) == "rPr"
        && xml::a_child(doc, node, "effectLst")
            .is_some_and(|list| doc.children(list).next().is_some());
    asks || doc.children(node).any(|c| has_text_effects(doc, c))
}
