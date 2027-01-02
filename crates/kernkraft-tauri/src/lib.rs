// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Tauri 2 plugin that exposes kernkraft to a webview.
//!
//! The plugin is named `kernkraft-tauri`; its commands ([`COMMANDS`]) are invoked
//! from JavaScript as `plugin:kernkraft-tauri|<command>` and are granted by the
//! permission set `kernkraft-tauri:default`. Paths cross the IPC boundary as
//! [`WirePath`], which is lossless for names that are not UTF-8, and every
//! failure as [`WireError`], whose `kind` is the name of the error variant.
//!
//! File operations, searches and the Documents walk run in the background
//! and report through events (`kernkraft://op-progress`, `op-conflict`,
//! `op-done`, and `search-hit` for the walks; see the `ops` items); folder
//! watches report `kernkraft://dir-changed` and `dir-gone`, thumbnails
//! `kernkraft://thumb`, theme changes `kernkraft://theme-changed`, and
//! volume changes (a mount, an unmount, a device appearing or going away)
//! `kernkraft://volumes-changed`, and a launched program that failed soon
//! after it started `kernkraft://launch-failed`.
//! PDF documents are opened into sessions the plugin holds (the `pdf_*`
//! commands; see `pdf_cmds`), which go with the window that opened them.
//! PowerPoint decks are opened the same way (the `slides_*` commands; see
//! `slides_cmds`), and EPUB books (the `epub_*` commands; see `epub_cmds`).
//! Spelling is checked by the `spell_*` commands, with positions in UTF-16
//! code units, and a deck's slides by `slides_spelling`, each text in its
//! own language. The bundled English dictionaries and the system's Hunspell
//! folder are read; see `spell_cmds`.
//! Markdown renders to the preview page's body (`markdown_render`), and
//! JSON, TOML, YAML and XML are checked for syntax errors (`syntax_check`).
//! Code files are named (`code_language`), and an open one is told of each
//! edit, coloured and checked (`code_open`, `code_edit`, `code_highlight`,
//! `code_check`, `code_close`), with positions in UTF-16 code units. It
//! goes with the window that opened it.
//! The preview page and its scripts are served from memory under the
//! [`PREVIEW_SCHEME`] URI scheme, with the page's content policy.
//! The same operations are methods of [`Kernkraft`], reached from Rust with
//! [`KernkraftExt::kernkraft`].
//!
//! This is an adapter crate: it is the only kernkraft crate that depends on
//! `tauri`. The core crates never do.

mod apps_cmds;
mod code_cmds;
mod commands;
mod epub_cmds;
mod error;
mod fs_cmds;
mod journal;
mod markdown_cmds;
mod ops;
mod pdf_cmds;
mod preview_scheme;
mod search_cmds;
mod slides_cmds;
mod spell_cmds;
mod state;
mod text_cmds;
mod theme_cmds;
mod thumb_cmds;
mod trash_cmds;
mod volumes_cmds;
mod watch;
mod wire;

include!("command_list.rs");

