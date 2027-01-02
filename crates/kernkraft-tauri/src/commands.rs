// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The Tauri commands. Each is `async` and runs the [`Kernkraft`] method of
//! the same name on Tauri's blocking pool, so no file system call blocks
//! the IPC thread. Commands that start work in the background or watch a
//! folder pass the calling window's label, so closing the window cancels
//! that work.
//!
//! JavaScript passes arguments in camelCase (`newName`, `applyToAll`), as
//! Tauri maps them to these snake_case parameters.
//!
//! Every failure a command itself reports is a [`WireError`]. Some calls
//! are rejected by Tauri before any plugin code runs, and those reject
//! with a plain string instead: a missing argument key, an argument of the
//! wrong type other than a path (a path of any shape is accepted and, if
//! malformed, reported as a `BadPath` WireError), a call the ACL denies,
//! and an unknown command. Kern Desktop's `invoke` wrapper turns those
//! strings into `{ kind: "Ipc", message }`.

use kernkraft_pdf_engine::edit::Op;
use kernkraft_pdf_engine::Fields;
use kernkraft_theme::{Follow, UserChoice};
use kernkraft_volumes::{Device, DiskId};
use tauri::ipc::Channel;
use tauri::{AppHandle, Runtime, Window};

use crate::apps_cmds::{WireAppDefault, WireAppList, WireMime, WireOpened, WireServiceActions};
use crate::code_cmds::{
    WireChecked, WireCodeChange, WireCodeDocument, WireCodeLanguage, WireHighlights,
};
use crate::error::WireError;
use crate::fs_cmds::{WireEntry, WireSame, WireUndoOutcome, WireUndoState, WireUserDirs};
use crate::markdown_cmds::{WireDiagnostic, WireRendered};
use crate::ops::{OpId, WireReport};
use crate::pdf_cmds::WirePdfSource;
use crate::spell_cmds::{WireLanguages, WireMisspelling};
use crate::state::{blocking, Kernkraft, KernkraftExt};
use crate::text_cmds::{WireExpect, WireStamp, WireText};
use crate::theme_cmds::WireTheme;
use crate::trash_cmds::{WireTrashListing, WireTrashedItem};
use crate::volumes_cmds::WireVolumes;
use crate::wire::WirePath;

fn origin<R: Runtime>(window: &Window<R>) -> Option<String> {
    Some(window.label().to_owned())
}

/// Runs `open`, which opens a document that belongs to `window`, and closes
/// the document again if the window closed meanwhile: its close then found
/// nothing to end. Tauri drops a closed window's webviews before it tells
/// the plugin of the close, so either that close ends the document or the
/// webviews are gone here.
async fn opening<R: Runtime, T: Send + 'static>(
    kk: Kernkraft<R>,
    window: Window<R>,
    open: impl FnOnce(&Kernkraft<R>) -> Result<T, WireError> + Send + 'static,
) -> Result<T, WireError> {
    blocking(move || {
        let opened = open(&kk);
        if window.webviews().is_empty() {
            kk.close_documents(Some(window.label()));
        }
        opened
    })
    .await
}

#[tauri::command]
pub(crate) async fn entry_of<R: Runtime>(
    app: AppHandle<R>,
    path: WirePath,
) -> Result<WireEntry, WireError> {
    let kk: Kernkraft<R> = app.kernkraft();
    blocking(move || kk.entry_of(path)).await
}

#[tauri::command]
pub(crate) async fn list_dir<R: Runtime>(
    app: AppHandle<R>,
    path: WirePath,
    hidden: bool,
) -> Result<Vec<WireEntry>, WireError> {
    let kk: Kernkraft<R> = app.kernkraft();
    blocking(move || kk.list_dir(path, hidden)).await
}

#[tauri::command]
pub(crate) async fn create_dir<R: Runtime>(
    app: AppHandle<R>,
    parent: WirePath,
    name: String,
) -> Result<WirePath, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.create_dir(parent, name)).await
}

#[tauri::command]
pub(crate) async fn create_file<R: Runtime>(
    app: AppHandle<R>,
    parent: WirePath,
    name: String,
) -> Result<WirePath, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.create_file(parent, name)).await
}

#[tauri::command]
pub(crate) async fn rename<R: Runtime>(
    app: AppHandle<R>,
    path: WirePath,
    new_name: String,
) -> Result<WirePath, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.rename(path, new_name)).await
}

#[tauri::command]
pub(crate) async fn start_op<R: Runtime>(
    window: Window<R>,
    kind: String,
    sources: Vec<WirePath>,
    dest: Option<WirePath>,
) -> Result<OpId, WireError> {
    let kk = window.kernkraft();
    let origin = origin(&window);
    blocking(move || kk.start_op(&kind, sources, dest, origin)).await
}

#[tauri::command]
pub(crate) async fn answer_conflict<R: Runtime>(
    app: AppHandle<R>,
    op: OpId,
    conflict: u64,
    choice: String,
    apply_to_all: bool,
) -> Result<(), WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.answer_conflict(op, conflict, &choice, apply_to_all)).await
}

#[tauri::command]
pub(crate) async fn cancel_op<R: Runtime>(app: AppHandle<R>, op: OpId) -> Result<(), WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.cancel_op(op)).await
}

#[tauri::command]
pub(crate) async fn trash_list<R: Runtime>(
    app: AppHandle<R>,
) -> Result<WireTrashListing, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.trash_list()).await
}

#[tauri::command]
pub(crate) async fn trash_restore<R: Runtime>(
    app: AppHandle<R>,
    items: Vec<WireTrashedItem>,
) -> Result<WireReport, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.trash_restore(items)).await
}

