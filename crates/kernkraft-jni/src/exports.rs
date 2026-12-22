// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The `Java_dev_kern_pdfbridge_KernkraftPdf_*` and
//! `Java_dev_kern_markdownbridge_KernkraftMarkdown_*` symbols. Each reads its
//! request string, calls the function of this crate that does the work and
//! returns its answer as a Java string. The work, and every panic net, is
//! in the functions they call: these are shells.

use jni::errors::ThrowRuntimeExAndDefault;
use jni::objects::{JByteBuffer, JClass, JString};
use jni::{Env, EnvUnowned};

use kernkraft_pdf_engine::WireError;

use crate::bridge::bridge;
use crate::code;
use crate::guard::respond;
use crate::markdown;
use crate::stateless;
use crate::syntax;

/// Reads `request` and gives the answer of `operation` to it. A request
/// string the JVM cannot give is answered as `BadRequest`. An answer the JVM
/// cannot take is an `Err`, which [`export!`] turns into null with an
/// exception for Kotlin: the one the JVM already raised, or else a
/// `RuntimeException`.
fn answer<'local>(
    env: &mut Env<'local>,
    request: &JString<'_>,
    operation: impl FnOnce(&str) -> String,
) -> jni::errors::Result<JString<'local>> {
    let reply = match read(env, request) {
        Ok(text) => operation(&text),
        Err(error) => respond(|| Err(error)),
    };
    give(env, &reply)
}

fn read(env: &Env<'_>, request: &JString<'_>) -> Result<String, WireError> {
    request.try_to_string(env).map_err(|error| {
        WireError::bad_request(format!("the request string could not be read: {error}"))
    })
}

fn give<'local>(env: &mut Env<'local>, reply: &str) -> jni::errors::Result<JString<'local>> {
    JString::from_str(env, reply)
}

/// Defines the export `$symbol`, which answers `$operation` applied to the
/// request string.
macro_rules! export {
    ($symbol:ident, $operation:expr) => {
        #[no_mangle]
        pub extern "system" fn $symbol<'local>(
            mut env: EnvUnowned<'local>,
            _class: JClass<'local>,
            request: JString<'local>,
        ) -> JString<'local> {
            env.with_env(|env| answer(env, &request, $operation))
                .resolve::<ThrowRuntimeExAndDefault>()
        }
    };
}

export!(
    Java_dev_kern_pdfbridge_KernkraftPdf_nativeMerge,
    stateless::merge_files
);
export!(
    Java_dev_kern_pdfbridge_KernkraftPdf_nativeSplitRanges,
    stateless::split_by_ranges
);
export!(
    Java_dev_kern_pdfbridge_KernkraftPdf_nativeExtract,
    stateless::extract_pages
);
export!(
    Java_dev_kern_pdfbridge_KernkraftPdf_nativeCompactFile,
    stateless::compact_file
);
export!(Java_dev_kern_pdfbridge_KernkraftPdf_nativeOpen, |r| bridge(
)
.open(r));
export!(Java_dev_kern_pdfbridge_KernkraftPdf_nativeClose, |r| {
    bridge().close(r)
});
export!(Java_dev_kern_pdfbridge_KernkraftPdf_nativePageInfo, |r| {
    bridge().page_info(r)
});
export!(Java_dev_kern_pdfbridge_KernkraftPdf_nativeText, |r| bridge(
)
.text(r));
export!(Java_dev_kern_pdfbridge_KernkraftPdf_nativePageFonts, |r| {
    bridge().page_fonts(r)
});
export!(Java_dev_kern_pdfbridge_KernkraftPdf_nativeSearch, |r| {
    bridge().search(r)
});
export!(Java_dev_kern_pdfbridge_KernkraftPdf_nativeLinks, |r| {
    bridge().links(r)
});
export!(
    Java_dev_kern_pdfbridge_KernkraftPdf_nativeAnnotations,
    |r| bridge().annotations(r)
);
export!(Java_dev_kern_pdfbridge_KernkraftPdf_nativeApply, |r| {
    bridge().apply(r)
});
export!(Java_dev_kern_pdfbridge_KernkraftPdf_nativeUndo, |r| bridge(
)
.undo(r));
export!(Java_dev_kern_pdfbridge_KernkraftPdf_nativeRedo, |r| bridge(
)
.redo(r));
export!(
    Java_dev_kern_pdfbridge_KernkraftPdf_nativeAppendSince,
    |r| bridge().append_since(r)
);
export!(
    Java_dev_kern_pdfbridge_KernkraftPdf_nativeConfirmAppended,
    |r| bridge().confirm_appended(r)
);
export!(Java_dev_kern_pdfbridge_KernkraftPdf_nativeCompact, |r| {
    bridge().compact(r)
});
export!(
    Java_dev_kern_pdfbridge_KernkraftPdf_nativeSetSystemFonts,
    |r| bridge().set_system_fonts(r)
);
export!(Java_dev_kern_pdfbridge_KernkraftPdf_nativeCancelJob, |r| {
    bridge().cancel_job(r)
});
export!(
    Java_dev_kern_pdfbridge_KernkraftPdf_nativeJobProgress,
    |r| { bridge().job_progress(r) }
);
export!(
    Java_dev_kern_pdfbridge_KernkraftPdf_nativeSetCmykProfile,
    |r| bridge().set_cmyk_profile(r)
);
export!(Java_dev_kern_pdfbridge_KernkraftPdf_nativeRenderSize, |r| {
    bridge().render_size(r)
});

