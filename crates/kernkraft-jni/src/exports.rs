// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The `Java_dev_kern_*` symbols of the classes the crate names. Each reads its
//! request string, calls the function of this crate that does the work and
//! returns its answer as a Java string. The work, and every panic net, is
//! in the functions they call: these are shells.

use jni::errors::ThrowRuntimeExAndDefault;
use jni::objects::{JByteBuffer, JClass, JObject, JString, JValue};
use jni::{jni_sig, jni_str, Env, EnvUnowned};

use kernkraft_pdf_engine::WireError;

use crate::bridge::bridge;
use crate::code;
use crate::epub::books;
use crate::guard::respond;
use crate::markdown;
use crate::slides::{self, with_slides};
use crate::spell::spelling;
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

/// The local references one event's strings need.
const EVENT_REFERENCES: usize = 8;

/// Gives `screen` one event of a running macro through its
/// `String exchange(String)` and answers what it returned.
fn exchange(
    env: &mut Env<'_>,
    screen: &JObject<'_>,
    event: &str,
) -> jni::errors::Result<Option<String>> {
    env.with_local_frame(EVENT_REFERENCES, |env| {
        let event = JString::from_str(env, event)?;
        let answer = env
            .call_method(
                screen,
                jni_str!("exchange"),
                jni_sig!("(Ljava/lang/String;)Ljava/lang/String;"),
                &[JValue::Object(&event)],
            )?
            .l()?;
        if answer.is_null() {
            return Ok(None);
        }
        let answer = env.cast_local::<JString>(answer)?;
        Ok(Some(answer.try_to_string(env)?))
    })
}

/// Runs a macro of the deck, its events going to `screen`. An exception the
/// screen throws is thrown on to the caller once the run has ended, and no
/// later event reaches the screen. It stops a macro that waits for an answer;
/// after an event that takes none, the macro runs on to its end.
#[no_mangle]
pub extern "system" fn Java_dev_kern_slidesbridge_KernkraftSlides_nativeRunMacro<'local>(
    mut env: EnvUnowned<'local>,
    _class: JClass<'local>,
    request: JString<'local>,
    screen: JObject<'local>,
) -> JString<'local> {
    env.with_env(|env| {
        let reply = match read(env, &request) {
            Ok(text) => {
                let mut failed = None;
                let reply = with_slides(|slides| {
                    slides.run_macro(&text, &mut |event| {
                        // No call may follow one that failed, whose exception
                        // is still pending.
                        if failed.is_some() {
                            return None;
                        }
                        exchange(env, &screen, event).unwrap_or_else(|error| {
                            failed = Some(error);
                            None
                        })
                    })
                });
                if let Some(error) = failed {
                    return Err(error);
                }
                reply
            }
            Err(error) => respond(|| Err(error)),
        };
        give(env, &reply)
    })
    .resolve::<ThrowRuntimeExAndDefault>()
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
export!(
    Java_dev_kern_pdfbridge_KernkraftPdf_nativeNewDocument,
    stateless::new_document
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

/// Reads `request` and gives `operation` the request and the bytes of the
/// direct `buffer` to fill.
fn answer_into<'local>(
    env: &mut Env<'local>,
    request: &JString<'_>,
    buffer: &JByteBuffer<'_>,
    operation: impl FnOnce(&str, &mut [u8]) -> String,
) -> jni::errors::Result<JString<'local>> {
    let reply = match read(env, request) {
        Err(error) => respond(|| Err(error)),
        Ok(text) => match direct(env, buffer) {
            Err(error) => respond(|| Err(error)),
            Ok((address, capacity)) => {
                // SAFETY: the JVM guarantees that `capacity` bytes from
                // `address` belong to `buffer` while the buffer object is
                // alive, and `buffer` is a local reference that is alive
                // until the export returns. The application does not touch
                // the buffer during the call (documented on the macro that
                // defines these exports), so nothing else reads or writes
                // these bytes.
                let bytes = unsafe { std::slice::from_raw_parts_mut(address, capacity) };
                operation(&text, bytes)
            }
        },
    };
    give(env, &reply)
}

/// Defines the export `$symbol`, which answers `$operation` applied to the
/// request string and a direct `ByteBuffer` to fill. The application holds
/// the buffer, unused by any other thread, until the call returns.
macro_rules! export_into {
    ($symbol:ident, $operation:expr) => {
        #[no_mangle]
        pub extern "system" fn $symbol<'local>(
            mut env: EnvUnowned<'local>,
            _class: JClass<'local>,
            request: JString<'local>,
            buffer: JByteBuffer<'local>,
        ) -> JString<'local> {
            env.with_env(|env| answer_into(env, &request, &buffer, $operation))
                .resolve::<ThrowRuntimeExAndDefault>()
        }
    };
}