pub use apps_cmds::{
    LaunchFailed, WireApp, WireAppDefault, WireAppList, WireMime, WireOpened, WireServiceAction,
    WireServiceActions, EVENT_LAUNCH_FAILED,
};
pub use code_cmds::{
    WireChecked, WireCodeChange, WireCodeDocument, WireCodeError, WireCodeLanguage, WireHighlights,
    WireSpan,
};
pub use error::{PluginError, WireDetails, WireError, WireItemError, WireMove};
pub use fs_cmds::{WireEntry, WireSame, WireUndoOutcome, WireUndoState, WireUserDir, WireUserDirs};
pub use markdown_cmds::{WireDiagnostic, WireProblem, WireRendered};
pub use ops::{
    OpConflictEvent, OpDoneEvent, OpId, OpProgressEvent, WireDone, WireProperties, WireReport,
    EVENT_OP_CONFLICT, EVENT_OP_DONE, EVENT_OP_PROGRESS, PROGRESS_INTERVAL_MS,
};
pub use pdf_cmds::WirePdfSource;
pub use preview_scheme::{preview_response, PREVIEW_CSP, PREVIEW_SCHEME};
pub use search_cmds::{SearchHitEvent, WireScanDone, EVENT_SEARCH_HIT, SEARCH_BATCH, SEARCH_FLUSH};
pub use spell_cmds::{WireLanguage, WireLanguages, WireMisspelling};
pub use state::{Config, Kernkraft, KernkraftExt};
pub use text_cmds::{WireExpect, WireReadOnly, WireStamp, WireText};
pub use theme_cmds::{WireTheme, EVENT_THEME_CHANGED};
pub use thumb_cmds::{ThumbEvent, EVENT_THUMB};
pub use trash_cmds::{WireTrashListing, WireTrashedItem};
pub use volumes_cmds::{VolumesChanged, WireMount, WireVolumes, EVENT_VOLUMES_CHANGED};
pub use watch::{
    DirEvent, DEBOUNCE_MS, EVENT_DIR_CHANGED, EVENT_DIR_GONE, MAX_CHANGED, MAX_RENAMES,
};
pub use wire::{WirePath, WirePathError};

use tauri::plugin::TauriPlugin;
use tauri::{Manager, RunEvent, Runtime, WindowEvent};

/// Name the plugin registers under and the prefix of its permissions. It is
/// the package name: the plugin build files the ACL under that name, and
/// Tauri looks a command's plugin up by its runtime name.
pub const PLUGIN_NAME: &str = "kernkraft-tauri";

/// The `kernkraft-tauri` plugin with the user's own trash and MIME database, to
/// be passed to `tauri::Builder::plugin`.
pub fn init<R: Runtime>() -> TauriPlugin<R> {
    init_with(Config::default())
}