#[tauri::command]
pub(crate) async fn trash_purge<R: Runtime>(
    app: AppHandle<R>,
    items: Vec<WireTrashedItem>,
) -> Result<WireReport, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.trash_purge(items)).await
}

#[tauri::command]
pub(crate) async fn undo<R: Runtime>(app: AppHandle<R>) -> Result<WireUndoOutcome, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.undo()).await
}

#[tauri::command]
pub(crate) async fn redo<R: Runtime>(app: AppHandle<R>) -> Result<WireUndoOutcome, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.redo()).await
}

#[tauri::command]
pub(crate) async fn undo_state<R: Runtime>(app: AppHandle<R>) -> Result<WireUndoState, WireError> {
    let kk = app.kernkraft();
    blocking(move || Ok(kk.undo_state())).await
}

#[tauri::command]
pub(crate) async fn watch_dir<R: Runtime>(
    window: Window<R>,
    key: String,
    path: WirePath,
) -> Result<(), WireError> {
    let kk = window.kernkraft();
    let origin = origin(&window);
    blocking(move || kk.watch_dir(key, path, origin)).await
}

#[tauri::command]
pub(crate) async fn unwatch_dir<R: Runtime>(
    app: AppHandle<R>,
    key: String,
) -> Result<(), WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.unwatch_dir(&key)).await
}

#[tauri::command]
pub(crate) async fn properties<R: Runtime>(
    window: Window<R>,
    paths: Vec<WirePath>,
) -> Result<OpId, WireError> {
    let kk = window.kernkraft();
    let origin = origin(&window);
    blocking(move || kk.properties(paths, origin)).await
}

#[tauri::command]
pub(crate) async fn user_dirs<R: Runtime>(app: AppHandle<R>) -> Result<WireUserDirs, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.user_dirs()).await
}

#[tauri::command]
pub(crate) async fn same_filesystem<R: Runtime>(
    app: AppHandle<R>,
    sources: Vec<WirePath>,
    dest: WirePath,
) -> Result<Vec<WireSame>, WireError> {
    let kk = app.kernkraft();
    blocking(move || Ok(kk.same_filesystem(sources, dest))).await
}

#[tauri::command]
pub(crate) async fn text_open<R: Runtime>(
    app: AppHandle<R>,
    path: WirePath,
) -> Result<WireText, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.text_open(path)).await
}

#[tauri::command]
pub(crate) async fn text_save<R: Runtime>(
    app: AppHandle<R>,
    path: WirePath,
    text: String,
    ending: String,
    bom: bool,
    expect: WireExpect,
) -> Result<WireStamp, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.text_save(path, text, ending, bom, expect)).await
}

#[tauri::command]
pub(crate) async fn text_check<R: Runtime>(
    app: AppHandle<R>,
    path: WirePath,
    stamp: WireStamp,
) -> Result<String, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.text_check(path, stamp)).await
}

#[tauri::command]
pub(crate) async fn same_file<R: Runtime>(
    app: AppHandle<R>,
    path: WirePath,
    stamp: WireStamp,
) -> Result<bool, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.same_file(path, stamp)).await
}

#[tauri::command]
pub(crate) async fn thumb_request<R: Runtime>(
    window: Window<R>,
    key: String,
    paths: Vec<WirePath>,
    size: String,
) -> Result<(), WireError> {
    let kk = window.kernkraft();
    let origin = origin(&window);
    blocking(move || kk.thumb_request(key, paths, size, origin)).await
}

#[tauri::command]
pub(crate) async fn thumb_cancel<R: Runtime>(
    app: AppHandle<R>,
    key: String,
) -> Result<(), WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.thumb_cancel(key)).await
}

#[tauri::command]
pub(crate) async fn theme_get<R: Runtime>(
    app: AppHandle<R>,
    follow: Follow,
    user: UserChoice,
) -> Result<WireTheme, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.theme_get(follow, user)).await
}

#[tauri::command]
pub(crate) async fn theme_set_prefs<R: Runtime>(
    app: AppHandle<R>,
    follow: Follow,
    user: UserChoice,
) -> Result<WireTheme, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.theme_set_prefs(follow, user)).await
}

#[tauri::command]
pub(crate) async fn apps_for<R: Runtime>(
    app: AppHandle<R>,
    path: WirePath,
) -> Result<WireAppList, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.apps_for(path)).await
}

#[tauri::command]
pub(crate) async fn app_default<R: Runtime>(
    app: AppHandle<R>,
    path: WirePath,
) -> Result<WireAppDefault, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.app_default(path)).await
}

#[tauri::command]
pub(crate) async fn all_apps<R: Runtime>(app: AppHandle<R>) -> Result<WireAppList, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.all_apps()).await
}

#[tauri::command]
pub(crate) async fn launch_app<R: Runtime>(
    app: AppHandle<R>,
    id: String,
    paths: Vec<WirePath>,
    terminal: Option<String>,
) -> Result<(), WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.launch_app(id, paths, terminal)).await
}

#[tauri::command]
pub(crate) async fn open_default<R: Runtime>(
    app: AppHandle<R>,
    paths: Vec<WirePath>,
    terminal: Option<String>,
) -> Result<Vec<WireOpened>, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.open_default(paths, terminal)).await
}

#[tauri::command]
pub(crate) async fn service_actions<R: Runtime>(
    app: AppHandle<R>,
    paths: Vec<WirePath>,
) -> Result<WireServiceActions, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.service_actions(paths)).await
}

#[tauri::command]
pub(crate) async fn run_service_action<R: Runtime>(
    app: AppHandle<R>,
    id: String,
    paths: Vec<WirePath>,
    terminal: Option<String>,
) -> Result<(), WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.run_service_action(id, paths, terminal)).await
}

