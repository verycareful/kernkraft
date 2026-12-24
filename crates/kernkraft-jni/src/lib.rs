// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! JNI adapter that exposes `kernkraft-pdf-engine` to Kern Android as
//! `dev.kern.pdfbridge.KernkraftPdf`, `kernkraft-slides-engine` as
//! `dev.kern.slidesbridge.KernkraftSlides`, `kernkraft-epub-engine` as
//! `dev.kern.epubbridge.KernkraftEpub`, `kernkraft-spell` as
//! `dev.kern.spellbridge.KernkraftSpell`, and `kernkraft-markdown`,
//! `kernkraft-syntax` and `kernkraft-code` as
//! `dev.kern.markdownbridge.KernkraftMarkdown`, in
//! `libkernkraft_jni.so`.
//!
//! Every operation takes one JSON request string and answers one JSON
//! string: the answer's fields with `"ok":true`, or `{"ok":false,"kind":
//! ...,"message":...}`, with `"path"` and `"details"` when the failure has
//! them (see [`guard`]). The pixels of a render are the one
//! thing that does not travel as JSON. A panic in any operation is caught
//! and answered as a `Panic` failure.
//!
//! This is an adapter crate: it is the only kernkraft crate that depends on
//! `jni`. The core crates never do. The operations are those of the crates
//! above; [`bridge`], [`stateless`], [`slides`], [`epub`], [`spell`],
//! [`markdown`], [`syntax`] and [`code`] put request strings in front of
//! them, and each `Java_*` export
//! in [`exports`] is a thin shell over one of those, so the operations are
//! tested on the host without a JVM.

pub mod bridge;
pub mod code;
pub mod epub;
pub mod exports;
pub mod guard;
pub mod markdown;
pub mod open;
pub mod slides;
pub mod spell;
pub mod stateless;
pub mod syntax;

/// Puts `bytes` at the start of `buffer`, or says how much it needs.
pub(crate) fn fill(buffer: &mut [u8], bytes: &[u8]) -> Result<(), kernkraft_pdf_engine::WireError> {
    let given = buffer.len();
    let Some(start) = buffer.get_mut(..bytes.len()) else {
        return Err(kernkraft_pdf_engine::WireError::buffer_too_small(
            bytes.len() as u64,
            given as u64,
        ));
    };
    start.copy_from_slice(bytes);
    Ok(())
}