// Draws a page; the application allocates the buffer after `renderSize`.
export_into!(Java_dev_kern_pdfbridge_KernkraftPdf_nativeRender, |r, b| {
    bridge().render(r, b)
});
export_into!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeRender,
    |r, b| with_slides(|s| s.render(r, b))
);
export_into!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeThumbnail,
    |r, b| with_slides(|s| s.thumbnail(r, b))
);
export!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeInsertMedia,
    |r| with_slides(|s| s.insert_media(r))
);
export!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeSetPoster,
    |r| with_slides(|s| s.set_poster(r))
);
export!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeAddCaption,
    |r| with_slides(|s| s.add_caption(r))
);
export!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeMacros,
    |r| with_slides(|s| s.macros(r))
);
export!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeStopMacro,
    |r| with_slides(|s| s.stop_macro(r))
);
export!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeExportPdf,
    |r| with_slides(|s| s.export_pdf(r))
);
export!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeExportPicture,
    |r| with_slides(|s| s.export_picture(r))
);
export!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeAnimations,
    |r| with_slides(|s| s.animations(r))
);
export!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeMedia,
    |r| { with_slides(|s| s.media(r)) }
);
export_into!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeMediaBytes,
    |r, b| with_slides(|s| s.media_bytes(r, b))
);
export_into!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeCaption,
    |r, b| with_slides(|s| s.caption(r, b))
);
export_into!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeStill,
    |r, b| with_slides(|s| s.still(r, b))
);
export_into!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeMorphPicture,
    |r, b| with_slides(|s| s.morph_picture(r, b))
);
export_into!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeModelPicture,
    |r, b| with_slides(|s| s.model_picture(r, b))
);
export_into!(
    Java_dev_kern_epubbridge_KernkraftEpub_nativeImage,
    |r, b| books().image(r, b)
);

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

// Decks; see the slides module.
export!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeInit,
    slides::init
);
export!(Java_dev_kern_slidesbridge_KernkraftSlides_nativeOpen, |r| {
    with_slides(|s| s.open(r))
});
export!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeClose,
    |r| with_slides(|s| s.close(r))
);
export!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeSlide,
    |r| with_slides(|s| s.slide(r))
);
export!(Java_dev_kern_slidesbridge_KernkraftSlides_nativeText, |r| {
    with_slides(|s| s.text(r))
});
export!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeSearch,
    |r| with_slides(|s| s.search(r))
);
export!(Java_dev_kern_slidesbridge_KernkraftSlides_nativeEdit, |r| {
    with_slides(|s| s.edit(r))
});
export!(Java_dev_kern_slidesbridge_KernkraftSlides_nativeUndo, |r| {
    with_slides(|s| s.undo(r))
});
export!(Java_dev_kern_slidesbridge_KernkraftSlides_nativeRedo, |r| {
    with_slides(|s| s.redo(r))
});
export!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeCompose,
    |r| with_slides(|s| s.compose(r))
);
export!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeCommit,
    |r| with_slides(|s| s.commit(r))
);
export!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeParagraphs,
    |r| with_slides(|s| s.paragraphs(r))
);
export!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeCaret,
    |r| with_slides(|s| s.caret(r))
);
export!(Java_dev_kern_slidesbridge_KernkraftSlides_nativeHit, |r| {
    with_slides(|s| s.hit(r))
});
export!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeHitLayer,
    |r| with_slides(|s| s.hit_layer(r))
);
export!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeSelection,
    |r| with_slides(|s| s.selection(r))
);
export!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeMoveCaret,
    |r| with_slides(|s| s.move_caret(r))
);
export!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeSelectionStyle,
    |r| with_slides(|s| s.selection_style(r))
);
export!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeObjects,
    |r| with_slides(|s| s.objects(r))
);
export!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeObjectDetails,
    |r| with_slides(|s| s.object_details(r))
);
export!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeChartData,
    |r| with_slides(|s| s.chart_data(r))
);
export!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeComments,
    |r| with_slides(|s| s.comments(r))
);
export!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeHeaderFooter,
    |r| with_slides(|s| s.header_footer(r))
);
export!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeDesign,
    |r| with_slides(|s| s.design(r))
);
export!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeDiagram,
    |r| with_slides(|s| s.diagram(r))
);
export!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeDiagramGallery,
    |r| with_slides(|s| s.diagram_gallery(r))
);
export!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeCopyStyle,
    |r| with_slides(|s| s.copy_style(r))
);
export!(Java_dev_kern_slidesbridge_KernkraftSlides_nativeFind, |r| {
    with_slides(|s| s.find(r))
});
export!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeLayouts,
    |r| with_slides(|s| s.layouts(r))
);
export!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeThemes,
    |r| with_slides(|s| s.themes(r))
);
export!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeNewDeck,
    |r| with_slides(|s| s.new_deck(r))
);
export!(Java_dev_kern_slidesbridge_KernkraftSlides_nativeSave, |r| {
    with_slides(|s| s.save(r))
});
export!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeSetPassword,
    |r| with_slides(|s| s.set_password(r))
);
export!(Java_dev_kern_slidesbridge_KernkraftSlides_nativeCopy, |r| {
    with_slides(|s| s.copy(r))
});
export!(Java_dev_kern_slidesbridge_KernkraftSlides_nativeShow, |r| {
    with_slides(|s| s.show(r))
});
export!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeFrame,
    |r| { with_slides(|s| s.frame(r)) }
);
export!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeTransition,
    |r| with_slides(|s| s.transition(r))
);
export!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeGuides,
    |r| with_slides(|s| s.guides(r))
);
export!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeDiagramPicture,
    |r| with_slides(|s| s.diagram_picture(r))
);
export!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeInsertPicture,
    |r| with_slides(|s| s.insert_picture(r))
);
export!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativePictureFill,
    |r| with_slides(|s| s.picture_fill(r))
);
export!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativePictureBullet,
    |r| with_slides(|s| s.picture_bullet(r))
);
export!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeEmbeddedFile,
    |r| with_slides(|s| s.embedded_file(r))
);
export!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeSaveEmbedded,
    |r| with_slides(|s| s.save_embedded(r))
);
export!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeApplyThemeFile,
    |r| with_slides(|s| s.apply_theme_file(r))
);
export!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeInsertModel,
    |r| with_slides(|s| s.insert_model(r))
);
export!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeModelInfo,
    |r| with_slides(|s| s.model_info(r))
);
export!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeSpelling,
    |r| with_slides(|s| s.spelling(r))
);
export!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeSetSystemFonts,
    |r| with_slides(|s| s.set_system_fonts(r))
);
export!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeSetLimits,
    |r| with_slides(|s| s.set_limits(r))
);
export!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeTryGpuAgain,
    |r| with_slides(|s| s.try_gpu_again(r))
);
export!(
    Java_dev_kern_slidesbridge_KernkraftSlides_nativeCancelJob,
    |r| with_slides(|s| s.cancel_job(r))
);