#[tauri::command]
pub(crate) async fn open_url<R: Runtime>(
    app: AppHandle<R>,
    url: String,
    terminal: Option<String>,
) -> Result<(), WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.open_url(url, terminal)).await
}

#[tauri::command]
pub(crate) async fn set_default_app<R: Runtime>(
    app: AppHandle<R>,
    id: String,
    mime: String,
) -> Result<(), WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.set_default_app(id, mime)).await
}

#[tauri::command]
pub(crate) async fn open_terminal<R: Runtime>(
    app: AppHandle<R>,
    dir: WirePath,
    setting: Option<String>,
) -> Result<(), WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.open_terminal(dir, setting)).await
}

#[tauri::command]
pub(crate) async fn mime_of<R: Runtime>(
    app: AppHandle<R>,
    path: WirePath,
) -> Result<WireMime, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.mime_of(path)).await
}

#[tauri::command]
pub(crate) async fn volumes_list<R: Runtime>(app: AppHandle<R>) -> Result<WireVolumes, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.volumes_list()).await
}

#[tauri::command]
pub(crate) async fn volumes_problems_take<R: Runtime>(
    app: AppHandle<R>,
) -> Result<Vec<WireError>, WireError> {
    let kk = app.kernkraft();
    blocking(move || Ok(kk.volumes_problems_take())).await
}

#[tauri::command]
pub(crate) async fn volume_mount<R: Runtime>(
    app: AppHandle<R>,
    device: Device,
) -> Result<WirePath, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.volume_mount(device)).await
}

#[tauri::command]
pub(crate) async fn volume_unmount<R: Runtime>(
    app: AppHandle<R>,
    mount_point: WirePath,
    disk: DiskId,
) -> Result<(), WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.volume_unmount(mount_point, disk)).await
}

#[tauri::command]
pub(crate) async fn volume_eject<R: Runtime>(
    app: AppHandle<R>,
    mount_point: WirePath,
    disk: DiskId,
) -> Result<(), WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.volume_eject(mount_point, disk)).await
}

#[tauri::command]
pub(crate) async fn search<R: Runtime>(
    window: Window<R>,
    key: String,
    roots: Vec<WirePath>,
    query: String,
    hidden: bool,
) -> Result<OpId, WireError> {
    let kk = window.kernkraft();
    let origin = origin(&window);
    blocking(move || kk.search(key, roots, query, hidden, origin)).await
}

#[tauri::command]
pub(crate) async fn documents<R: Runtime>(
    window: Window<R>,
    key: String,
    roots: Vec<WirePath>,
    hidden: Option<bool>,
) -> Result<OpId, WireError> {
    let kk = window.kernkraft();
    let origin = origin(&window);
    // An absent `hidden` is false: no dotfiles.
    blocking(move || kk.documents(key, roots, hidden.unwrap_or(false), origin)).await
}

/// Opens a PDF into a session that belongs to the calling window; see
/// [`Kernkraft::pdf_open`].
#[tauri::command]
pub(crate) async fn pdf_open<R: Runtime>(
    app: AppHandle<R>,
    window: Window<R>,
    path: WirePath,
    password: Option<String>,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    let origin = origin(&window);
    opening(kk, window, move |kk| {
        kk.pdf_open(WirePdfSource { path, password }, origin)
    })
    .await
}

#[tauri::command]
pub(crate) async fn pdf_close<R: Runtime>(
    app: AppHandle<R>,
    handle: i64,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.pdf_close(handle)).await
}

#[tauri::command]
pub(crate) async fn pdf_page_info<R: Runtime>(
    app: AppHandle<R>,
    handle: i64,
    page: u32,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.pdf_page_info(handle, page)).await
}

#[tauri::command]
pub(crate) async fn pdf_text<R: Runtime>(
    app: AppHandle<R>,
    handle: i64,
    page: u32,
    job: Option<u64>,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.pdf_text(handle, page, job)).await
}

#[tauri::command]
pub(crate) async fn pdf_page_fonts<R: Runtime>(
    app: AppHandle<R>,
    handle: i64,
    page: u32,
    near: Option<(f64, f64)>,
    job: Option<u64>,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.pdf_page_fonts(handle, page, near, job)).await
}

#[tauri::command]
pub(crate) async fn pdf_search<R: Runtime>(
    app: AppHandle<R>,
    handle: i64,
    page: u32,
    query: String,
    case_sensitive: Option<bool>,
    whole_word: Option<bool>,
    job: Option<u64>,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || {
        kk.pdf_search(
            handle,
            page,
            query,
            case_sensitive.unwrap_or(false),
            whole_word.unwrap_or(false),
            job,
        )
    })
    .await
}

#[tauri::command]
pub(crate) async fn pdf_links<R: Runtime>(
    app: AppHandle<R>,
    handle: i64,
    page: u32,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.pdf_links(handle, page)).await
}

#[tauri::command]
pub(crate) async fn pdf_annotations<R: Runtime>(
    app: AppHandle<R>,
    handle: i64,
    page: u32,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.pdf_annotations(handle, page)).await
}

#[tauri::command]
pub(crate) async fn pdf_apply<R: Runtime>(
    app: AppHandle<R>,
    handle: i64,
    op: Op,
    job: Option<u64>,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.pdf_apply(handle, op, job)).await
}

#[tauri::command]
pub(crate) async fn pdf_undo<R: Runtime>(
    app: AppHandle<R>,
    handle: i64,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.pdf_undo(handle)).await
}