/// Draws a page into a direct `ByteBuffer`. The application allocates it
/// after `renderSize` and holds it, unused by any other thread, until this
/// returns.
#[no_mangle]
pub extern "system" fn Java_dev_kern_pdfbridge_KernkraftPdf_nativeRender<'local>(
    mut env: EnvUnowned<'local>,
    _class: JClass<'local>,
    request: JString<'local>,
    buffer: JByteBuffer<'local>,
) -> JString<'local> {
    env.with_env(|env| {
        let reply = match read(env, &request) {
            Err(error) => respond(|| Err(error)),
            Ok(text) => match direct(env, &buffer) {
                Err(error) => respond(|| Err(error)),
                Ok((address, capacity)) => {
                    // SAFETY: the JVM guarantees that `capacity` bytes from
                    // `address` belong to `buffer` while the buffer object is
                    // alive, and `buffer` is a local reference that is alive
                    // until this function returns. The application does not
                    // touch the buffer during the call (documented on this
                    // export), so nothing else reads or writes these bytes.
                    let pixels = unsafe { std::slice::from_raw_parts_mut(address, capacity) };
                    bridge().render(&text, pixels)
                }
            },
        };
        give(env, &reply)
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}

/// The address and capacity of a direct buffer.
fn direct(env: &Env<'_>, buffer: &JByteBuffer<'_>) -> Result<(*mut u8, usize), WireError> {
    let not_direct = |error: jni::errors::Error| {
        WireError::bad_request(format!("the buffer is not a direct ByteBuffer: {error}"))
    };
    let address = env.get_direct_buffer_address(buffer).map_err(not_direct)?;
    let capacity = env.get_direct_buffer_capacity(buffer).map_err(not_direct)?;
    Ok((address, capacity))
}

// Renders Markdown for the preview; see the markdown module.
export!(
    Java_dev_kern_markdownbridge_KernkraftMarkdown_nativeRender,
    markdown::render
);

// The Markdown syntax in a source, for the editor's colouring; see the
// markdown module.
export!(
    Java_dev_kern_markdownbridge_KernkraftMarkdown_nativeSourceSpans,
    markdown::spans
);

// Syntax errors in JSON, TOML, YAML and XML for the text editor; see the
// syntax module.
export!(
    Java_dev_kern_markdownbridge_KernkraftMarkdown_nativeSyntaxCheck,
    syntax::check
);

// The language of a code file; see the code module.
export!(
    Java_dev_kern_markdownbridge_KernkraftMarkdown_nativeCodeLanguage,
    code::language
);

// Opens a code file's text; see the code module.
export!(
    Java_dev_kern_markdownbridge_KernkraftMarkdown_nativeCodeOpen,
    code::open
);

// Makes changes to an open code file; see the code module.
export!(
    Java_dev_kern_markdownbridge_KernkraftMarkdown_nativeCodeEdit,
    code::edit
);

// The colours of a range of an open code file; see the code module.
export!(
    Java_dev_kern_markdownbridge_KernkraftMarkdown_nativeCodeHighlight,
    code::highlight
);

// The syntax errors of an open code file; see the code module.
export!(
    Java_dev_kern_markdownbridge_KernkraftMarkdown_nativeCodeCheck,
    code::check
);

// Closes an open code file; see the code module.
export!(
    Java_dev_kern_markdownbridge_KernkraftMarkdown_nativeCodeClose,
    code::close
);