// Books; see the epub module.
export!(Java_dev_kern_epubbridge_KernkraftEpub_nativeOpen, |r| {
    books().open(r)
});
export!(Java_dev_kern_epubbridge_KernkraftEpub_nativeCreate, |r| {
    books().create(r)
});
export!(Java_dev_kern_epubbridge_KernkraftEpub_nativeClose, |r| {
    books().close(r)
});
export!(Java_dev_kern_epubbridge_KernkraftEpub_nativeBlocks, |r| {
    books().blocks(r)
});
export!(
    Java_dev_kern_epubbridge_KernkraftEpub_nativeImageInfo,
    |r| { books().image_info(r) }
);
export!(Java_dev_kern_epubbridge_KernkraftEpub_nativeEdit, |r| {
    books().edit(r)
});
export!(Java_dev_kern_epubbridge_KernkraftEpub_nativeUndo, |r| {
    books().undo(r)
});
export!(Java_dev_kern_epubbridge_KernkraftEpub_nativeRedo, |r| {
    books().redo(r)
});
export!(Java_dev_kern_epubbridge_KernkraftEpub_nativeFind, |r| {
    books().find(r)
});
export!(Java_dev_kern_epubbridge_KernkraftEpub_nativeReplace, |r| {
    books().replace(r)
});
export!(Java_dev_kern_epubbridge_KernkraftEpub_nativeSave, |r| {
    books().save(r)
});
export!(
    Java_dev_kern_epubbridge_KernkraftEpub_nativeCancelJob,
    |r| { books().cancel_job(r) }
);

// Spelling; see the spell module.
export!(
    Java_dev_kern_spellbridge_KernkraftSpell_nativeSetDictionaries,
    |r| { spelling().set_dictionaries(r) }
);
export!(
    Java_dev_kern_spellbridge_KernkraftSpell_nativeLanguages,
    |r| { spelling().languages(r) }
);
export!(Java_dev_kern_spellbridge_KernkraftSpell_nativeCheck, |r| {
    spelling().check(r)
});
export!(
    Java_dev_kern_spellbridge_KernkraftSpell_nativeSuggest,
    |r| { spelling().suggest(r) }
);
export!(
    Java_dev_kern_spellbridge_KernkraftSpell_nativeSetWords,
    |r| { spelling().set_words(r) }
);