#[tauri::command]
pub(crate) async fn pdf_redo<R: Runtime>(
    app: AppHandle<R>,
    handle: i64,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.pdf_redo(handle)).await
}

#[tauri::command]
pub(crate) async fn pdf_save<R: Runtime>(
    app: AppHandle<R>,
    handle: i64,
    path: WirePath,
    expect: WireExpect,
    modified: String,
    job: Option<u64>,
) -> Result<WireStamp, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.pdf_save(handle, path, expect, modified, job)).await
}

#[tauri::command]
pub(crate) async fn pdf_compact<R: Runtime>(
    app: AppHandle<R>,
    handle: i64,
    out: WirePath,
    job: Option<u64>,
) -> Result<WirePath, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.pdf_compact(handle, out, job)).await
}

#[tauri::command]
pub(crate) async fn pdf_set_system_fonts<R: Runtime>(
    app: AppHandle<R>,
    job: Option<u64>,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.pdf_set_system_fonts(job)).await
}

#[tauri::command]
pub(crate) async fn pdf_cancel_job<R: Runtime>(
    app: AppHandle<R>,
    job: u64,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.pdf_cancel_job(job)).await
}

#[tauri::command]
pub(crate) async fn pdf_job_progress<R: Runtime>(
    app: AppHandle<R>,
    job: u64,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.pdf_job_progress(job)).await
}

#[tauri::command]
pub(crate) async fn pdf_set_cmyk_profile<R: Runtime>(
    app: AppHandle<R>,
    path: Option<WirePath>,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    let path = path.map(std::path::PathBuf::try_from).transpose()?;
    blocking(move || kk.pdf_set_cmyk_profile(path)).await
}

#[tauri::command]
pub(crate) async fn pdf_render_size<R: Runtime>(
    app: AppHandle<R>,
    handle: i64,
    page: u32,
    region: Option<[f64; 4]>,
    width_px: u32,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.pdf_render_size(handle, page, region, width_px)).await
}

/// The frame of the answer and the picture, as raw bytes, not JSON: see
/// [`Kernkraft::pdf_render`].
#[tauri::command]
pub(crate) async fn pdf_render<R: Runtime>(
    app: AppHandle<R>,
    handle: i64,
    page: u32,
    region: Option<[f64; 4]>,
    width_px: u32,
    job: Option<u64>,
) -> Result<tauri::ipc::Response, WireError> {
    let kk = app.kernkraft();
    let picture = blocking(move || kk.pdf_render(handle, page, region, width_px, job)).await?;
    Ok(tauri::ipc::Response::new(picture))
}

#[tauri::command]
pub(crate) async fn pdf_merge<R: Runtime>(
    app: AppHandle<R>,
    window: Window<R>,
    sources: Vec<WirePdfSource>,
    out: WirePath,
    job: Option<u64>,
) -> Result<WirePath, WireError> {
    let kk = app.kernkraft();
    let origin = origin(&window);
    blocking(move || kk.pdf_merge(sources, out, job, origin)).await
}

#[tauri::command]
pub(crate) async fn pdf_extract<R: Runtime>(
    app: AppHandle<R>,
    window: Window<R>,
    source: WirePdfSource,
    pages: Vec<u32>,
    out: WirePath,
    job: Option<u64>,
) -> Result<WirePath, WireError> {
    let kk = app.kernkraft();
    let origin = origin(&window);
    blocking(move || kk.pdf_extract(source, pages, out, job, origin)).await
}

#[tauri::command]
pub(crate) async fn pdf_compact_file<R: Runtime>(
    app: AppHandle<R>,
    window: Window<R>,
    source: WirePdfSource,
    out: WirePath,
    job: Option<u64>,
) -> Result<WirePath, WireError> {
    let kk = app.kernkraft();
    let origin = origin(&window);
    blocking(move || kk.pdf_compact_file(source, out, job, origin)).await
}

#[tauri::command]
pub(crate) async fn pdf_split<R: Runtime>(
    app: AppHandle<R>,
    window: Window<R>,
    source: WirePdfSource,
    ranges: String,
    out_dir: WirePath,
    job: Option<u64>,
) -> Result<Vec<WirePath>, WireError> {
    let kk = app.kernkraft();
    let origin = origin(&window);
    blocking(move || kk.pdf_split(source, ranges, out_dir, job, origin)).await
}

#[tauri::command]
pub(crate) async fn markdown_render<R: Runtime>(
    app: AppHandle<R>,
    path: WirePath,
    source: String,
) -> Result<WireRendered, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.markdown_render(path, source)).await
}

#[tauri::command]
pub(crate) async fn syntax_check<R: Runtime>(
    app: AppHandle<R>,
    format: String,
    text: String,
) -> Result<Vec<WireDiagnostic>, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.syntax_check(format, text)).await
}

#[tauri::command]
pub(crate) async fn code_language<R: Runtime>(
    app: AppHandle<R>,
    path: String,
    mime: Option<String>,
) -> Result<Option<WireCodeLanguage>, WireError> {
    let kk = app.kernkraft();
    blocking(move || Ok(kk.code_language(path, mime))).await
}

/// The document belongs to the window that opens it; see
/// [`Kernkraft::code_open`].
#[tauri::command]
pub(crate) async fn code_open<R: Runtime>(
    app: AppHandle<R>,
    window: Window<R>,
    language: String,
    text: String,
) -> Result<WireCodeDocument, WireError> {
    let kk = app.kernkraft();
    let origin = origin(&window);
    opening(kk, window, move |kk| kk.code_open(language, text, origin)).await
}

