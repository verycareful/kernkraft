// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Requests about a deck as a whole: its layouts, new decks, saving, what is
//! copied, the lines objects snap to, and pictures from files.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, MutexGuard, PoisonError};

use kernkraft_pdf_engine::{Fields, WireError};
use kernkraft_pptx::{
    new_deck, themes, DeckKind, DesignOp, DiagramOp, MediaChange, NewCaption, ObjectOp, Op,
    OpenOptions, Password, Question, Saved, SlideId, SlideOp,
};
use kernkraft_scene::Rect;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::editing::changed;
use crate::{object, wire, Engine, HandleRequest};

/// What was last copied of each sort.
#[derive(Default, Clone)]
pub(crate) struct Clipboard {
    pub objects: Option<Arc<[u8]>>,
    pub slides: Option<Vec<u8>>,
}

/// The password an open deck is saved with, `None` to remove it. It derives
/// no `Debug`, so that the password cannot be printed.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PasswordRequest {
    pub handle: i64,
    pub password: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewRequest {
    pub theme: String,
    /// The slide's size in points.
    pub width: f64,
    pub height: f64,
    pub path: PathBuf,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaveRequest {
    pub handle: i64,
    /// Where to save as, or a copy to; the deck's own file where `None`.
    pub path: Option<PathBuf>,
    /// Writes to `path` and stays with the deck's own file.
    #[serde(default)]
    pub copy: bool,
    /// Writes over a file already at `path`.
    #[serde(default)]
    pub replace: bool,
    /// The questions the user has agreed to.
    #[serde(default)]
    pub accepted: Vec<Question>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CopyRequest {
    pub handle: i64,
    /// With `shapes`, copies objects of this slide.
    pub slide: Option<u32>,
    #[serde(default)]
    pub shapes: Vec<u32>,
    /// Copies whole slides.
    #[serde(default)]
    pub slides: Vec<u32>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GuidesRequest {
    pub handle: i64,
    pub slide: u32,
    /// The objects being dragged, whose own lines are left out.
    pub moving: Vec<u32>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiagramPictureRequest {
    pub handle: i64,
    pub slide: u32,
    pub shape: u32,
    /// The item's id, as `diagram` gives it.
    pub point: String,
    pub path: PathBuf,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InsertMediaRequest {
    pub handle: i64,
    pub slide: u32,
    /// An audio or video file, its format named by its extension.
    pub path: PathBuf,
    /// A picture shown while it does not play.
    pub poster: Option<PathBuf>,
    /// Left, top, width and height in slide points.
    pub at: [f64; 4],
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct AddCaptionRequest {
    pub handle: i64,
    pub slide: u32,
    pub shape: u32,
    /// A WebVTT file.
    pub path: PathBuf,
    /// The name the track is listed under; the file's own where absent.
    pub label: Option<String>,
    pub language: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PosterRequest {
    pub handle: i64,
    pub slide: u32,
    pub shape: u32,
    pub path: PathBuf,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PictureRequest {
    pub handle: i64,
    pub slide: u32,
    pub path: PathBuf,
    /// Left, top, width and height in slide points.
    pub at: [f64; 4],
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PictureFillRequest {
    pub handle: i64,
    pub slide: u32,
    /// The shapes to fill, or none to put the picture behind the slide.
    pub shapes: Vec<u32>,
    pub path: PathBuf,
    /// Tiled at its own size instead of stretched.
    #[serde(default)]
    pub tile: bool,
}

/// `P` is the path as the adapter's wire carries it, which need not be text.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThemeFileRequest<P = PathBuf> {
    pub handle: i64,
    pub master: u32,
    /// A presentation, template or theme file.
    pub path: P,
}

impl<P> ThemeFileRequest<P> {
    /// The same request with its path turned into another form.
    pub fn try_map_path<Q, E>(
        self,
        turn: impl FnOnce(P) -> Result<Q, E>,
    ) -> Result<ThemeFileRequest<Q>, E> {
        Ok(ThemeFileRequest {
            handle: self.handle,
            master: self.master,
            path: turn(self.path)?,
        })
    }
}

fn question(question: Question) -> &'static str {
    match question {
        Question::RemovesSignature => "removesSignature",
        Question::DropsMacros => "dropsMacros",
    }
}

/// A picture file's bytes, refused before reading where it is larger than any
/// part may be.
/// The bytes of a file a person picked, `what` naming what it should be.
pub(crate) fn file_bytes(path: &Path, what: &str) -> Result<Arc<[u8]>, WireError> {
    let refused = |why: String| WireError::new("Io", why);
    let found = fs::metadata(path).map_err(|e| refused(e.to_string()))?;
    if !found.is_file() || found.len() > OpenOptions::default().limits.max_total {
        return Err(refused(format!("this is not {what} that can be read")));
    }
    Ok(fs::read(path).map_err(|e| refused(e.to_string()))?.into())
}

impl Engine {
    pub(crate) fn clipboard(&self) -> MutexGuard<'_, Clipboard> {
        // Each field is written whole, so a panic elsewhere leaves it sound.
        self.clipboard
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// The layouts a slide of the deck can be given.
    pub fn layouts(&self, request: HandleRequest) -> Result<Fields, WireError> {
        self.sessions.with(request.handle, |session| {
            let layouts: Vec<Value> = session
                .edit
                .deck()
                .layouts()
                .map_err(|e| wire(&e))?
                .into_iter()
                .map(|l| json!({ "id": l.id, "name": l.name, "kind": l.kind }))
                .collect();
            Ok(object(json!({ "layouts": layouts })))
        })
    }

    /// The themes a new deck can have.
    pub fn themes(&self) -> Fields {
        let themes: Vec<Value> = themes()
            .iter()
            .map(|t| {
                let colours: Vec<String> = t.colours.iter().map(|c| format!("{c:06X}")).collect();
                json!({ "name": t.name, "dark": t.dark, "colours": colours, "fonts": t.fonts })
            })
            .collect();
        object(json!({ "themes": themes }))
    }

    pub fn new_deck(&self, request: NewRequest) -> Result<Fields, WireError> {
        new_deck(&request.theme, request.width, request.height, &request.path)
            .map_err(|e| wire(&e))?;
        Ok(Fields::new())
    }

    /// Saves. The answer has `saved`, and in `asks` what the user has to agree
    /// to before anything is written.
    pub fn save(&self, request: SaveRequest) -> Result<Fields, WireError> {
        self.idle(request.handle)?;
        self.sessions.with(request.handle, |session| {
            if let (Some(original), Some(path)) = (&session.original, &request.path) {
                original.refuse(path)?;
            }
            let accepted = &request.accepted;
            let outcome = match &request.path {
                None => session.edit.save(accepted),
                Some(path) if request.copy => {
                    session.edit.save_copy(path, request.replace, accepted)
                }
                Some(path) => {
                    let kind = DeckKind::of(path)
                        .ok_or_else(|| WireError::bad_request("not a kind of deck"))?;
                    session.edit.save_as(path, kind, request.replace, accepted)
                }
            }
            .map_err(|e| wire(&e))?;
            let (saved, asks) = match outcome {
                Saved::Written => (true, Vec::new()),
                Saved::Asks(asks) => (false, asks.into_iter().map(question).collect()),
            };
            Ok(object(json!({
                "saved": saved,
                "asks": asks,
                "modified": session.edit.is_modified(),
            })))
        })
    }

    /// Sets or removes the password the deck is saved with. The answer has
    /// `protected` and `modified`.
    pub fn set_password(&self, request: PasswordRequest) -> Result<Fields, WireError> {
        self.idle(request.handle)?;
        let password = request.password.map(Password::new);
        if password.as_ref().is_some_and(Password::is_empty) {
            return Err(WireError::bad_request("a password cannot be empty"));
        }
        self.sessions.with(request.handle, |session| {
            session.edit.set_password(password);
            Ok(object(json!({
                "protected": session.edit.deck().protected(),
                "modified": session.edit.is_modified(),
            })))
        })
    }

    /// Keeps objects or slides for `paste` and `pasteSlides` edits.
    pub fn copy(&self, request: CopyRequest) -> Result<Fields, WireError> {
        self.sessions.with(request.handle, |session| {
            if let Some(slide) = request.slide {
                let data = session
                    .edit
                    .copy(SlideId(slide), &request.shapes)
                    .map_err(|e| wire(&e))?;
                self.clipboard().objects = Some(data.into());
            } else {
                let slides: Vec<SlideId> = request.slides.iter().copied().map(SlideId).collect();
                let data = session.edit.copy_slides(&slides).map_err(|e| wire(&e))?;
                self.clipboard().slides = Some(data);
            }
            Ok(Fields::new())
        })
    }

    /// The lines a dragged object snaps to.
    pub fn guides(&self, request: GuidesRequest) -> Result<Fields, WireError> {
        self.sessions.with(request.handle, |session| {
            let guides: Vec<Value> = session
                .edit
                .guides(SlideId(request.slide), &request.moving)
                .map_err(|e| wire(&e))?
                .into_iter()
                .map(|g| json!({ "vertical": g.vertical, "at": g.at }))
                .collect();
            Ok(object(json!({ "guides": guides })))
        })
    }

    /// A picture file put on a slide, answered as an edit is.
    /// Gives an item of a diagram the picture in a file.
    pub fn diagram_picture(&self, request: DiagramPictureRequest) -> Result<Fields, WireError> {
        self.idle(request.handle)?;
        let data = file_bytes(&request.path, "a picture")?;
        self.sessions.with(request.handle, |session| {
            let made = session
                .edit
                .apply(Op::Diagram {
                    slide: SlideId(request.slide),
                    shape: request.shape,
                    op: DiagramOp::SetPicture {
                        point: request.point.clone(),
                        data,
                    },
                })
                .map_err(|e| wire(&e))?;
            changed(session, &made)
        })
    }

    /// An audio or video file put on a slide, answered as an edit is.
    pub fn insert_media(&self, request: InsertMediaRequest) -> Result<Fields, WireError> {
        self.idle(request.handle)?;
        let data = file_bytes(&request.path, "a video or sound")?;
        let poster = request
            .poster
            .as_deref()
            .map(|p| file_bytes(p, "a picture"))
            .transpose()?;
        let extension = request
            .path
            .extension()
            .and_then(|e| e.to_str())
            .ok_or_else(|| WireError::bad_request("the file's name says no format"))?
            .to_owned();
        let [x, y, width, height] = request.at;
        let at = Rect {
            x,
            y,
            width,
            height,
        };
        self.sessions.with(request.handle, |session| {
            let made = session
                .edit
                .apply(Op::Object {
                    slide: SlideId(request.slide),
                    op: ObjectOp::InsertMedia {
                        data,
                        extension,
                        poster,
                        at,
                    },
                })
                .map_err(|e| wire(&e))?;
            changed(session, &made)
        })
    }

    /// Gives a clip the picture in a file.
    pub fn set_poster(&self, request: PosterRequest) -> Result<Fields, WireError> {
        self.idle(request.handle)?;
        let poster = Some(file_bytes(&request.path, "a picture")?);
        self.sessions.with(request.handle, |session| {
            let made = session
                .edit
                .apply(Op::Object {
                    slide: SlideId(request.slide),
                    op: ObjectOp::SetMedia {
                        shape: request.shape,
                        change: MediaChange {
                            poster,
                            ..MediaChange::default()
                        },
                    },
                })
                .map_err(|e| wire(&e))?;
            changed(session, &made)
        })
    }

    /// Adds a caption track to a clip from a file.
    pub fn add_caption(&self, request: AddCaptionRequest) -> Result<Fields, WireError> {
        self.idle(request.handle)?;
        let track = file_bytes(&request.path, "a caption file")?;
        let label = request.label.unwrap_or_else(|| {
            let stem = request.path.file_stem().unwrap_or_default();
            stem.to_string_lossy().into_owned()
        });
        let caption = NewCaption {
            track,
            label,
            language: request.language.unwrap_or_default(),
        };
        self.sessions.with(request.handle, |session| {
            let made = session
                .edit
                .apply(Op::Object {
                    slide: SlideId(request.slide),
                    op: ObjectOp::SetMedia {
                        shape: request.shape,
                        change: MediaChange {
                            caption: Some(caption),
                            ..MediaChange::default()
                        },
                    },
                })
                .map_err(|e| wire(&e))?;
            changed(session, &made)
        })
    }

    pub fn insert_picture(&self, request: PictureRequest) -> Result<Fields, WireError> {
        self.idle(request.handle)?;
        let data = file_bytes(&request.path, "a picture")?;
        let [x, y, width, height] = request.at;
        let at = Rect {
            x,
            y,
            width,
            height,
        };
        self.sessions.with(request.handle, |session| {
            let made = session
                .edit
                .apply(Op::Object {
                    slide: SlideId(request.slide),
                    op: ObjectOp::InsertPicture { data, at },
                })
                .map_err(|e| wire(&e))?;
            changed(session, &made)
        })
    }

    /// Fills shapes, or the slide's background, with a picture file.
    pub fn picture_fill(&self, request: PictureFillRequest) -> Result<Fields, WireError> {
        self.idle(request.handle)?;
        let data = file_bytes(&request.path, "a picture")?;
        let slide = SlideId(request.slide);
        let op = if request.shapes.is_empty() {
            Op::Slides(SlideOp::SetPictureBackground {
                slides: vec![slide],
                data,
                tile: request.tile,
            })
        } else {
            Op::Object {
                slide,
                op: ObjectOp::SetPictureFill {
                    shapes: request.shapes,
                    data,
                    tile: request.tile,
                },
            }
        };
        self.sessions.with(request.handle, |session| {
            let made = session.edit.apply(op).map_err(|e| wire(&e))?;
            changed(session, &made)
        })
    }

    /// Gives a master the theme of a file.
    pub fn apply_theme_file(&self, request: ThemeFileRequest) -> Result<Fields, WireError> {
        let op = Op::Design {
            op: DesignOp::ApplyThemeFile {
                master: request.master,
                path: request.path,
            },
        };
        self.idle(request.handle)?;
        self.sessions.with(request.handle, |session| {
            let made = session.edit.apply(op).map_err(|e| wire(&e))?;
            changed(session, &made)
        })
    }
}
