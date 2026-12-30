// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Operations on a slide's animations and transition, and on the deck's custom
//! shows.

use std::sync::Arc;

use serde::Deserialize;

use crate::{ClipStart, SlideId};

/// When an effect starts (`nodeType`, ECMA-376 Part 1, 19.7.23).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EffectStart {
    OnClick,
    WithPrevious,
    AfterPrevious,
}

/// What an effect does (`presetClass`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EffectClass {
    Entrance,
    Emphasis,
    Exit,
    Path,
    /// Plays media; made by inserting it.
    Media,
}

/// A change to a slide's transition; a field left out stays as it is.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase", default)]
pub struct TransitionChange {
    /// The name of the kind as the show answers it, `none` for no transition.
    pub kind: Option<String>,
    /// Milliseconds.
    pub duration: Option<f64>,
    /// `l`, `u`, `r`, `d` and the like, as the kind takes them.
    pub direction: Option<String>,
    pub on_click: Option<bool>,
    /// Milliseconds after which the show moves on; `Some(None)` for never.
    #[serde(deserialize_with = "present")]
    pub after: Option<Option<f64>>,
}

/// Keeps a `null` apart from a field left out.
fn present<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<f64>>, D::Error> {
    Option::<f64>::deserialize(d).map(Some)
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum TimingOp {
    /// Adds an effect after the others. `effect` is a name such as `fade`,
    /// `option` one of its directions.
    AddEffect {
        shape: u32,
        class: EffectClass,
        effect: String,
        option: Option<String>,
        start: EffectStart,
        /// One effect for each paragraph of the shape's text, each after
        /// the first on a click of its own.
        #[serde(default, rename = "byParagraph")]
        by_paragraph: bool,
    },
    /// Runs the effect on a click of the shape `trigger`, or with the slide's
    /// other effects where `None`.
    SetTrigger {
        effect: usize,
        trigger: Option<u32>,
    },
    /// `effect` counts the effects as they are listed.
    RemoveEffect {
        effect: usize,
    },
    ReorderEffect {
        effect: usize,
        to: usize,
    },
    SetStart {
        effect: usize,
        start: EffectStart,
    },
    SetDuration {
        effect: usize,
        ms: f64,
    },
    SetDelay {
        effect: usize,
        ms: f64,
    },
    SetOption {
        effect: usize,
        option: String,
    },
    /// The path of a motion effect, in slide fractions (19.5.4, `path`).
    SetPath {
        effect: usize,
        path: String,
    },
    SetTransition {
        change: TransitionChange,
    },
    /// Gives every slide this slide's transition.
    ApplyToAll,
    /// The animation painter: gives each shape of `to` the effects of `from`
    /// in place of its own.
    Paint {
        from: u32,
        to: Vec<u32>,
    },
}

impl TimingOp {
    pub(super) fn name(&self) -> &'static str {
        match self {
            TimingOp::AddEffect { .. } => "addEffect",
            TimingOp::RemoveEffect { .. } => "removeEffect",
            TimingOp::ReorderEffect { .. } => "reorderEffect",
            TimingOp::SetStart { .. }
            | TimingOp::SetDuration { .. }
            | TimingOp::SetDelay { .. }
            | TimingOp::SetOption { .. }
            | TimingOp::SetPath { .. }
            | TimingOp::SetTrigger { .. } => "changeEffect",
            TimingOp::SetTransition { .. } | TimingOp::ApplyToAll => "transition",
            TimingOp::Paint { .. } => "paintAnimation",
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum CustomShowOp {
    Add { name: String, slides: Vec<SlideId> },
    Remove { id: u32 },
    Rename { id: u32, name: String },
    SetSlides { id: u32, slides: Vec<SlideId> },
}

impl CustomShowOp {
    pub(super) fn name(&self) -> &'static str {
        "customShow"
    }
}

/// A change to how a clip plays; a field left out stays as it is.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase", default)]
pub struct MediaChange {
    /// Milliseconds cut from the start and from the end.
    pub trim: Option<(f64, f64)>,
    /// Milliseconds of fading in and out.
    pub fade: Option<(f64, f64)>,
    /// From 0 to 1.
    pub volume: Option<f64>,
    pub mute: Option<bool>,
    pub start: Option<ClipStart>,
    #[serde(rename = "loop")]
    pub looping: Option<bool>,
    /// Slides it plays through, 1 for its own alone.
    pub across_slides: Option<u32>,
    pub hide_when_stopped: Option<bool>,
    pub full_screen: Option<bool>,
    /// The picture shown while it does not play.
    #[serde(skip)]
    pub poster: Option<Arc<[u8]>>,
    /// A caption track to add beside those the clip has.
    #[serde(skip)]
    pub caption: Option<NewCaption>,
    /// Takes every caption track off the clip, before one is added.
    pub remove_captions: bool,
}

/// A WebVTT file to show with a clip (MS-PPTX 2017/3 `p173:tracksInfo`).
#[derive(Debug, Clone)]
pub struct NewCaption {
    pub track: Arc<[u8]>,
    /// The name it is listed under.
    pub label: String,
    /// A language tag, empty where none is said.
    pub language: String,
}
