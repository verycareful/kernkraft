// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Books behind request strings, as `dev.kern.epubbridge.KernkraftEpub`, over
//! `kernkraft-epub-engine`. A picture travels apart, into a direct buffer of
//! the `length` that [`Books::image_info`] answers.

use std::sync::OnceLock;

use kernkraft_epub_engine::{
    ChapterRequest, CreateRequest, EditRequest, Engine, FindRequest, HandleRequest, ImageRequest,
    OpenRequest, ReplaceRequest, SaveRequest,
};
use kernkraft_pdf_engine::{JobRequest, WireError};

use crate::guard::{respond, run};

/// The open books.
#[derive(Default)]
pub struct Books {
    engine: Engine,
}

macro_rules! operation {
    ($(#[$doc:meta])* $name:ident, $request:ty) => {
        $(#[$doc])*
        pub fn $name(&self, request: &str) -> String {
            run(request, |request: $request| self.engine.$name(request))
        }
    };
}

impl Books {
    pub fn new() -> Books {
        Books::default()
    }

    operation!(open, OpenRequest);
    operation!(create, CreateRequest);
    operation!(blocks, ChapterRequest);
    operation!(edit, EditRequest);
    operation!(undo, HandleRequest);
    operation!(redo, HandleRequest);
    operation!(find, FindRequest);
    operation!(replace, ReplaceRequest);
    operation!(save, SaveRequest);

    pub fn close(&self, request: &str) -> String {
        run(request, |request: HandleRequest| {
            Ok(self.engine.close(request))
        })
    }

    pub fn cancel_job(&self, request: &str) -> String {
        run(request, |request: JobRequest| {
            Ok(self.engine.cancel(request))
        })
    }

    /// A picture's `type` and `length` in bytes.
    pub fn image_info(&self, request: &str) -> String {
        run(request, |request: ImageRequest| {
            Ok(self.engine.image(request)?.0)
        })
    }

    /// The picture's bytes, put at the start of `buffer`, with `type` and
    /// `length` in the answer.
    pub fn image(&self, request: &str, buffer: &mut [u8]) -> String {
        respond(|| {
            let request: ImageRequest = serde_json::from_str(request)
                .map_err(|error| WireError::bad_request(format!("the request: {error}")))?;
            let (fields, bytes) = self.engine.image(request)?;
            crate::fill(buffer, &bytes)?;
            Ok(fields)
        })
    }
}

/// The books the JNI exports use.
pub fn books() -> &'static Books {
    static BOOKS: OnceLock<Books> = OnceLock::new();
    BOOKS.get_or_init(Books::new)
}
