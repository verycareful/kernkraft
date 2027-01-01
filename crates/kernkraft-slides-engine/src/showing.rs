// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The slide show and what it draws: moves through it, the frames of its
//! animations and transitions, and pictures of a slide at any moment. Places
//! are slide points, transforms `[a, b, c, d, e, f]` as a canvas takes them
//! (`x' = a x + c y + e`, `y' = b x + d y + f`) and colours sRGB bytes
//! `[r, g, b, a]`.

use std::sync::Arc;

use kernkraft_drawing::{composed, turn_of, turned, Frame as Box2d, LinearRgba};
use kernkraft_opc::Limits;
use kernkraft_pdf_engine::{Fields, JobId, WireError};
use kernkraft_pptx::{
    Blank, ClipKind, ClipSource, ClipStart, Deck, EffectClass, EffectInfo, EffectStart, Fired,
    Frame, MediaClip, Morph, Origin, PieceFrame, Refusal, ShapeFrame, Show, ShowMove, ShowStart,
    ShowState, Side, SlideId, TargetPart, Timeline, Transition, TransitionKind,
};
use kernkraft_scene::{BlendMode, FillRule, LayerId, Paint, Path, Rect, Rgba, Step, Transform};
use kernkraft_vba::{click_handler, Project};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::{cancelled, object, picture, wire, Engine, Session, SlideRequest};

/// What a session keeps of its show and of the last pictures asked for.
#[derive(Default)]
pub(crate) struct Showing {
    pub(crate) show: Option<Show>,
    /// The animations of a slide, read at a revision of the deck.
    timeline: Option<(u32, u64, Arc<Timeline>)>,
    /// A Morph between two slides, worked out at a revision of the deck.
    morph: Option<(u32, u32, u64, Arc<Morph>)>,
}

/// A part of a shape an animation moves on its own.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum PartRequest {
    /// The shape without its text.
    Background,
    /// The text of the paragraphs `from` to `to`, both included, from 0.
    Paragraphs { from: u32, to: u32 },
    /// The characters `from` to `to`, counted through the whole text.
    Characters { from: u32, to: u32 },
    /// The shape of this id inside a group, drawn alone.
    Member { shape: u32 },
}

