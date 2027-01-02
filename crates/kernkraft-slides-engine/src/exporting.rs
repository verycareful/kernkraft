// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A deck written out as a PDF, or a slide as a picture, for the apps to
//! keep, share or print. The deck's own file is never written here.

use std::path::{Path, PathBuf};

use kernkraft_fs::{write_bytes_atomic, Expect, FsError};
use kernkraft_pdf_engine::{Fields, JobId, WireError};
use kernkraft_pptx::EmbeddedFile;
use kernkraft_pptx::{ExportOptions, Paper, PerPage, PictureFormat, PrintLayout, SlideId};
use serde::Deserialize;
use serde_json::json;

use crate::{object, wire, Engine, ObjectRequest};

/// The quality of a JPEG where none is asked: near enough to the slide that
/// its text stays clean.
const JPEG_QUALITY: u8 = 92;

#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LayoutName {
    #[default]
    Slides,
    Handouts,
    Notes,
    Outline,
}

#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PaperName {
    #[default]
    A4,
    Letter,
}

/// `P` is the path as the adapter's wire carries it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ExportPdfRequest<P = PathBuf> {
    pub handle: i64,
    /// A path ending in `.pdf`.
    pub path: P,
    /// Whether a file already there may be replaced: the user said so.
    #[serde(default)]
    pub replace: bool,
    #[serde(default)]
    pub layout: LayoutName,
    /// Slides a sheet of handouts: 1, 2, 3, 4, 6 or 9.
    pub per_page: Option<u8>,
    /// The ids of the slides wanted, all where absent.
    pub slides: Option<Vec<u32>>,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub frames: bool,
    #[serde(default)]
    pub grey: bool,
    #[serde(default)]
    pub paper: PaperName,
    pub job: Option<JobId>,
}

/// `P` is the path as the adapter's wire carries it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ExportPictureRequest<P = PathBuf> {
    pub handle: i64,
    pub slide: u32,
    /// A path ending in `.png`, `.jpg` or `.jpeg`, which says the kind.
    pub path: P,
    #[serde(default)]
    pub replace: bool,
    /// Pixels across.
    pub width: u32,
    /// Of a JPEG, from 1 to 100.
    pub quality: Option<u8>,
    pub job: Option<JobId>,
}

/// `P` is the path as the adapter's wire carries it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaveEmbeddedRequest<P = PathBuf> {
    pub handle: i64,
    pub slide: u32,
    pub shape: u32,
    pub path: P,
    #[serde(default)]
    pub replace: bool,
}

impl<P> SaveEmbeddedRequest<P> {
    /// The same request with its path turned into another form.
    pub fn try_map_path<Q, E>(
        self,
        turn: impl FnOnce(P) -> Result<Q, E>,
    ) -> Result<SaveEmbeddedRequest<Q>, E> {
        Ok(SaveEmbeddedRequest {
            handle: self.handle,
            slide: self.slide,
            shape: self.shape,
            path: turn(self.path)?,
            replace: self.replace,
        })
    }
}

impl<P> ExportPdfRequest<P> {
    /// The same request with its path turned into another form.
    pub fn try_map_path<Q, E>(
        self,
        turn: impl FnOnce(P) -> Result<Q, E>,
    ) -> Result<ExportPdfRequest<Q>, E> {
        Ok(ExportPdfRequest {
            handle: self.handle,
            path: turn(self.path)?,
            replace: self.replace,
            layout: self.layout,
            per_page: self.per_page,
            slides: self.slides,
            hidden: self.hidden,
            frames: self.frames,
            grey: self.grey,
            paper: self.paper,
            job: self.job,
        })
    }
}

impl<P> ExportPictureRequest<P> {
    /// The same request with its path turned into another form.
    pub fn try_map_path<Q, E>(
        self,
        turn: impl FnOnce(P) -> Result<Q, E>,
    ) -> Result<ExportPictureRequest<Q>, E> {
        Ok(ExportPictureRequest {
            handle: self.handle,
            slide: self.slide,
            path: turn(self.path)?,
            replace: self.replace,
            width: self.width,
            quality: self.quality,
            job: self.job,
        })
    }
}