#[tauri::command]
pub(crate) async fn code_edit<R: Runtime>(
    app: AppHandle<R>,
    handle: i64,
    revision: u64,
    changes: Vec<WireCodeChange>,
) -> Result<u64, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.code_edit(handle, revision, changes)).await
}

#[tauri::command]
pub(crate) async fn code_highlight<R: Runtime>(
    app: AppHandle<R>,
    handle: i64,
    revision: u64,
    from: u32,
    to: u32,
) -> Result<WireHighlights, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.code_highlight(handle, revision, from, to)).await
}

#[tauri::command]
pub(crate) async fn code_check<R: Runtime>(
    app: AppHandle<R>,
    handle: i64,
    revision: u64,
) -> Result<WireChecked, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.code_check(handle, revision)).await
}

#[tauri::command]
pub(crate) async fn code_close<R: Runtime>(
    app: AppHandle<R>,
    handle: i64,
) -> Result<(), WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.code_close(handle)).await
}

#[tauri::command]
pub(crate) async fn slides_open<R: Runtime>(
    app: AppHandle<R>,
    window: Window<R>,
    path: WirePath,
    job: Option<u64>,
    date_format: Option<String>,
    password: Option<String>,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    let origin = origin(&window);
    opening(kk, window, move |kk| {
        kk.slides_open(path, job, date_format, password, origin)
    })
    .await
}

#[tauri::command]
pub(crate) async fn slides_close<R: Runtime>(
    app: AppHandle<R>,
    handle: i64,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_close(handle)).await
}

#[tauri::command]
pub(crate) async fn slides_slide<R: Runtime>(
    app: AppHandle<R>,
    handle: i64,
    slide: u32,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_slide(handle, slide)).await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn slides_render<R: Runtime>(
    app: AppHandle<R>,
    handle: i64,
    slide: u32,
    layer: u64,
    revision: u64,
    scale: f64,
    area: Option<[f64; 4]>,
    part: Option<kernkraft_slides_engine::PartRequest>,
    emphasis: Option<kernkraft_slides_engine::EmphasisRequest>,
    job: Option<u64>,
) -> Result<tauri::ipc::Response, WireError> {
    let kk = app.kernkraft();
    let picture = blocking(move || {
        kk.slides_render(
            handle, slide, layer, revision, scale, area, part, emphasis, job,
        )
    })
    .await?;
    Ok(tauri::ipc::Response::new(picture))
}

#[tauri::command]
pub(crate) async fn slides_thumbnail<R: Runtime>(
    app: AppHandle<R>,
    handle: i64,
    slide: u32,
    width: u32,
    job: Option<u64>,
) -> Result<tauri::ipc::Response, WireError> {
    let kk = app.kernkraft();
    let picture = blocking(move || kk.slides_thumbnail(handle, slide, width, job)).await?;
    Ok(tauri::ipc::Response::new(picture))
}

#[tauri::command]
pub(crate) async fn slides_text<R: Runtime>(
    app: AppHandle<R>,
    handle: i64,
    slide: u32,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_text(handle, slide)).await
}

#[tauri::command]
pub(crate) async fn slides_search<R: Runtime>(
    app: AppHandle<R>,
    handle: i64,
    query: String,
    match_case: bool,
    job: Option<u64>,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_search(handle, query, match_case, job)).await
}

#[tauri::command]
pub(crate) async fn slides_edit<R: Runtime>(
    app: AppHandle<R>,
    request: kernkraft_slides_engine::EditRequest,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_edit(request)).await
}

#[tauri::command]
pub(crate) async fn slides_undo<R: Runtime>(
    app: AppHandle<R>,
    request: kernkraft_slides_engine::HandleRequest,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_undo(request)).await
}

#[tauri::command]
pub(crate) async fn slides_redo<R: Runtime>(
    app: AppHandle<R>,
    request: kernkraft_slides_engine::HandleRequest,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_redo(request)).await
}

#[tauri::command]
pub(crate) async fn slides_compose<R: Runtime>(
    app: AppHandle<R>,
    request: kernkraft_slides_engine::ComposeRequest,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_compose(request)).await
}

#[tauri::command]
pub(crate) async fn slides_commit<R: Runtime>(
    app: AppHandle<R>,
    request: kernkraft_slides_engine::HandleRequest,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_commit(request)).await
}

#[tauri::command]
pub(crate) async fn slides_paragraphs<R: Runtime>(
    app: AppHandle<R>,
    request: kernkraft_slides_engine::TargetRequest,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_paragraphs(request)).await
}

#[tauri::command]
pub(crate) async fn slides_caret<R: Runtime>(
    app: AppHandle<R>,
    request: kernkraft_slides_engine::CaretRequest,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_caret(request)).await
}

#[tauri::command]
pub(crate) async fn slides_hit<R: Runtime>(
    app: AppHandle<R>,
    request: kernkraft_slides_engine::HitRequest,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_hit(request)).await
}

#[tauri::command]
pub(crate) async fn slides_hit_layer<R: Runtime>(
    app: AppHandle<R>,
    request: kernkraft_slides_engine::HitLayerRequest,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_hit_layer(request)).await
}

#[tauri::command]
pub(crate) async fn slides_selection<R: Runtime>(
    app: AppHandle<R>,
    request: kernkraft_slides_engine::RangeRequest,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_selection(request)).await
}

#[tauri::command]
pub(crate) async fn slides_move_caret<R: Runtime>(
    app: AppHandle<R>,
    request: kernkraft_slides_engine::MoveRequest,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_move_caret(request)).await
}

#[tauri::command]
pub(crate) async fn slides_selection_style<R: Runtime>(
    app: AppHandle<R>,
    request: kernkraft_slides_engine::RangeRequest,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_selection_style(request)).await
}