impl From<PartRequest> for TargetPart {
    fn from(part: PartRequest) -> TargetPart {
        match part {
            PartRequest::Background => TargetPart::Background,
            PartRequest::Paragraphs { from, to } => TargetPart::Paragraphs(from, to),
            PartRequest::Characters { from, to } => TargetPart::Characters(from, to),
            PartRequest::Member { shape } => TargetPart::Member(shape),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum ShowOp {
    /// Begins a show, ending one under way.
    Start {
        /// The slide to begin on, else the first shown.
        from: Option<u32>,
        /// The custom show to play.
        custom: Option<u32>,
        #[serde(default)]
        presenter: bool,
    },
    Next,
    Previous,
    GoTo {
        slide: u32,
    },
    /// A click on a shape, at `at` in slide points.
    Click {
        origin: ClickOrigin,
        shape: u32,
        at: Option<[f64; 2]>,
    },
    /// A click on no shape.
    ClickThrough,
    /// Blanks the screen, or shows it again.
    Blank {
        colour: BlankColour,
    },
    Stop,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ClickOrigin {
    Master,
    Layout,
    Slide,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BlankColour {
    Black,
    White,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShowRequest {
    pub handle: i64,
    pub op: ShowOp,
}

/// A sequence started by clicking a shape, as the show's answer lists it, with
/// the time it has run.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FiredRequest {
    pub sequence: usize,
    pub clicks: usize,
    pub ms: f64,
}

/// Which moment of a slide: `step` clicks made (all of them where `None`),
/// `ms` into the last (finished where `None`).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FrameRequest {
    pub handle: i64,
    pub slide: u32,
    pub step: Option<usize>,
    pub ms: Option<f64>,
    #[serde(default)]
    pub fired: Vec<FiredRequest>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TransitionRequest {
    pub handle: i64,
    /// The slide arriving, whose transition plays.
    pub slide: u32,
    /// The moment to give pieces for, none where only the kind is wanted.
    pub ms: Option<f64>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StillRequest {
    pub handle: i64,
    pub slide: u32,
    pub step: Option<usize>,
    pub ms: Option<f64>,
    #[serde(default)]
    pub fired: Vec<FiredRequest>,
    /// The picture's width in pixels.
    pub width: u32,
    pub job: Option<JobId>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MorphPictureRequest {
    pub handle: i64,
    pub from: u32,
    pub to: u32,
    pub ms: f64,
    pub width: u32,
    pub job: Option<JobId>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MediaBytesRequest {
    pub handle: i64,
    pub slide: u32,
    pub shape: u32,
    pub from: u64,
    pub length: u64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CaptionRequest {
    pub handle: i64,
    pub slide: u32,
    pub shape: u32,
    /// Which of the clip's captions, from 0.
    pub index: usize,
}

fn effect_fields(effect: &EffectInfo) -> Value {
    json!({
        "shape": effect.shape,
        "paragraphs": effect.paragraphs.map(|(a, b)| [a, b]),
        "trigger": effect.trigger,
        "start": match effect.start {
            EffectStart::OnClick => "onClick",
            EffectStart::WithPrevious => "withPrevious",
            EffectStart::AfterPrevious => "afterPrevious",
        },
        "class": match effect.class {
            EffectClass::Entrance => "entrance",
            EffectClass::Emphasis => "emphasis",
            EffectClass::Exit => "exit",
            EffectClass::Path => "path",
            EffectClass::Media => "media",
        },
        "preset": effect.preset,
        "effect": effect.effect,
        "option": effect.option,
        "duration": effect.duration,
        "delay": effect.delay,
        "path": effect.path,
    })
}

fn clip_fields(clip: &MediaClip) -> Value {
    let source = match &clip.source {
        ClipSource::Embedded { content_type, size } => {
            json!({ "embedded": true, "contentType": content_type, "size": size })
        }
        ClipSource::Linked(address) => json!({ "embedded": false, "address": address }),
    };
    let captions: Vec<Value> = clip
        .captions
        .iter()
        .map(|c| json!({ "label": c.label, "language": c.language }))
        .collect();
    json!({
        "shape": clip.shape,
        "name": clip.name,
        "kind": match clip.kind {
            ClipKind::Audio => "audio",
            ClipKind::Video => "video",
        },
        "source": source,
        "trimStart": clip.trim_start,
        "trimEnd": clip.trim_end,
        "fadeIn": clip.fade_in,
        "fadeOut": clip.fade_out,
        "volume": clip.volume,
        "mute": clip.mute,
        "start": match clip.start {
            ClipStart::WhenClicked => "whenClicked",
            ClipStart::InClickSequence => "inClickSequence",
            ClipStart::Automatically => "automatically",
        },
        "loop": clip.looping,
        "acrossSlides": clip.across_slides,
        "hideWhenStopped": clip.hide_when_stopped,
        "fullScreen": clip.full_screen,
        "captions": captions,
    })
}

/// Whole numbers of milliseconds, `null` for no end.
fn time(ms: f64) -> Value {
    json!(ms.is_finite().then_some(ms))
}

/// What a click on a control of the slide comes to: where its module handles
/// the click, the answer a link to a macro gets, so that the app shows the
/// code and asks; otherwise nothing.
fn control_click(deck: &mut Deck, slide: SlideId, shape: u32) -> Result<ShowMove, WireError> {
    let Some(bytes) = deck.macro_project().map_err(|e| wire(&e))? else {
        return Ok(ShowMove::Stay);
    };
    let Some(control) = deck
        .controls(slide)
        .map_err(|e| wire(&e))?
        .into_iter()
        .find(|c| c.shape == shape)
    else {
        return Ok(ShowMove::Stay);
    };
    let unread = |e: &dyn std::fmt::Display| WireError::new("MacroProject", e.to_string());
    let project = Project::read(bytes, &Limits::default()).map_err(|e| unread(&e))?;
    let handler = click_handler(&project, slide, &control.name).map_err(|e| unread(&e))?;
    Ok(handler.map_or(ShowMove::Stay, |name| {
        ShowMove::Refused(Refusal::Macro(name))
    }))
}

fn refusal(why: Refusal) -> Value {
    let (why, name) = match why {
        Refusal::Program => ("program", None),
        Refusal::Macro(name) => ("macro", Some(name)),
        Refusal::File => ("file", None),
        Refusal::Unknown => ("unknown", None),
    };
    json!({ "type": "refused", "why": why, "macro": name })
}

fn blank(blank: Option<Blank>) -> Option<&'static str> {
    blank.map(|b| match b {
        Blank::Black => "black",
        Blank::White => "white",
    })
}

fn moved(done: ShowMove) -> Value {
    match done {
        ShowMove::Stay => json!({ "type": "stay" }),
        ShowMove::Step => json!({ "type": "step" }),
        ShowMove::Fired => json!({ "type": "fired" }),
        ShowMove::Slide { from, to, forward } => json!({
            "type": "slide",
            "from": from.map(|id| id.0),
            "to": to.0,
            "forward": forward,
        }),
        ShowMove::End => json!({ "type": "end" }),
        ShowMove::Exit => json!({ "type": "exit" }),
        ShowMove::Url(url) => json!({ "type": "url", "url": url }),
        ShowMove::Media(shape) => json!({ "type": "media", "shape": shape }),
        ShowMove::Blank(to) => json!({ "type": "blank", "colour": blank(to) }),
        ShowMove::Refused(why) => refusal(why),
        // Answered as what it comes to before it is sent.
        ShowMove::Control(_) => json!({ "type": "stay" }),
    }
}

fn transition_fields(found: &Transition) -> Value {
    json!({
        "kind": found.kind.name(),
        "duration": found.duration,
        "onClick": found.on_click,
        "after": found.after,
        "morph": found.kind == TransitionKind::Morph,
    })
}

/// Where a show stands, with what `done` did.
pub(crate) fn standing(show: &Show, deck: &Deck, done: ShowMove) -> Result<Fields, WireError> {
    let state = show.state();
    let timeline = show.timeline();
    let slide = show.slide();
    let fired: Vec<Value> = state
        .fired
        .iter()
        .map(|f| {
            let duration = timeline.map_or(0.0, |t| t.fired_duration(f.sequence, f.clicks));
            json!({ "sequence": f.sequence, "clicks": f.clicks, "duration": time(duration) })
        })
        .collect();
    let triggers: Vec<Value> = timeline
        .map(|t| t.triggers())
        .unwrap_or_default()
        .into_iter()
        .map(|(shape, clicks)| json!({ "shape": shape, "clicks": clicks }))
        .collect();
    let transition = slide
        .map(|id| deck.transition(id))
        .transpose()
        .map_err(|e| wire(&e))?;
    Ok(object(json!({
        "move": moved(done),
        "slide": slide.map(|id| id.0),
        "step": state.step,
        "clicks": timeline.map_or(0, Timeline::clicks),
        "duration": time(timeline.map_or(0.0, |t| t.duration(state.step))),
        "fired": fired,
        "triggers": triggers,
        "following": show.following(deck).map(|id| id.0),
        "advanceAfter": show.advance_after(deck).map_err(|e| wire(&e))?,
        "transition": transition.as_ref().map(transition_fields),
        "blank": blank(show.blanked()),
        "presenter": show.is_presenter(),
        "kiosk": show.is_kiosk(),
    })))
}

fn state_of(timeline: &Timeline, step: Option<usize>, fired: &[FiredRequest]) -> ShowState {
    ShowState {
        step: step.unwrap_or_else(|| timeline.clicks()),
        fired: fired
            .iter()
            .map(|f| Fired {
                sequence: f.sequence,
                clicks: f.clicks,
                ms: f.ms,
            })
            .collect(),
    }
}

/// The animations of a slide, read once for each revision of the deck.
fn timeline(session: &mut Session, slide: u32) -> Result<Arc<Timeline>, WireError> {
    if let Some((of, revision, found)) = &session.showing.timeline {
        if *of == slide && *revision == session.revision {
            return Ok(found.clone());
        }
    }
    let found = Arc::new(
        session
            .edit
            .deck_mut()
            .timeline(SlideId(slide))
            .map_err(|e| wire(&e))?,
    );
    session.showing.timeline = Some((slide, session.revision, found.clone()));
    Ok(found)
}

/// The slide at the moment asked for.
fn moment(
    session: &mut Session,
    slide: u32,
    step: Option<usize>,
    ms: Option<f64>,
    fired: &[FiredRequest],
) -> Result<(Arc<Timeline>, ShowState, Frame), WireError> {
    let timeline = timeline(session, slide)?;
    let state = state_of(&timeline, step, fired);
    let frame = timeline.at(&state, ms.unwrap_or(f64::MAX));
    Ok((timeline, state, frame))
}

fn bytes(colour: Option<LinearRgba>) -> Value {
    json!(colour.map(|c| {
        let c = c.to_rgba();
        [c.r, c.g, c.b, c.a]
    }))
}

fn six(t: &Transform) -> [f64; 6] {
    [t.xx, t.yx, t.xy, t.yy, t.x0, t.y0]
}

fn part_fields(part: TargetPart) -> Value {
    match part {
        TargetPart::Shape => Value::Null,
        TargetPart::Background => json!({ "type": "background" }),
        TargetPart::Paragraphs(from, to) => {
            json!({ "type": "paragraphs", "from": from, "to": to })
        }
        TargetPart::Characters(from, to) => {
            json!({ "type": "characters", "from": from, "to": to })
        }
        TargetPart::Member(shape) => json!({ "type": "member", "shape": shape }),
    }
}

fn piece_fields(piece: &PieceFrame) -> Value {
    let tints: Vec<Value> = piece
        .tints
        .iter()
        .map(|t| {
            json!({
                "attribute": t.attribute,
                "from": bytes(t.from),
                "to": bytes(t.to),
                "shift": t.shift,
                "progress": t.progress,
            })
        })
        .collect();
    let b = piece.bounds;
    let clip: Option<Vec<Vec<[f64; 2]>>> = piece.clip.as_ref().map(|areas| {
        areas
            .iter()
            .map(|a| a.iter().map(|&(x, y)| [x, y]).collect())
            .collect()
    });
    json!({
        "part": piece.part.map(part_fields),
        "bounds": [b.x, b.y, b.width, b.height],
        "visible": piece.visible,
        "opacity": piece.opacity,
        "transform": six(&piece.transform),
        "clip": clip,
        "tints": tints,
        "styles": piece.styles,
    })
}

fn shape_fields(shape: &ShapeFrame) -> Value {
    json!({
        "layer": shape.layer,
        "shape": shape.shape,
        "pieces": shape.pieces.iter().map(piece_fields).collect::<Vec<_>>(),
    })
}

/// One layer of `steps` over white, as PowerPoint shows a slide with no
/// background.
fn over_white(
    steps: Vec<Step>,
    width: f64,
    height: f64,
) -> Result<kernkraft_scene::Layer, WireError> {
    let white = Rgba {
        r: 255,
        g: 255,
        b: 255,
        a: 255,
    };
    let mut all = vec![Step::Fill {
        path: Path::rect(Rect {
            x: 0.0,
            y: 0.0,
            width,
            height,
        }),
        paint: Paint::Solid(white),
        rule: FillRule::NonZero,
    }];
    all.extend(steps);
    kernkraft_scene::Layer::new(LayerId(0), all).map_err(|e| WireError::new("Scene", e.to_string()))
}

/// The steps of a Morph's frame, each layer carried from where it was drawn to
/// where it stands.
fn morph_steps(morph: &Morph, ms: f64) -> Result<Vec<Step>, WireError> {
    let ratio = |now: f64, was: f64| if was > 0.0 { now / was } else { 1.0 };
    let mut steps = Vec::new();
    for layer in morph.at(ms).map_err(|e| wire(&e))?.layers {
        let (drawn, rect) = (layer.drawn, layer.rect);
        let (sx, sy) = (
            ratio(rect.width, drawn.width),
            ratio(rect.height, drawn.height),
        );
        let carry = Transform {
            xx: sx,
            xy: 0.0,
            x0: rect.x - sx * drawn.x,
            yx: 0.0,
            yy: sy,
            y0: rect.y - sy * drawn.y,
        };
        let turn = turn_of(&Box2d {
            rect,
            rotation: layer.rotation,
            flip_horizontal: layer.flip_horizontal,
            flip_vertical: layer.flip_vertical,
        });
        steps.push(Step::Group {
            steps: turned(layer.scene.steps, &composed(&carry, &turn)),
            opacity: layer.opacity.clamp(0.0, 1.0),
            blend: BlendMode::Normal,
            clip: None,
            effects: Vec::new(),
        });
    }
    Ok(steps)
}

impl Engine {
    /// Moves through a show. The answer has `move`, `slide`, `step`,
    /// `clicks`, `duration` of the step (none where it runs until the next
    /// click), `fired`, `triggers`, `following`, `advanceAfter`,
    /// `transition` of the slide on screen, `blank`, `presenter` and `kiosk`.
    pub fn show(&self, request: ShowRequest) -> Result<Fields, WireError> {
        self.sessions.with(request.handle, |session| {
            if let ShowOp::Start {
                from,
                custom,
                presenter,
            } = request.op
            {
                let start = ShowStart {
                    from: from.map(SlideId),
                    custom,
                    presenter,
                };
                let deck = session.edit.deck_mut();
                let (show, done) = Show::start(deck, start).map_err(|e| wire(&e))?;
                let fields = standing(&show, deck, done)?;
                session.showing.show = Some(show);
                return Ok(fields);
            }
            if matches!(request.op, ShowOp::Stop) {
                session.showing.show = None;
                return Ok(object(
                    json!({ "move": moved(ShowMove::Exit), "slide": null }),
                ));
            }
            let show = session
                .showing
                .show
                .as_mut()
                .ok_or_else(|| WireError::bad_request("no show has been started"))?;
            let deck = session.edit.deck_mut();
            let done = match request.op {
                ShowOp::Next => show.next(deck),
                ShowOp::Previous => show.previous(deck),
                ShowOp::GoTo { slide } => show.go_to(deck, SlideId(slide)),
                ShowOp::Click { origin, shape, at } => {
                    let origin = match origin {
                        ClickOrigin::Master => Origin::Master,
                        ClickOrigin::Layout => Origin::Layout,
                        ClickOrigin::Slide => Origin::Slide,
                    };
                    show.click(deck, origin, shape, at.map(|[x, y]| (x, y)))
                }
                ShowOp::ClickThrough => show.click_through(deck),
                ShowOp::Blank { colour } => Ok(show.blank(match colour {
                    BlankColour::Black => Blank::Black,
                    BlankColour::White => Blank::White,
                })),
                ShowOp::Start { .. } | ShowOp::Stop => Ok(ShowMove::Stay),
            }
            .map_err(|e| wire(&e))?;
            let done = match (done, show.slide()) {
                (ShowMove::Control(shape), Some(slide)) => control_click(deck, slide, shape)?,
                (done, _) => done,
            };
            standing(show, deck, done)
        })
    }

    /// What the animations of a slide change at a moment: `duration` of the
    /// step, and for each shape they move, show or hide its `pieces`, each
    /// drawn by `slides_render` with its `part`, clipped to `clip` and placed
    /// by `transform`.
    pub fn frame(&self, request: FrameRequest) -> Result<Fields, WireError> {
        self.sessions.with(request.handle, |session| {
            let (timeline, state, frame) = moment(
                session,
                request.slide,
                request.step,
                request.ms,
                &request.fired,
            )?;
            let shapes = session
                .edit
                .deck_mut()
                .shape_frames(SlideId(request.slide), &frame)
                .map_err(|e| wire(&e))?;
            Ok(object(json!({
                "duration": time(timeline.duration(state.step)),
                "layers": shapes.iter().map(shape_fields).collect::<Vec<_>>(),
            })))
        })
    }

    /// The transition by which a slide arrives: `kind`, `duration`,
    /// `onClick`, `after` and `morph`; with `ms`, the `pieces` of the two
    /// slides' pictures in paint order over black, each a polygon of
    /// `[source x, source y, x, y]` in fractions of the slide, and `flash`, a
    /// white veil over them.
    pub fn transition(&self, request: TransitionRequest) -> Result<Fields, WireError> {
        self.sessions.with(request.handle, |session| {
            let found = session
                .edit
                .deck()
                .transition(SlideId(request.slide))
                .map_err(|e| wire(&e))?;
            let mut fields = object(transition_fields(&found));
            let Some(ms) = request.ms else {
                return Ok(fields);
            };
            let frame = found.at(ms);
            let pieces: Vec<Value> = frame
                .pieces
                .iter()
                .map(|p| {
                    let side = match p.side {
                        Side::From => "from",
                        Side::To => "to",
                    };
                    let vertices: Vec<[f64; 4]> = p
                        .vertices
                        .iter()
                        .map(|v| [v.source.0, v.source.1, v.at.0, v.at.1])
                        .collect();
                    json!({
                        "side": side,
                        "vertices": vertices,
                        "opacity": p.opacity,
                        "shade": p.shade,
                    })
                })
                .collect();
            fields.insert("pieces".to_owned(), json!(pieces));
            fields.insert("flash".to_owned(), json!(frame.flash));
            Ok(fields)
        })
    }

    /// The whole slide at a moment of its animations, over white.
    pub fn still(&self, request: StillRequest) -> Result<(Fields, Vec<u8>), WireError> {
        let running = self.jobs.begin(request.job, Some(request.handle))?;
        let (layer, width, height) = self.sessions.with(request.handle, |session| {
            let (_, _, frame) = moment(
                session,
                request.slide,
                request.step,
                request.ms,
                &request.fired,
            )?;
            let deck = session.edit.deck_mut();
            let steps = deck
                .still(SlideId(request.slide), &frame)
                .map_err(|e| wire(&e))?;
            let (width, height) = deck.size();
            Ok((over_white(steps, width, height)?, width, height))
        })?;
        self.whole(layer, width, height, request.width, &running)
    }

    /// A moment of the Morph from one slide to another, over white.
    pub fn morph_picture(
        &self,
        request: MorphPictureRequest,
    ) -> Result<(Fields, Vec<u8>), WireError> {
        let running = self.jobs.begin(request.job, Some(request.handle))?;
        let (morph, width, height) = self.sessions.with(request.handle, |session| {
            let (width, height) = session.edit.deck().size();
            let revision = session.revision;
            if let Some((from, to, at, found)) = &session.showing.morph {
                if (*from, *to, *at) == (request.from, request.to, revision) {
                    return Ok((found.clone(), width, height));
                }
            }
            let found = Arc::new(
                session
                    .edit
                    .deck_mut()
                    .morph(SlideId(request.from), SlideId(request.to))
                    .map_err(|e| wire(&e))?,
            );
            session.showing.morph = Some((request.from, request.to, revision, found.clone()));
            Ok((found, width, height))
        })?;
        cancelled(&running)?;
        let layer = over_white(morph_steps(&morph, request.ms)?, width, height)?;
        self.whole(layer, width, height, request.width, &running)
    }

    /// A slide's `effects` in their order, and the deck's `customShows`.
    pub fn animations(&self, request: SlideRequest) -> Result<Fields, WireError> {
        self.sessions.with(request.handle, |session| {
            let deck = session.edit.deck();
            let effects = deck.effects(SlideId(request.slide)).map_err(|e| wire(&e))?;
            let shows: Vec<Value> = deck
                .custom_shows()
                .into_iter()
                .map(|s| {
                    let slides: Vec<u32> = s.slides.iter().map(|id| id.0).collect();
                    json!({ "id": s.id, "name": s.name, "slides": slides })
                })
                .collect();
            Ok(object(json!({
                "effects": effects.iter().map(effect_fields).collect::<Vec<_>>(),
                "customShows": shows,
            })))
        })
    }

    /// The audio and video of a slide, each with how it plays.
    pub fn media(&self, request: SlideRequest) -> Result<Fields, WireError> {
        self.sessions.with(request.handle, |session| {
            let clips = session
                .edit
                .deck()
                .media(SlideId(request.slide))
                .map_err(|e| wire(&e))?;
            Ok(object(json!({
                "clips": clips.iter().map(clip_fields).collect::<Vec<_>>(),
            })))
        })
    }

    /// Up to `length` bytes of a clip embedded in the deck, from byte `from`.
    pub fn media_bytes(&self, request: MediaBytesRequest) -> Result<(Fields, Vec<u8>), WireError> {
        self.sessions.with(request.handle, |session| {
            let bytes = session
                .edit
                .deck_mut()
                .media_bytes(
                    SlideId(request.slide),
                    request.shape,
                    request.from,
                    request.length,
                )
                .map_err(|e| wire(&e))?;
            let fields = object(json!({ "from": request.from, "length": bytes.len() }));
            Ok((fields, bytes))
        })
    }

    /// The WebVTT bytes of one caption of a clip.
    pub fn caption(&self, request: CaptionRequest) -> Result<(Fields, Vec<u8>), WireError> {
        self.sessions.with(request.handle, |session| {
            let bytes = session
                .edit
                .deck()
                .caption_bytes(SlideId(request.slide), request.shape, request.index)
                .map_err(|e| wire(&e))?;
            let fields = object(json!({ "length": bytes.len() }));
            Ok((fields, bytes))
        })
    }

    /// Paints a layer covering the slide at `wide` pixels across.
    fn whole(
        &self,
        layer: kernkraft_scene::Layer,
        width: f64,
        height: f64,
        wide: u32,
        running: &kernkraft_pdf_engine::jobs::Running<'_>,
    ) -> Result<(Fields, Vec<u8>), WireError> {
        let area = Rect {
            x: 0.0,
            y: 0.0,
            width,
            height,
        };
        let scale = f64::from(wide) / width;
        let (pixels, backend) = self.painter(|p| p.paint(layer, scale, Some(area), running))?;
        Ok(picture(pixels, backend))
    }
}