/// The `kernkraft-tauri` plugin with the trash and MIME database `config` names.
pub fn init_with<R: Runtime>(config: Config) -> TauriPlugin<R> {
    tauri::plugin::Builder::new(PLUGIN_NAME)
        .invoke_handler(tauri::generate_handler![
            commands::list_dir,
            commands::create_dir,
            commands::create_file,
            commands::rename,
            commands::start_op,
            commands::answer_conflict,
            commands::cancel_op,
            commands::trash_list,
            commands::trash_restore,
            commands::trash_purge,
            commands::undo,
            commands::redo,
            commands::undo_state,
            commands::watch_dir,
            commands::unwatch_dir,
            commands::properties,
            commands::user_dirs,
            commands::same_filesystem,
            commands::text_open,
            commands::text_save,
            commands::text_check,
            commands::same_file,
            commands::pdf_open,
            commands::pdf_close,
            commands::pdf_page_info,
            commands::pdf_text,
            commands::pdf_page_fonts,
            commands::pdf_search,
            commands::pdf_links,
            commands::pdf_annotations,
            commands::pdf_apply,
            commands::pdf_undo,
            commands::pdf_redo,
            commands::pdf_save,
            commands::pdf_compact,
            commands::pdf_set_system_fonts,
            commands::pdf_set_cmyk_profile,
            commands::pdf_cancel_job,
            commands::pdf_job_progress,
            commands::pdf_render_size,
            commands::pdf_render,
            commands::pdf_merge,
            commands::pdf_extract,
            commands::pdf_compact_file,
            commands::pdf_split,
            commands::thumb_request,
            commands::thumb_cancel,
            commands::theme_get,
            commands::theme_set_prefs,
            commands::apps_for,
            commands::app_default,
            commands::all_apps,
            commands::launch_app,
            commands::open_default,
            commands::open_url,
            commands::set_default_app,
            commands::open_terminal,
            commands::service_actions,
            commands::run_service_action,
            commands::mime_of,
            commands::entry_of,
            commands::volumes_list,
            commands::volumes_problems_take,
            commands::volume_mount,
            commands::volume_unmount,
            commands::volume_eject,
            commands::search,
            commands::documents,
            commands::markdown_render,
            commands::syntax_check,
            commands::code_language,
            commands::code_open,
            commands::code_edit,
            commands::code_highlight,
            commands::code_check,
            commands::code_close,
            commands::pdf_new,
            commands::epub_open,
            commands::epub_create,
            commands::epub_close,
            commands::epub_blocks,
            commands::epub_image,
            commands::epub_edit,
            commands::epub_undo,
            commands::epub_redo,
            commands::epub_find,
            commands::epub_replace,
            commands::epub_save,
            commands::epub_cancel,
            commands::slides_open,
            commands::slides_close,
            commands::slides_slide,
            commands::slides_render,
            commands::slides_thumbnail,
            commands::slides_text,
            commands::slides_search,
            commands::slides_edit,
            commands::slides_undo,
            commands::slides_redo,
            commands::slides_compose,
            commands::slides_commit,
            commands::slides_paragraphs,
            commands::slides_caret,
            commands::slides_hit,
            commands::slides_hit_layer,
            commands::slides_selection,
            commands::slides_move_caret,
            commands::slides_selection_style,
            commands::slides_objects,
            commands::slides_object_details,
            commands::slides_chart_data,
            commands::slides_comments,
            commands::slides_design,
            commands::slides_header_footer,
            commands::slides_diagram,
            commands::slides_diagram_gallery,
            commands::slides_copy_style,
            commands::slides_find,
            commands::slides_cancel,
            commands::slides_set_system_fonts,
            commands::slides_set_limits,
            commands::slides_try_gpu_again,
            commands::slides_show,
            commands::slides_macros,
            commands::slides_run_macro,
            commands::slides_answer_macro,
            commands::slides_stop_macro,
            commands::slides_frame,
            commands::slides_transition,
            commands::slides_still,
            commands::slides_morph_picture,
            commands::slides_media,
            commands::slides_media_bytes,
            commands::slides_caption,
            commands::slides_animations,
            commands::slides_insert_media,
            commands::slides_set_poster,
            commands::slides_add_caption,
            commands::slides_layouts,
            commands::slides_themes,
            commands::slides_new,
            commands::slides_save,
            commands::slides_set_password,
            commands::slides_export_pdf,
            commands::slides_export_picture,
            commands::slides_embedded_file,
            commands::slides_save_embedded,
            commands::slides_apply_theme_file,
            commands::slides_copy,
            commands::slides_guides,
            commands::slides_insert_picture,
            commands::slides_picture_fill,
            commands::slides_picture_bullet,
            commands::slides_insert_model,
            commands::slides_model_info,
            commands::slides_model_picture,
            commands::slides_diagram_picture,
            commands::slides_spelling,
            commands::spell_languages,
            commands::spell_check,
            commands::spell_suggest,
            commands::spell_set_words,
        ])
        .register_uri_scheme_protocol(PREVIEW_SCHEME, |_ctx, request| preview_response(&request))
        .setup(move |app, _api| {
            app.manage(Kernkraft::new(app.clone(), config));
            Ok(())
        })
        .on_event(|app, event| {
            let Some(kk) = app.try_state::<Kernkraft<R>>() else {
                return;
            };
            match event {
                // A worker blocked on a conflict prompt would otherwise wait
                // for an answer no window can give. The exit then waits,
                // bounded, for the cancelled workers to remove their partial
                // output.
                RunEvent::Exit => {
                    kk.shutdown(None);
                    kk.wait_for_workers(ops::EXIT_WAIT);
                }
                RunEvent::WindowEvent {
                    label,
                    event: WindowEvent::Destroyed,
                    ..
                } => kk.shutdown(Some(label)),
                _ => {}
            }
        })
        .build()
}