#[tauri::command]
pub(crate) async fn slides_objects<R: Runtime>(
    app: AppHandle<R>,
    request: kernkraft_slides_engine::SlideRequest,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_objects(request)).await
}

#[tauri::command]
pub(crate) async fn slides_object_details<R: Runtime>(
    app: AppHandle<R>,
    request: kernkraft_slides_engine::ObjectRequest,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_object_details(request)).await
}

#[tauri::command]
pub(crate) async fn slides_chart_data<R: Runtime>(
    app: AppHandle<R>,
    request: kernkraft_slides_engine::ObjectRequest,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_chart_data(request)).await
}

#[tauri::command]
pub(crate) async fn slides_comments<R: Runtime>(
    app: AppHandle<R>,
    request: kernkraft_slides_engine::SlideRequest,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_comments(request)).await
}

#[tauri::command]
pub(crate) async fn slides_design<R: Runtime>(
    app: AppHandle<R>,
    request: kernkraft_slides_engine::HandleRequest,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_design(request)).await
}

#[tauri::command]
pub(crate) async fn slides_header_footer<R: Runtime>(
    app: AppHandle<R>,
    request: kernkraft_slides_engine::SlideRequest,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_header_footer(request)).await
}

#[tauri::command]
pub(crate) async fn slides_diagram<R: Runtime>(
    app: AppHandle<R>,
    request: kernkraft_slides_engine::ObjectRequest,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_diagram(request)).await
}

#[tauri::command]
pub(crate) async fn slides_diagram_gallery<R: Runtime>(
    app: AppHandle<R>,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_diagram_gallery()).await
}

#[tauri::command]
pub(crate) async fn slides_copy_style<R: Runtime>(
    app: AppHandle<R>,
    request: kernkraft_slides_engine::RangeRequest,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_copy_style(request)).await
}

#[tauri::command]
pub(crate) async fn slides_find<R: Runtime>(
    app: AppHandle<R>,
    request: kernkraft_slides_engine::FindRequest,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_find(request)).await
}

#[tauri::command]
pub(crate) async fn slides_macros<R: Runtime>(
    app: AppHandle<R>,
    request: kernkraft_slides_engine::HandleRequest,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_macros(request)).await
}

#[tauri::command]
pub(crate) async fn slides_run_macro<R: Runtime>(
    app: AppHandle<R>,
    request: kernkraft_slides_engine::RunMacroRequest,
    events: Channel<serde_json::Value>,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_run_macro(request, |event| events.send(event).is_ok())).await
}

#[tauri::command]
pub(crate) async fn slides_answer_macro<R: Runtime>(
    app: AppHandle<R>,
    handle: i64,
    answer: serde_json::Value,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_answer_macro(handle, answer)).await
}

#[tauri::command]
pub(crate) async fn slides_stop_macro<R: Runtime>(
    app: AppHandle<R>,
    request: kernkraft_slides_engine::HandleRequest,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_stop_macro(request)).await
}

#[tauri::command]
pub(crate) async fn slides_show<R: Runtime>(
    app: AppHandle<R>,
    request: kernkraft_slides_engine::ShowRequest,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_show(request)).await
}

#[tauri::command]
pub(crate) async fn slides_frame<R: Runtime>(
    app: AppHandle<R>,
    request: kernkraft_slides_engine::FrameRequest,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_frame(request)).await
}

#[tauri::command]
pub(crate) async fn slides_transition<R: Runtime>(
    app: AppHandle<R>,
    request: kernkraft_slides_engine::TransitionRequest,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_transition(request)).await
}

#[tauri::command]
pub(crate) async fn slides_still<R: Runtime>(
    app: AppHandle<R>,
    request: kernkraft_slides_engine::StillRequest,
) -> Result<tauri::ipc::Response, WireError> {
    let kk = app.kernkraft();
    let picture = blocking(move || kk.slides_still(request)).await?;
    Ok(tauri::ipc::Response::new(picture))
}

#[tauri::command]
pub(crate) async fn slides_morph_picture<R: Runtime>(
    app: AppHandle<R>,
    request: kernkraft_slides_engine::MorphPictureRequest,
) -> Result<tauri::ipc::Response, WireError> {
    let kk = app.kernkraft();
    let picture = blocking(move || kk.slides_morph_picture(request)).await?;
    Ok(tauri::ipc::Response::new(picture))
}

#[tauri::command]
pub(crate) async fn slides_media<R: Runtime>(
    app: AppHandle<R>,
    handle: i64,
    slide: u32,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_media(handle, slide)).await
}

#[tauri::command]
pub(crate) async fn slides_media_bytes<R: Runtime>(
    app: AppHandle<R>,
    request: kernkraft_slides_engine::MediaBytesRequest,
) -> Result<tauri::ipc::Response, WireError> {
    let kk = app.kernkraft();
    let bytes = blocking(move || kk.slides_media_bytes(request)).await?;
    Ok(tauri::ipc::Response::new(bytes))
}

#[tauri::command]
pub(crate) async fn slides_caption<R: Runtime>(
    app: AppHandle<R>,
    request: kernkraft_slides_engine::CaptionRequest,
) -> Result<tauri::ipc::Response, WireError> {
    let kk = app.kernkraft();
    let bytes = blocking(move || kk.slides_caption(request)).await?;
    Ok(tauri::ipc::Response::new(bytes))
}

#[tauri::command]
pub(crate) async fn slides_animations<R: Runtime>(
    app: AppHandle<R>,
    handle: i64,
    slide: u32,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_animations(handle, slide)).await
}

