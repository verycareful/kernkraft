// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! JNI adapter that exposes `kernkraft-pdf-engine` to Kern Android as
//! `dev.kern.pdfbridge.KernkraftPdf`, and `kernkraft-markdown`,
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
//! `jni`. The core crates never do. The operations are those of
//! `kernkraft-pdf-engine`, `kernkraft-markdown`, `kernkraft-syntax` and
//! `kernkraft-code`; [`bridge`], [`stateless`], [`markdown`], [`syntax`] and
//! [`code`] put request strings in front of them, and each `Java_*` export
//! in [`exports`] is a thin shell over one of those, so the operations are
//! tested on the host without a JVM.

pub mod bridge;
pub mod code;
pub mod exports;
pub mod guard;
pub mod markdown;
pub mod open;
pub mod stateless;
pub mod syntax;
