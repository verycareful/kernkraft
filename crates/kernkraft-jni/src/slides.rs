// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Decks behind request strings, as
//! `dev.kern.slidesbridge.KernkraftSlides`, over `kernkraft-slides-engine`.
//! The application calls `init` first, with a folder of its own for the
//! painter's crash flag and the memory its device can spare.
//!
//! A picture is premultiplied RGBA8, row by row from the top, put in a
//! direct buffer. One of `4 * (ceil(w * scale) + 1) * (ceil(h * scale) + 1)`
//! bytes, for the `w` by `h` of a layer's `bounds` (or of the `area` asked
//! for), always holds it; a smaller one is `BufferTooSmall`.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use kernkraft_pdf_engine::{Fields, JobRequest, WireError};
use kernkraft_slides_engine::{
    AddCaptionRequest, CaptionRequest, CaretRequest, ComposeRequest, CopyRequest,
    DiagramPictureRequest, EditRequest, Engine, ExportPdfRequest, ExportPictureRequest,
    FindRequest, FontsRequest, FrameRequest, GuidesRequest, HandleRequest, HitLayerRequest,
    HitRequest, InsertMediaRequest, MediaBytesRequest, Memory, ModelFileRequest,
    ModelPictureRequest, MorphPictureRequest, MoveRequest, NewRequest, ObjectRequest, OpenRequest,
    PasswordRequest, PictureBulletRequest, PictureFillRequest, PictureRequest, PosterRequest,
    RangeRequest, RenderRequest, RunMacroRequest, SaveEmbeddedRequest, SaveRequest, SearchRequest,
    ShowRequest, SlideRequest, SpellingRequest, StillRequest, TargetRequest, ThemeFileRequest,
    ThumbnailRequest, TransitionRequest,
};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::guard::{respond, run};
use crate::spell::spelling;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct InitRequest {
    /// A folder of the application's, which one engine holds alone.
    pub state_dir: PathBuf,
    /// The defaults suit a desktop: a phone sets its own.
    pub memory: Option<Memory>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Empty {}

/// The open decks, and their handles, which a new list of fonts reaches.
pub struct Slides {
    engine: Engine,
    open: Mutex<BTreeSet<i64>>,
}

macro_rules! operation {
    ($(#[$doc:meta])* $name:ident, $request:ty) => {
        $(#[$doc])*
        pub fn $name(&self, request: &str) -> String {
            run(request, |request: $request| self.engine.$name(request))
        }
    };
}

impl Slides {
    pub fn new(state_dir: PathBuf, memory: Memory) -> Slides {
        Slides {
            engine: Engine::new(state_dir, memory),
            open: Mutex::default(),
        }
    }

    fn handles(&self) -> MutexGuard<'_, BTreeSet<i64>> {
        // Each change is one call on the set, so a panic leaves it sound.
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn open(&self, request: &str) -> String {
        run(request, |request: OpenRequest| {
            let fields = self.engine.open(request)?;
            if let Some(handle) = fields.get("handle").and_then(serde_json::Value::as_i64) {
                self.handles().insert(handle);
            }
            Ok(fields)
        })
    }

    /// Runs a macro, giving `screen` each event as JSON and reading its
    /// answer, as `MacroScreen` of the engine does. An answer of `None`
    /// answers nothing.
    pub fn run_macro(
        &self,
        request: &str,
        screen: &mut dyn FnMut(&str) -> Option<String>,
    ) -> String {
        run(request, |request: RunMacroRequest| {
            let mut exchange = |event: Value| {
                screen(&event.to_string())
                    .and_then(|answer| serde_json::from_str(&answer).ok())
                    .unwrap_or(Value::Null)
            };
            self.engine.run_macro(request, &mut exchange)
        })
    }

    pub fn stop_macro(&self, request: &str) -> String {
        run(request, |request: HandleRequest| {
            Ok(self.engine.stop_macro(request))
        })
    }

    pub fn close(&self, request: &str) -> String {
        run(request, |request: HandleRequest| {
            self.handles().remove(&request.handle);
            Ok(self.engine.close(request))
        })
    }

    operation!(slide, SlideRequest);
    operation!(text, SlideRequest);
    operation!(search, SearchRequest);
    operation!(edit, EditRequest);
    operation!(undo, HandleRequest);
    operation!(set_password, PasswordRequest);
    operation!(redo, HandleRequest);
    operation!(macros, HandleRequest);
    operation!(compose, ComposeRequest);
    operation!(commit, HandleRequest);
    operation!(paragraphs, TargetRequest);
    operation!(caret, CaretRequest);
    operation!(hit, HitRequest);
    operation!(hit_layer, HitLayerRequest);
    operation!(selection, RangeRequest);
    operation!(move_caret, MoveRequest);
    operation!(selection_style, RangeRequest);
    operation!(objects, SlideRequest);
    operation!(object_details, ObjectRequest);
    operation!(chart_data, ObjectRequest);
    operation!(comments, SlideRequest);
    operation!(header_footer, SlideRequest);
    operation!(design, HandleRequest);
    operation!(diagram, ObjectRequest);
    operation!(copy_style, RangeRequest);
    operation!(find, FindRequest);
    operation!(layouts, HandleRequest);
    operation!(media, SlideRequest);
    operation!(insert_media, InsertMediaRequest);
    operation!(set_poster, PosterRequest);
    operation!(add_caption, AddCaptionRequest);
    operation!(export_pdf, ExportPdfRequest);
    operation!(export_picture, ExportPictureRequest);
    operation!(embedded_file, ObjectRequest);
    operation!(save_embedded, SaveEmbeddedRequest);
    operation!(apply_theme_file, ThemeFileRequest);
    operation!(animations, SlideRequest);
    operation!(show, ShowRequest);
    operation!(frame, FrameRequest);
    operation!(transition, TransitionRequest);
    operation!(new_deck, NewRequest);
    operation!(save, SaveRequest);
    operation!(copy, CopyRequest);
    operation!(guides, GuidesRequest);
    operation!(insert_picture, PictureRequest);
    operation!(picture_fill, PictureFillRequest);
    operation!(picture_bullet, PictureBulletRequest);
    operation!(insert_model, ModelFileRequest);
    operation!(model_info, ObjectRequest);
    operation!(diagram_picture, DiagramPictureRequest);

    pub fn themes(&self, request: &str) -> String {
        run(request, |_: Empty| Ok(self.engine.themes()))
    }

    pub fn diagram_gallery(&self, request: &str) -> String {
        run(request, |_: Empty| Ok(self.engine.diagram_gallery()))
    }

    /// The words of a slide no dictionary knows.
    pub fn spelling(&self, request: &str) -> String {
        run(request, |request: SpellingRequest| {
            self.engine.spelling(request, &spelling().speller())
        })
    }

    pub fn set_system_fonts(&self, request: &str) -> String {
        run(request, |request: FontsRequest| {
            let open: Vec<i64> = self.handles().iter().copied().collect();
            self.engine.set_system_fonts(request, &open)
        })
    }

    pub fn set_limits(&self, request: &str) -> String {
        run(request, |memory: Memory| Ok(self.engine.set_limits(memory)))
    }

    pub fn try_gpu_again(&self, request: &str) -> String {
        run(request, |_: Empty| self.engine.try_gpu_again())
    }

    pub fn cancel_job(&self, request: &str) -> String {
        run(request, |request: JobRequest| {
            Ok(self.engine.cancel(request))
        })
    }

    pub fn render(&self, request: &str, buffer: &mut [u8]) -> String {
        respond(|| {
            picture(
                self.engine.render(parsed::<RenderRequest>(request)?)?,
                buffer,
            )
        })
    }

    pub fn still(&self, request: &str, buffer: &mut [u8]) -> String {
        respond(|| picture(self.engine.still(parsed::<StillRequest>(request)?)?, buffer))
    }

    pub fn morph_picture(&self, request: &str, buffer: &mut [u8]) -> String {
        respond(|| {
            picture(
                self.engine
                    .morph_picture(parsed::<MorphPictureRequest>(request)?)?,
                buffer,
            )
        })
    }

    pub fn model_picture(&self, request: &str, buffer: &mut [u8]) -> String {
        respond(|| {
            picture(
                self.engine
                    .model_picture(parsed::<ModelPictureRequest>(request)?)?,
                buffer,
            )
        })
    }

    pub fn media_bytes(&self, request: &str, buffer: &mut [u8]) -> String {
        respond(|| {
            picture(
                self.engine
                    .media_bytes(parsed::<MediaBytesRequest>(request)?)?,
                buffer,
            )
        })
    }

    pub fn caption(&self, request: &str, buffer: &mut [u8]) -> String {
        respond(|| {
            picture(
                self.engine.caption(parsed::<CaptionRequest>(request)?)?,
                buffer,
            )
        })
    }

    pub fn thumbnail(&self, request: &str, buffer: &mut [u8]) -> String {
        respond(|| {
            picture(
                self.engine
                    .thumbnail(parsed::<ThumbnailRequest>(request)?)?,
                buffer,
            )
        })
    }
}

fn parsed<R: serde::de::DeserializeOwned>(request: &str) -> Result<R, WireError> {
    serde_json::from_str(request)
        .map_err(|error| WireError::bad_request(format!("the request: {error}")))
}

fn picture((fields, pixels): (Fields, Vec<u8>), buffer: &mut [u8]) -> Result<Fields, WireError> {
    crate::fill(buffer, &pixels)?;
    Ok(fields)
}

static SLIDES: OnceLock<Slides> = OnceLock::new();

/// Makes the engine the exports use. The answer's `made` is false where it
/// was made before, and stays as it was.
pub fn init(request: &str) -> String {
    run(request, |request: InitRequest| {
        let mut made = false;
        SLIDES.get_or_init(|| {
            made = true;
            Slides::new(request.state_dir, request.memory.unwrap_or_default())
        });
        let mut fields = Fields::new();
        fields.insert("made".to_owned(), json!(made));
        Ok(fields)
    })
}

/// The answer of `operation` on the engine `init` made.
pub fn with_slides(operation: impl FnOnce(&Slides) -> String) -> String {
    match SLIDES.get() {
        Some(slides) => operation(slides),
        None => respond(|| {
            Err(WireError::new(
                "NotInitialised",
                "init has not been called for the slides",
            ))
        }),
    }
}