#[tauri::command]
pub(crate) async fn slides_insert_media<R: Runtime>(
    app: AppHandle<R>,
    handle: i64,
    slide: u32,
    path: WirePath,
    poster: Option<WirePath>,
    at: [f64; 4],
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_insert_media(handle, slide, path, poster, at)).await
}

#[tauri::command]
pub(crate) async fn slides_set_poster<R: Runtime>(
    app: AppHandle<R>,
    handle: i64,
    slide: u32,
    shape: u32,
    path: WirePath,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_set_poster(handle, slide, shape, path)).await
}

#[tauri::command]
pub(crate) async fn slides_add_caption<R: Runtime>(
    app: AppHandle<R>,
    handle: i64,
    slide: u32,
    shape: u32,
    path: WirePath,
    label: Option<String>,
    language: Option<String>,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_add_caption(handle, slide, shape, path, label, language)).await
}

#[tauri::command]
pub(crate) async fn slides_layouts<R: Runtime>(
    app: AppHandle<R>,
    request: kernkraft_slides_engine::HandleRequest,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_layouts(request)).await
}

#[tauri::command]
pub(crate) async fn slides_copy<R: Runtime>(
    app: AppHandle<R>,
    request: kernkraft_slides_engine::CopyRequest,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_copy(request)).await
}

#[tauri::command]
pub(crate) async fn slides_guides<R: Runtime>(
    app: AppHandle<R>,
    request: kernkraft_slides_engine::GuidesRequest,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_guides(request)).await
}

#[tauri::command]
pub(crate) async fn slides_themes<R: Runtime>(app: AppHandle<R>) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_themes()).await
}

#[tauri::command]
pub(crate) async fn slides_new<R: Runtime>(
    app: AppHandle<R>,
    path: WirePath,
    theme: String,
    width: f64,
    height: f64,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_new(path, theme, width, height)).await
}

#[tauri::command]
pub(crate) async fn slides_save<R: Runtime>(
    app: AppHandle<R>,
    handle: i64,
    path: Option<WirePath>,
    copy: bool,
    replace: bool,
    accepted: Vec<kernkraft_slides_engine::Question>,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_save(handle, path, copy, replace, accepted)).await
}

#[tauri::command]
pub(crate) async fn slides_set_password<R: Runtime>(
    app: AppHandle<R>,
    request: kernkraft_slides_engine::PasswordRequest,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_set_password(request)).await
}

#[tauri::command]
pub(crate) async fn slides_export_pdf<R: Runtime>(
    app: AppHandle<R>,
    request: kernkraft_slides_engine::ExportPdfRequest<WirePath>,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_export_pdf(request)).await
}

#[tauri::command]
pub(crate) async fn slides_export_picture<R: Runtime>(
    app: AppHandle<R>,
    request: kernkraft_slides_engine::ExportPictureRequest<WirePath>,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_export_picture(request)).await
}

#[tauri::command]
pub(crate) async fn slides_embedded_file<R: Runtime>(
    app: AppHandle<R>,
    handle: i64,
    slide: u32,
    shape: u32,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_embedded_file(handle, slide, shape)).await
}

#[tauri::command]
pub(crate) async fn slides_save_embedded<R: Runtime>(
    app: AppHandle<R>,
    request: kernkraft_slides_engine::SaveEmbeddedRequest<WirePath>,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_save_embedded(request)).await
}

#[tauri::command]
pub(crate) async fn slides_apply_theme_file<R: Runtime>(
    app: AppHandle<R>,
    request: kernkraft_slides_engine::ThemeFileRequest<WirePath>,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_apply_theme_file(request)).await
}

#[tauri::command]
pub(crate) async fn slides_diagram_picture<R: Runtime>(
    app: AppHandle<R>,
    handle: i64,
    slide: u32,
    shape: u32,
    point: String,
    path: WirePath,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_diagram_picture(handle, slide, shape, point, path)).await
}

#[tauri::command]
pub(crate) async fn slides_insert_picture<R: Runtime>(
    app: AppHandle<R>,
    handle: i64,
    slide: u32,
    path: WirePath,
    at: [f64; 4],
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_insert_picture(handle, slide, path, at)).await
}

#[tauri::command]
pub(crate) async fn slides_picture_fill<R: Runtime>(
    app: AppHandle<R>,
    handle: i64,
    slide: u32,
    shapes: Vec<u32>,
    path: WirePath,
    tile: bool,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_picture_fill(handle, slide, shapes, path, tile)).await
}

#[tauri::command]
pub(crate) async fn slides_picture_bullet<R: Runtime>(
    app: AppHandle<R>,
    handle: i64,
    range: kernkraft_slides_engine::Range,
    path: WirePath,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_picture_bullet(handle, range, path)).await
}

#[tauri::command]
pub(crate) async fn slides_insert_model<R: Runtime>(
    app: AppHandle<R>,
    handle: i64,
    slide: u32,
    path: WirePath,
    at: [f64; 4],
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_insert_model(handle, slide, path, at)).await
}

#[tauri::command]
pub(crate) async fn slides_model_info<R: Runtime>(
    app: AppHandle<R>,
    handle: i64,
    slide: u32,
    shape: u32,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_model_info(handle, slide, shape)).await
}

#[tauri::command]
pub(crate) async fn slides_model_picture<R: Runtime>(
    app: AppHandle<R>,
    request: kernkraft_slides_engine::ModelPictureRequest,
) -> Result<tauri::ipc::Response, WireError> {
    let kk = app.kernkraft();
    let picture = blocking(move || kk.slides_model_picture(request)).await?;
    Ok(tauri::ipc::Response::new(picture))
}