impl ExportPdfRequest {
    fn options(&self) -> Result<ExportOptions, WireError> {
        let layout = match self.layout {
            LayoutName::Slides => PrintLayout::Slides,
            LayoutName::Notes => PrintLayout::Notes,
            LayoutName::Outline => PrintLayout::Outline,
            LayoutName::Handouts => PrintLayout::Handouts(match self.per_page {
                Some(1) => PerPage::One,
                Some(2) => PerPage::Two,
                Some(3) => PerPage::Three,
                Some(4) => PerPage::Four,
                Some(6) | None => PerPage::Six,
                Some(9) => PerPage::Nine,
                Some(_) => return Err(WireError::bad_request("handouts take 1, 2, 3, 4, 6 or 9")),
            }),
        };
        Ok(ExportOptions {
            layout,
            slides: self
                .slides
                .as_ref()
                .map(|ids| ids.iter().map(|&id| SlideId(id)).collect()),
            hidden: self.hidden,
            frames: self.frames,
            grey: self.grey,
            paper: match self.paper {
                PaperName::A4 => Paper::A4,
                PaperName::Letter => Paper::Letter,
            },
        })
    }
}

/// The path's extension in lower case, which must be one of `kinds`: an
/// export is then never put over a document.
fn kind<'a>(path: &Path, kinds: &[&'a str]) -> Result<&'a str, WireError> {
    let written = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    kinds
        .iter()
        .find(|&&k| k == written)
        .copied()
        .ok_or_else(|| {
            WireError::bad_request(format!(
                "the file's name must end in {}",
                kinds.join(" or ")
            ))
        })
}

fn put(path: &Path, replace: bool, bytes: &[u8]) -> Result<Fields, WireError> {
    let expect = if replace {
        Expect::Anything
    } else {
        Expect::Nothing
    };
    write_bytes_atomic(path, expect, bytes).map_err(|error| {
        let name = match error {
            FsError::Exists { .. } => "Exists",
            _ => "Io",
        };
        WireError::new(name, error.to_string())
    })?;
    Ok(Fields::new())
}

impl Engine {
    /// Writes the deck as a PDF. An `Exists` error asks for the user's word
    /// before the request is made again with `replace`.
    pub fn export_pdf(&self, request: ExportPdfRequest) -> Result<Fields, WireError> {
        kind(&request.path, &["pdf"])?;
        let options = request.options()?;
        let running = self.jobs.begin(request.job, Some(request.handle))?;
        let bytes = self.sessions.with(request.handle, |session| {
            session
                .edit
                .deck_mut()
                .export_pdf(&options, &running)
                .map_err(|e| wire(&e))
        })?;
        put(&request.path, request.replace, &bytes)
    }

    /// The file an object embeds: the name to offer for it, the program that
    /// made it and its length in bytes.
    pub fn embedded_file(&self, request: ObjectRequest) -> Result<Fields, WireError> {
        let file = self.embedded(request.handle, request.slide, request.shape)?;
        Ok(object(json!({
            "name": file.name,
            "program": file.program,
            "size": file.bytes.len(),
        })))
    }

    /// Writes the file an object embeds where the user chose. Nothing of it
    /// is opened or run.
    pub fn save_embedded(&self, request: SaveEmbeddedRequest) -> Result<Fields, WireError> {
        let file = self.embedded(request.handle, request.slide, request.shape)?;
        // The old presentation the deck came from is never written.
        self.sessions
            .with(request.handle, |session| match &session.original {
                Some(original) => original.refuse(&request.path),
                None => Ok(()),
            })?;
        put(&request.path, request.replace, &file.bytes)
    }

    fn embedded(&self, handle: i64, slide: u32, shape: u32) -> Result<EmbeddedFile, WireError> {
        self.sessions.with(handle, |session| {
            session
                .edit
                .deck()
                .embedded_file(SlideId(slide), shape)
                .map_err(|e| wire(&e))
        })
    }

    /// Writes one slide as a picture.
    pub fn export_picture(&self, request: ExportPictureRequest) -> Result<Fields, WireError> {
        let format = match kind(&request.path, &["png", "jpg", "jpeg"])? {
            "png" => PictureFormat::Png,
            _ => PictureFormat::Jpeg(request.quality.unwrap_or(JPEG_QUALITY).clamp(1, 100)),
        };
        let running = self.jobs.begin(request.job, Some(request.handle))?;
        let bytes = self.sessions.with(request.handle, |session| {
            session
                .edit
                .deck_mut()
                .export_picture(SlideId(request.slide), request.width, format, &running)
                .map_err(|e| wire(&e))
        })?;
        put(&request.path, request.replace, &bytes)
    }
}
