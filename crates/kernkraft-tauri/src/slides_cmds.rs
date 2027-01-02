// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Decks, over `kernkraft-slides-engine`. A deck opened from a window
//! belongs to it and is closed with it. `slides_render` and
//! `slides_thumbnail` answer one frame, as `pdf_render` does: a 32-bit
//! little-endian length, that many bytes of the engine's JSON answer
//! (`width`, `height`, `left`, `top`, `backend`), then premultiplied RGBA8,
//! row by row from the top.
//!
//! The painter starts with the first deck opened, so an application that
//! runs as one instance starts it only in the instance that stays.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Sender};
use std::sync::Mutex;

use kernkraft_fs::BaseDirs;
use kernkraft_pdf_engine::{Fields, JobId, JobRequest};
use kernkraft_slides_engine::{
    AddCaptionRequest, CaptionRequest, CaretRequest, ComposeRequest, CopyRequest,
    DiagramPictureRequest, EditRequest, EmphasisRequest, Engine, ExportPdfRequest,
    ExportPictureRequest, FindRequest, FontsRequest, FrameRequest, GuidesRequest, HandleRequest,
    HitLayerRequest, HitRequest, InsertMediaRequest, MediaBytesRequest, Memory, ModelFileRequest,
    ModelPictureRequest, MorphPictureRequest, MoveRequest, NewRequest, ObjectRequest, OpenRequest,
    PartRequest, PasswordRequest, PictureBulletRequest, PictureFillRequest, PictureRequest,
    PosterRequest, Question, Range, RangeRequest, RenderRequest, RunMacroRequest,
    SaveEmbeddedRequest, SaveRequest, SearchOptions, SearchRequest, ShowRequest, SlideRequest,
    SpellingRequest, StillRequest, TargetRequest, ThemeFileRequest, ThumbnailRequest,
    TransitionRequest,
};
use serde_json::{json, Value};
use tauri::Runtime;

use crate::error::WireError;
use crate::pdf_cmds::{font_files, render_frame};
use crate::state::{lock, Kernkraft};
use crate::wire::WirePath;

/// The folder under the cache directory where the painter keeps its crash
/// flag.
const PAINTER_FOLDER: &str = "kernkraft/slides-painter";

/// The open decks, and the window each belongs to.
pub(crate) struct SlidesState {
    engine: Engine,
    owners: Mutex<HashMap<i64, String>>,
    /// Where the answer of the question a deck's macro waits on goes.
    answers: Mutex<HashMap<i64, Sender<Value>>>,
}

impl SlidesState {
    pub(crate) fn new(base: Option<&BaseDirs>) -> SlidesState {
        // With no cache directory the painter cannot keep its flag, takes no
        // GPU, and the backend it reports says why.
        let folder = base.map_or_else(PathBuf::new, |b| b.cache.join(PAINTER_FOLDER));
        SlidesState {
            engine: Engine::new(folder, Memory::default()),
            owners: Mutex::new(HashMap::new()),
            answers: Mutex::new(HashMap::new()),
        }
    }
}

impl<R: Runtime> Kernkraft<R> {
    fn slides(&self) -> &Engine {
        &self.0.slides.engine
    }

    /// Opens the deck at `path`. The answer has `handle`, `slides`, `width`,
    /// `height`, `readOnly`, `protected`, `replacedFonts`, `problems` and `backend`.
    /// `origin` is the window the deck belongs to. `date_format` is the
    /// system's short date pattern (`dd/MM/yyyy`) for chart dates that follow
    /// the system. `password` opens a protected deck: without it the error is
    /// `PasswordNeeded`, and `WrongPassword` where it is not the one.
    pub fn slides_open(
        &self,
        path: WirePath,
        job: Option<JobId>,
        date_format: Option<String>,
        password: Option<String>,
        origin: Option<String>,
    ) -> Result<Fields, WireError> {
        let path = PathBuf::try_from(path)?;
        let fields = self.slides().open(OpenRequest {
            path,
            job,
            date_format,
            password,
        })?;
        if let (Some(label), Some(handle)) = (origin, fields.get("handle").and_then(|h| h.as_i64()))
        {
            lock(&self.0.slides.owners).insert(handle, label);
        }
        Ok(fields)
    }