#[tauri::command]
pub(crate) async fn slides_cancel<R: Runtime>(
    app: AppHandle<R>,
    job: u64,
) -> Result<Fields, WireError> {
    app.kernkraft().slides_cancel(job)
}

#[tauri::command]
pub(crate) async fn slides_set_system_fonts<R: Runtime>(
    app: AppHandle<R>,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_set_system_fonts()).await
}

#[tauri::command]
pub(crate) async fn slides_set_limits<R: Runtime>(
    app: AppHandle<R>,
    memory: kernkraft_slides_engine::Memory,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_set_limits(memory)).await
}

#[tauri::command]
pub(crate) async fn slides_try_gpu_again<R: Runtime>(
    app: AppHandle<R>,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_try_gpu_again()).await
}

#[tauri::command]
pub(crate) async fn slides_spelling<R: Runtime>(
    app: AppHandle<R>,
    request: kernkraft_slides_engine::SpellingRequest,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.slides_spelling(request)).await
}

#[tauri::command]
pub(crate) async fn spell_languages<R: Runtime>(
    app: AppHandle<R>,
) -> Result<WireLanguages, WireError> {
    let kk = app.kernkraft();
    blocking(move || Ok(kk.spell_languages())).await
}

#[tauri::command]
pub(crate) async fn spell_check<R: Runtime>(
    app: AppHandle<R>,
    text: String,
    language: String,
    markdown: bool,
) -> Result<Vec<WireMisspelling>, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.spell_check(&text, &language, markdown)).await
}

#[tauri::command]
pub(crate) async fn spell_suggest<R: Runtime>(
    app: AppHandle<R>,
    word: String,
    language: String,
    most: usize,
) -> Result<Vec<String>, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.spell_suggest(&word, &language, most)).await
}

#[tauri::command]
pub(crate) async fn spell_set_words<R: Runtime>(
    app: AppHandle<R>,
    words: Vec<String>,
) -> Result<(), WireError> {
    let kk = app.kernkraft();
    blocking(move || {
        kk.spell_set_words(&words);
        Ok(())
    })
    .await
}

#[tauri::command]
pub(crate) async fn pdf_new<R: Runtime>(
    app: AppHandle<R>,
    window: Window<R>,
    out: WirePath,
    width: f64,
    height: f64,
    pages: u32,
    job: Option<u64>,
) -> Result<WirePath, WireError> {
    let kk = app.kernkraft();
    let origin = origin(&window);
    blocking(move || kk.pdf_new(out, width, height, pages, job, origin)).await
}

#[tauri::command]
pub(crate) async fn epub_open<R: Runtime>(
    app: AppHandle<R>,
    window: Window<R>,
    path: WirePath,
    job: Option<u64>,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    let origin = origin(&window);
    opening(kk, window, move |kk| kk.epub_open(path, job, origin)).await
}

#[tauri::command]
pub(crate) async fn epub_create<R: Runtime>(
    app: AppHandle<R>,
    window: Window<R>,
    path: WirePath,
    title: String,
    author: String,
    language: String,
    chapter_title: String,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    let origin = origin(&window);
    opening(kk, window, move |kk| {
        kk.epub_create(path, title, author, language, chapter_title, origin)
    })
    .await
}

#[tauri::command]
pub(crate) async fn epub_close<R: Runtime>(
    app: AppHandle<R>,
    handle: i64,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.epub_close(handle)).await
}

#[tauri::command]
pub(crate) async fn epub_blocks<R: Runtime>(
    app: AppHandle<R>,
    handle: i64,
    chapter: String,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.epub_blocks(handle, chapter)).await
}

#[tauri::command]
pub(crate) async fn epub_edit<R: Runtime>(
    app: AppHandle<R>,
    request: kernkraft_epub_engine::EditRequest,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.epub_edit(request)).await
}

#[tauri::command]
pub(crate) async fn epub_undo<R: Runtime>(
    app: AppHandle<R>,
    handle: i64,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.epub_undo(handle)).await
}

#[tauri::command]
pub(crate) async fn epub_redo<R: Runtime>(
    app: AppHandle<R>,
    handle: i64,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.epub_redo(handle)).await
}

#[tauri::command]
pub(crate) async fn epub_find<R: Runtime>(
    app: AppHandle<R>,
    handle: i64,
    query: String,
    match_case: bool,
    whole_word: bool,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.epub_find(handle, query, match_case, whole_word)).await
}

#[tauri::command]
pub(crate) async fn epub_replace<R: Runtime>(
    app: AppHandle<R>,
    handle: i64,
    matches: Vec<kernkraft_epub_engine::WireMatch>,
    with: String,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.epub_replace(handle, matches, with)).await
}

#[tauri::command]
pub(crate) async fn epub_save<R: Runtime>(
    app: AppHandle<R>,
    handle: i64,
    path: Option<WirePath>,
    copy: bool,
    replace: bool,
    accepted: Vec<kernkraft_epub_engine::WireQuestion>,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.epub_save(handle, path, copy, replace, accepted)).await
}

#[tauri::command]
pub(crate) async fn epub_cancel<R: Runtime>(
    app: AppHandle<R>,
    job: u64,
) -> Result<Fields, WireError> {
    let kk = app.kernkraft();
    blocking(move || kk.epub_cancel(job)).await
}

#[tauri::command]
pub(crate) async fn epub_image<R: Runtime>(
    app: AppHandle<R>,
    handle: i64,
    entry: String,
) -> Result<tauri::ipc::Response, WireError> {
    let kk = app.kernkraft();
    let picture = blocking(move || kk.epub_image(handle, entry)).await?;
    Ok(tauri::ipc::Response::new(picture))
}