    pub fn slides_close(&self, handle: i64) -> Result<Fields, WireError> {
        lock(&self.0.slides.owners).remove(&handle);
        lock(&self.0.slides.answers).remove(&handle);
        Ok(self.slides().close(HandleRequest { handle }))
    }

    /// A slide's `background`, `layers`, `notes`, `replacedFonts` and
    /// `problems`.
    pub fn slides_slide(&self, handle: i64, slide: u32) -> Result<Fields, WireError> {
        Ok(self.slides().slide(SlideRequest { handle, slide })?)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn slides_render(
        &self,
        handle: i64,
        slide: u32,
        layer: u64,
        revision: u64,
        scale: f64,
        area: Option<[f64; 4]>,
        part: Option<PartRequest>,
        emphasis: Option<EmphasisRequest>,
        job: Option<JobId>,
    ) -> Result<Vec<u8>, WireError> {
        let (answer, picture) = self.slides().render(RenderRequest {
            handle,
            slide,
            layer,
            revision,
            scale,
            area,
            part,
            emphasis,
            job,
        })?;
        render_frame(&answer, &picture)
    }

    pub fn slides_thumbnail(
        &self,
        handle: i64,
        slide: u32,
        width: u32,
        job: Option<JobId>,
    ) -> Result<Vec<u8>, WireError> {
        let (answer, picture) = self.slides().thumbnail(ThumbnailRequest {
            handle,
            slide,
            width,
            job,
        })?;
        render_frame(&answer, &picture)
    }

    pub fn slides_text(&self, handle: i64, slide: u32) -> Result<Fields, WireError> {
        Ok(self.slides().text(SlideRequest { handle, slide })?)
    }

    pub fn slides_search(
        &self,
        handle: i64,
        query: String,
        match_case: bool,
        job: Option<JobId>,
    ) -> Result<Fields, WireError> {
        Ok(self.slides().search(SearchRequest {
            handle,
            query,
            options: SearchOptions { match_case },
            job,
        })?)
    }

    /// The words of a slide no dictionary knows. The answer has `marks`,
    /// each with `target`, `from`, `to`, `word` and `language`, and the
    /// languages `missing` a dictionary.
    pub fn slides_spelling(&self, request: SpellingRequest) -> Result<Fields, WireError> {
        Ok(self.slides().spelling(request, self.speller())?)
    }

    /// Applies edits to a deck's text. The answer has `layers` to render
    /// again, `slides` where the list changed, `caret`, `modified`, `undo`
    /// and `redo`.
    pub fn slides_edit(&self, request: EditRequest) -> Result<Fields, WireError> {
        Ok(self.slides().edit(request)?)
    }

    /// Takes the last step back.
    pub fn slides_undo(&self, request: HandleRequest) -> Result<Fields, WireError> {
        Ok(self.slides().undo(request)?)
    }

    /// Makes the step last taken back again.
    pub fn slides_redo(&self, request: HandleRequest) -> Result<Fields, WireError> {
        Ok(self.slides().redo(request)?)
    }

    /// An input method's text over a range.
    pub fn slides_compose(&self, request: ComposeRequest) -> Result<Fields, WireError> {
        Ok(self.slides().compose(request)?)
    }

    /// Ends composing.
    pub fn slides_commit(&self, request: HandleRequest) -> Result<Fields, WireError> {
        Ok(self.slides().commit(request)?)
    }

    /// The paragraphs of a text body.
    pub fn slides_paragraphs(&self, request: TargetRequest) -> Result<Fields, WireError> {
        Ok(self.slides().paragraphs(request)?)
    }

    /// Where the caret stands.
    pub fn slides_caret(&self, request: CaretRequest) -> Result<Fields, WireError> {
        Ok(self.slides().caret(request)?)
    }

    /// The place in a text nearest a point.
    pub fn slides_hit(&self, request: HitRequest) -> Result<Fields, WireError> {
        Ok(self.slides().hit(request)?)
    }

    /// The text body of a layer, and the place in it, nearest a point.
    pub fn slides_hit_layer(&self, request: HitLayerRequest) -> Result<Fields, WireError> {
        Ok(self.slides().hit_layer(request)?)
    }

    /// The boxes over a selection.
    pub fn slides_selection(&self, request: RangeRequest) -> Result<Fields, WireError> {
        Ok(self.slides().selection(request)?)
    }

    /// Where the caret goes.
    pub fn slides_move_caret(&self, request: MoveRequest) -> Result<Fields, WireError> {
        Ok(self.slides().move_caret(request)?)
    }

    /// The look of the selected text.
    pub fn slides_selection_style(&self, request: RangeRequest) -> Result<Fields, WireError> {
        Ok(self.slides().selection_style(request)?)
    }

    /// Every object of a slide, hidden ones included.
    pub fn slides_objects(&self, request: SlideRequest) -> Result<Fields, WireError> {
        Ok(self.slides().objects(request)?)
    }

    /// What one object of a slide shows.
    pub fn slides_object_details(&self, request: ObjectRequest) -> Result<Fields, WireError> {
        Ok(self.slides().object_details(request)?)
    }

    /// The cells behind a chart.
    pub fn slides_chart_data(&self, request: ObjectRequest) -> Result<Fields, WireError> {
        Ok(self.slides().chart_data(request)?)
    }

    /// The comments of a slide.
    pub fn slides_comments(&self, request: SlideRequest) -> Result<Fields, WireError> {
        Ok(self.slides().comments(request)?)
    }

    /// The masters, their themes and their layouts.
    pub fn slides_design(&self, request: HandleRequest) -> Result<Fields, WireError> {
        Ok(self.slides().design(request)?)
    }

    /// The date, number and footer of a slide, and of the notes pages.
    pub fn slides_header_footer(&self, request: SlideRequest) -> Result<Fields, WireError> {
        Ok(self.slides().header_footer(request)?)
    }

    /// The items and looks of a diagram.
    pub fn slides_diagram(&self, request: ObjectRequest) -> Result<Fields, WireError> {
        Ok(self.slides().diagram(request)?)
    }

    /// What SmartArt can be drawn with.
    pub fn slides_diagram_gallery(&self) -> Result<Fields, WireError> {
        Ok(self.slides().diagram_gallery())
    }

    /// Copies a style for the format painter.
    pub fn slides_copy_style(&self, request: RangeRequest) -> Result<Fields, WireError> {
        Ok(self.slides().copy_style(request)?)
    }

    /// Every place a query stands in the slides' own text.
    pub fn slides_find(&self, request: FindRequest) -> Result<Fields, WireError> {
        Ok(self.slides().find(request)?)
    }

    /// Moves through the slide show of a deck.
    pub fn slides_show(&self, request: ShowRequest) -> Result<Fields, WireError> {
        Ok(self.slides().show(request)?)
    }

    /// What a slide's animations change at a moment.
    pub fn slides_frame(&self, request: FrameRequest) -> Result<Fields, WireError> {
        Ok(self.slides().frame(request)?)
    }

    /// The transition by which a slide arrives.
    pub fn slides_transition(&self, request: TransitionRequest) -> Result<Fields, WireError> {
        Ok(self.slides().transition(request)?)
    }

    /// The whole slide at a moment, as `slides_render` answers a layer.
    pub fn slides_still(&self, request: StillRequest) -> Result<Vec<u8>, WireError> {
        let (answer, picture) = self.slides().still(request)?;
        render_frame(&answer, &picture)
    }

    /// A moment of a Morph, as `slides_render` answers a layer.
    pub fn slides_morph_picture(&self, request: MorphPictureRequest) -> Result<Vec<u8>, WireError> {
        let (answer, picture) = self.slides().morph_picture(request)?;
        render_frame(&answer, &picture)
    }

    /// A slide's effects and the deck's custom shows.
    pub fn slides_animations(&self, handle: i64, slide: u32) -> Result<Fields, WireError> {
        Ok(self.slides().animations(SlideRequest { handle, slide })?)
    }

    /// The audio and video of a slide.
    pub fn slides_media(&self, handle: i64, slide: u32) -> Result<Fields, WireError> {
        Ok(self.slides().media(SlideRequest { handle, slide })?)
    }

    /// A range of a clip's bytes, as `slides_render` answers a layer.
    pub fn slides_media_bytes(&self, request: MediaBytesRequest) -> Result<Vec<u8>, WireError> {
        let (answer, bytes) = self.slides().media_bytes(request)?;
        render_frame(&answer, &bytes)
    }

    /// A clip's caption, as `slides_render` answers a layer.
    pub fn slides_caption(&self, request: CaptionRequest) -> Result<Vec<u8>, WireError> {
        let (answer, bytes) = self.slides().caption(request)?;
        render_frame(&answer, &bytes)
    }

    /// Puts an audio or video file on a slide.
    pub fn slides_insert_media(
        &self,
        handle: i64,
        slide: u32,
        path: WirePath,
        poster: Option<WirePath>,
        at: [f64; 4],
    ) -> Result<Fields, WireError> {
        let path = PathBuf::try_from(path)?;
        let poster = poster.map(PathBuf::try_from).transpose()?;
        Ok(self.slides().insert_media(InsertMediaRequest {
            handle,
            slide,
            path,
            poster,
            at,
        })?)
    }

    /// Gives a clip the picture in a file.
    pub fn slides_set_poster(
        &self,
        handle: i64,
        slide: u32,
        shape: u32,
        path: WirePath,
    ) -> Result<Fields, WireError> {
        let path = PathBuf::try_from(path)?;
        Ok(self.slides().set_poster(PosterRequest {
            handle,
            slide,
            shape,
            path,
        })?)
    }

    /// Adds a caption track to a clip from a WebVTT file.
    pub fn slides_add_caption(
        &self,
        handle: i64,
        slide: u32,
        shape: u32,
        path: WirePath,
        label: Option<String>,
        language: Option<String>,
    ) -> Result<Fields, WireError> {
        let path = PathBuf::try_from(path)?;
        Ok(self.slides().add_caption(AddCaptionRequest {
            handle,
            slide,
            shape,
            path,
            label,
            language,
        })?)
    }

    /// The layouts a slide of the deck can be given.
    pub fn slides_layouts(&self, request: HandleRequest) -> Result<Fields, WireError> {
        Ok(self.slides().layouts(request)?)
    }

    /// The themes a new deck can have.
    pub fn slides_themes(&self) -> Result<Fields, WireError> {
        Ok(self.slides().themes())
    }

    /// A new deck at `path`, where nothing is yet.
    pub fn slides_new(
        &self,
        path: WirePath,
        theme: String,
        width: f64,
        height: f64,
    ) -> Result<Fields, WireError> {
        let path = PathBuf::try_from(path)?;
        Ok(self.slides().new_deck(NewRequest {
            theme,
            width,
            height,
            path,
        })?)
    }

    /// Saves the deck, saves it as `path`, or with `copy` writes it there and
    /// stays with its own file.
    pub fn slides_save(
        &self,
        handle: i64,
        path: Option<WirePath>,
        copy: bool,
        replace: bool,
        accepted: Vec<Question>,
    ) -> Result<Fields, WireError> {
        let path = path.map(PathBuf::try_from).transpose()?;
        Ok(self.slides().save(SaveRequest {
            handle,
            path,
            copy,
            replace,
            accepted,
        })?)
    }

    /// Sets or removes the password the deck is saved with. The answer has
    /// `protected` and `modified`.
    pub fn slides_set_password(&self, request: PasswordRequest) -> Result<Fields, WireError> {
        Ok(self.slides().set_password(request)?)
    }

    /// Writes the deck as a PDF: the slides, handouts, notes or outline.
    pub fn slides_export_pdf(
        &self,
        request: ExportPdfRequest<WirePath>,
    ) -> Result<Fields, WireError> {
        let request = request.try_map_path(PathBuf::try_from)?;
        Ok(self.slides().export_pdf(request)?)
    }

    /// Writes one slide as a PNG or JPEG.
    pub fn slides_export_picture(
        &self,
        request: ExportPictureRequest<WirePath>,
    ) -> Result<Fields, WireError> {
        let request = request.try_map_path(PathBuf::try_from)?;
        Ok(self.slides().export_picture(request)?)
    }

    /// The name, program and length of the file an object embeds.
    pub fn slides_embedded_file(
        &self,
        handle: i64,
        slide: u32,
        shape: u32,
    ) -> Result<Fields, WireError> {
        Ok(self.slides().embedded_file(ObjectRequest {
            handle,
            slide,
            shape,
        })?)
    }

    /// Writes the file an object embeds.
    pub fn slides_save_embedded(
        &self,
        request: SaveEmbeddedRequest<WirePath>,
    ) -> Result<Fields, WireError> {
        let request = request.try_map_path(PathBuf::try_from)?;
        Ok(self.slides().save_embedded(request)?)
    }

    /// Gives a master the theme of a file.
    pub fn slides_apply_theme_file(
        &self,
        request: ThemeFileRequest<WirePath>,
    ) -> Result<Fields, WireError> {
        let request = request.try_map_path(PathBuf::try_from)?;
        Ok(self.slides().apply_theme_file(request)?)
    }

    /// Keeps objects or slides to paste into this deck or another.
    pub fn slides_copy(&self, request: CopyRequest) -> Result<Fields, WireError> {
        Ok(self.slides().copy(request)?)
    }

    /// The lines a dragged object snaps to.
    pub fn slides_guides(&self, request: GuidesRequest) -> Result<Fields, WireError> {
        Ok(self.slides().guides(request)?)
    }

    /// Gives an item of a diagram the picture in a file.
    pub fn slides_diagram_picture(
        &self,
        handle: i64,
        slide: u32,
        shape: u32,
        point: String,
        path: WirePath,
    ) -> Result<Fields, WireError> {
        let path = PathBuf::try_from(path)?;
        Ok(self.slides().diagram_picture(DiagramPictureRequest {
            handle,
            slide,
            shape,
            point,
            path,
        })?)
    }

    /// Puts a picture file on a slide.
    pub fn slides_insert_picture(
        &self,
        handle: i64,
        slide: u32,
        path: WirePath,
        at: [f64; 4],
    ) -> Result<Fields, WireError> {
        let path = PathBuf::try_from(path)?;
        Ok(self.slides().insert_picture(PictureRequest {
            handle,
            slide,
            path,
            at,
        })?)
    }

    /// Fills shapes, or the slide's background where none are named, with a
    /// picture file.
    pub fn slides_picture_fill(
        &self,
        handle: i64,
        slide: u32,
        shapes: Vec<u32>,
        path: WirePath,
        tile: bool,
    ) -> Result<Fields, WireError> {
        let path = PathBuf::try_from(path)?;
        Ok(self.slides().picture_fill(PictureFillRequest {
            handle,
            slide,
            shapes,
            path,
            tile,
        })?)
    }

    /// Gives paragraphs a bullet drawn from a picture file.
    pub fn slides_picture_bullet(
        &self,
        handle: i64,
        range: Range,
        path: WirePath,
    ) -> Result<Fields, WireError> {
        let path = PathBuf::try_from(path)?;
        Ok(self.slides().picture_bullet(PictureBulletRequest {
            handle,
            range,
            path,
        })?)
    }

    /// Puts a 3-D model file on a slide.
    pub fn slides_insert_model(
        &self,
        handle: i64,
        slide: u32,
        path: WirePath,
        at: [f64; 4],
    ) -> Result<Fields, WireError> {
        let path = PathBuf::try_from(path)?;
        Ok(self.slides().insert_model(ModelFileRequest {
            handle,
            slide,
            path,
            at,
        })?)
    }

    /// A model's turns and animations.
    pub fn slides_model_info(
        &self,
        handle: i64,
        slide: u32,
        shape: u32,
    ) -> Result<Fields, WireError> {
        Ok(self.slides().model_info(ObjectRequest {
            handle,
            slide,
            shape,
        })?)
    }

    /// A model seen another way, as `slides_render` answers a layer.
    pub fn slides_model_picture(&self, request: ModelPictureRequest) -> Result<Vec<u8>, WireError> {
        let (answer, picture) = self.slides().model_picture(request)?;
        render_frame(&answer, &picture)
    }

    pub fn slides_cancel(&self, job: JobId) -> Result<Fields, WireError> {
        Ok(self.slides().cancel(JobRequest { job }))
    }

    /// Uses the installed fonts for every open deck and those opened after.
    pub fn slides_set_system_fonts(&self) -> Result<Fields, WireError> {
        let found = font_files(self.base()?);
        let open: Vec<i64> = lock(&self.0.slides.owners).keys().copied().collect();
        let mut fields = self
            .slides()
            .set_system_fonts(FontsRequest { paths: found.files }, &open)?;
        fields.insert("unreadable_dirs".to_owned(), json!(found.unreadable));
        Ok(fields)
    }

    pub fn slides_set_limits(&self, memory: Memory) -> Result<Fields, WireError> {
        Ok(self.slides().set_limits(memory))
    }

    pub fn slides_try_gpu_again(&self) -> Result<Fields, WireError> {
        Ok(self.slides().try_gpu_again()?)
    }

    /// The deck's macros, their code and what in it to look at first.
    pub fn slides_macros(&self, request: HandleRequest) -> Result<Fields, WireError> {
        Ok(self.slides().macros(request)?)
    }

    /// Runs a macro of the deck and returns when it ends. `tell` is given
    /// each event of the engine's `MacroScreen`, answering whether it was
    /// delivered; a `message`, `input` or `keep` event then waits for
    /// `slides_answer_macro`.
    pub fn slides_run_macro(
        &self,
        request: RunMacroRequest,
        mut tell: impl FnMut(Value) -> bool,
    ) -> Result<Fields, WireError> {
        let handle = request.handle;
        let mut screen = |event: Value| {
            if !matches!(event["type"].as_str(), Some("message" | "input" | "keep")) {
                // What is only shown needs no answer, delivered or not.
                tell(event);
                return Value::Null;
            }
            let (sender, answer) = channel();
            lock(&self.0.slides.answers).insert(handle, sender);
            if !tell(event) {
                lock(&self.0.slides.answers).remove(&handle);
            }
            // With the sender dropped the question goes unanswered.
            answer.recv().unwrap_or(Value::Null)
        };
        Ok(self.slides().run_macro(request, &mut screen)?)
    }

    /// Answers the question the deck's macro waits on; `answered` says
    /// whether one was waiting.
    pub fn slides_answer_macro(&self, handle: i64, answer: Value) -> Result<Fields, WireError> {
        let waiting = lock(&self.0.slides.answers).remove(&handle);
        let answered = waiting.is_some_and(|sender| sender.send(answer).is_ok());
        let mut fields = Fields::new();
        fields.insert("answered".to_owned(), json!(answered));
        Ok(fields)
    }

    /// Stops the deck's macro, giving up a question it waits on.
    pub fn slides_stop_macro(&self, request: HandleRequest) -> Result<Fields, WireError> {
        let handle = request.handle;
        let stopped = self.slides().stop_macro(request);
        lock(&self.0.slides.answers).remove(&handle);
        Ok(stopped)
    }

    /// Closes the decks opened from window `label`, or all for `None`.
    pub(crate) fn slides_shutdown(&self, label: Option<&str>) {
        let handles: Vec<i64> = {
            let mut owners = lock(&self.0.slides.owners);
            let handles: Vec<i64> = owners
                .iter()
                .filter(|(_, owner)| label.is_none() || Some(owner.as_str()) == label)
                .map(|(handle, _)| *handle)
                .collect();
            for handle in &handles {
                owners.remove(handle);
            }
            handles
        };
        for handle in handles {
            lock(&self.0.slides.answers).remove(&handle);
            self.slides().close(HandleRequest { handle });
        }
    }
}
