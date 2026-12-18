// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! PDF documents through the plugin: its methods, and the commands as the
//! frontend calls them.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use common::{env, env_with_permissions, invoke, invoke_raw, path as to_path, w, Env};
use kernkraft_tauri::{WireExpect, WirePdfSource, WireStamp};
use serde_json::{json, Value};

/// The sample PDF kernkraft may redistribute: two pages, upright.
fn sample() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/kern-sample.pdf")
}

/// A time to stamp edits and saves with: a PDF date.
const DATE: &str = "D:20261121103000Z";

fn source(path: &Path) -> WirePdfSource {
    WirePdfSource {
        path: w(path),
        password: None,
    }
}

/// A copy of the sample the test may replace.
fn work_copy(e: &Env) -> PathBuf {
    let path = e.dir("pdf").join("work.pdf");
    fs::copy(sample(), &path).unwrap();
    path
}

/// A copy of the sample whose `startxref` names an offset past the end of
/// the file, so that it opens only after its cross-reference is rebuilt.
fn rebuilt_copy(e: &Env) -> PathBuf {
    const MARKER: &[u8] = b"startxref\n";
    const PAST_THE_END: &[u8] = b"7777777\n%%EOF\n";
    let mut bytes = fs::read(sample()).unwrap();
    let at = bytes
        .windows(MARKER.len())
        .rposition(|window| window == MARKER)
        .unwrap();
    bytes.truncate(at + MARKER.len());
    bytes.extend_from_slice(PAST_THE_END);
    let path = e.dir("pdf").join("rebuilt.pdf");
    fs::write(&path, bytes).unwrap();
    path
}

fn handle_of(opened: &serde_json::Map<String, Value>) -> i64 {
    opened["handle"].as_i64().unwrap()
}

fn stamp_of(opened: &serde_json::Map<String, Value>) -> WireStamp {
    serde_json::from_value(opened["stamp"].clone()).unwrap()
}

fn rotate(e: &Env, handle: i64, page: u32) {
    let op =
        serde_json::from_value(json!({ "op": "rotate", "pages": [page], "degrees": 90 })).unwrap();
    e.kk.pdf_apply(handle, op, None).unwrap();
}

fn rotation_of(e: &Env, path: &Path, page: u32) -> i64 {
    let opened = e.kk.pdf_open(source(path), None).unwrap();
    let info = e.kk.pdf_page_info(handle_of(&opened), page).unwrap();
    e.kk.pdf_close(handle_of(&opened)).unwrap();
    info["rotate"].as_i64().unwrap()
}

#[test]
fn open_answers_the_handle_the_pages_and_the_stamp_of_the_file() {
    let e = env();
    let path = work_copy(&e);

    let opened = e.kk.pdf_open(source(&path), None).unwrap();

    assert_eq!(opened["pages"], 2);
    assert_eq!(opened["revision"], 0);
    assert!(handle_of(&opened) > 0);
    assert_eq!(
        e.kk.text_check(w(&path), stamp_of(&opened)).unwrap(),
        "same"
    );
}

#[test]
fn a_save_writes_the_opened_bytes_and_an_update_and_answers_the_new_stamp() {
    let e = env();
    let path = work_copy(&e);
    let original = fs::read(&path).unwrap();
    let opened = e.kk.pdf_open(source(&path), None).unwrap();
    let handle = handle_of(&opened);
    rotate(&e, handle, 1);

    let saved =
        e.kk.pdf_save(
            handle,
            w(&path),
            WireExpect::Unchanged {
                stamp: stamp_of(&opened),
            },
            DATE.to_owned(),
            None,
        )
        .unwrap();

    let written = fs::read(&path).unwrap();
    assert!(written.starts_with(&original));
    assert!(written.len() > original.len());
    assert_eq!(rotation_of(&e, &path, 1), 90);
    assert_eq!(rotation_of(&e, &path, 2), 0);
    assert_eq!(e.kk.text_check(w(&path), saved).unwrap(), "same");
}

#[test]
fn a_file_changed_since_it_was_opened_is_not_replaced() {
    let e = env();
    let path = work_copy(&e);
    let opened = e.kk.pdf_open(source(&path), None).unwrap();
    let handle = handle_of(&opened);
    rotate(&e, handle, 1);
    let mut changed = fs::read(&path).unwrap();
    changed.push(b'\n');
    fs::write(&path, &changed).unwrap();

    let refused =
        e.kk.pdf_save(
            handle,
            w(&path),
            WireExpect::Unchanged {
                stamp: stamp_of(&opened),
            },
            DATE.to_owned(),
            None,
        )
        .unwrap_err();

    assert_eq!(refused.kind, "ExternalModification");
    assert_eq!(refused.path, Some(w(&path)));
    assert_eq!(fs::read(&path).unwrap(), changed);
}

#[test]
fn a_save_as_does_not_replace_a_file_and_leaves_the_opened_one() {
    let e = env();
    let path = work_copy(&e);
    let original = fs::read(&path).unwrap();
    let handle = handle_of(&e.kk.pdf_open(source(&path), None).unwrap());
    rotate(&e, handle, 2);
    let taken = e.dir("pdf").join("taken.pdf");
    fs::write(&taken, b"mine").unwrap();

    let refused =
        e.kk.pdf_save(
            handle,
            w(&taken),
            WireExpect::Nothing,
            DATE.to_owned(),
            None,
        )
        .unwrap_err();
    let copy = e.dir("pdf").join("copy.pdf");
    e.kk.pdf_save(handle, w(&copy), WireExpect::Nothing, DATE.to_owned(), None)
        .unwrap();

    assert_eq!(refused.kind, "Exists");
    assert_eq!(fs::read(&taken).unwrap(), b"mine");
    assert_eq!(fs::read(&path).unwrap(), original);
    assert_eq!(rotation_of(&e, &copy, 2), 90);
}

#[test]
fn same_file_follows_an_open_pdf_renamed_by_another_program() {
    let e = env();
    let path = work_copy(&e);
    let opened = e.kk.pdf_open(source(&path), None).unwrap();
    let moved = path.with_file_name("renamed.pdf");
    fs::rename(&path, &moved).unwrap();
    assert!(e.kk.same_file(w(&moved), stamp_of(&opened)).unwrap());
    assert!(!e.kk.same_file(w(&path), stamp_of(&opened)).unwrap());
    e.kk.pdf_close(handle_of(&opened)).unwrap();
}

#[test]
fn a_stamp_that_does_not_decode_is_refused_before_anything_is_written() {
    let e = env();
    let path = work_copy(&e);
    let original = fs::read(&path).unwrap();
    let handle = handle_of(&e.kk.pdf_open(source(&path), None).unwrap());
    rotate(&e, handle, 1);
    let bad: WireStamp = serde_json::from_value(json!("not a stamp")).unwrap();

    let refused =
        e.kk.pdf_save(
            handle,
            w(&path),
            WireExpect::Unchanged { stamp: bad },
            DATE.to_owned(),
            None,
        )
        .unwrap_err();

    assert_eq!(refused.kind, "InvalidArgument");
    assert_eq!(fs::read(&path).unwrap(), original);
}

#[test]
fn a_closed_document_is_unknown() {
    let e = env();
    let path = work_copy(&e);
    let handle = handle_of(&e.kk.pdf_open(source(&path), None).unwrap());

    e.kk.pdf_close(handle).unwrap();

    assert_eq!(
        e.kk.pdf_page_info(handle, 1).unwrap_err().kind,
        "UnknownHandle"
    );
    assert_eq!(e.kk.pdf_close(handle).unwrap_err().kind, "UnknownHandle");
}

#[test]
fn a_file_that_is_not_a_pdf_or_is_missing_is_refused_with_its_kind() {
    let e = env();
    let text = e.dir("pdf").join("notes.pdf");
    fs::write(&text, b"just text").unwrap();

    let not_pdf = e.kk.pdf_open(source(&text), None).unwrap_err();
    let missing =
        e.kk.pdf_open(source(&e.dir("pdf").join("none.pdf")), None)
            .unwrap_err();

    assert_eq!(not_pdf.kind, "MissingHeader");
    assert_eq!(missing.kind, "NotFound");
}

#[test]
fn a_file_name_that_is_not_utf8_opens_and_saves_over_itself() {
    let e = env();
    let path = e.dir("pdf").join(OsStr::from_bytes(b"caf\xE9.pdf"));
    fs::copy(sample(), &path).unwrap();
    let opened = e.kk.pdf_open(source(&path), None).unwrap();
    let handle = handle_of(&opened);
    rotate(&e, handle, 1);

    e.kk.pdf_save(
        handle,
        w(&path),
        WireExpect::Unchanged {
            stamp: stamp_of(&opened),
        },
        DATE.to_owned(),
        None,
    )
    .unwrap();

    assert_eq!(rotation_of(&e, &path, 1), 90);
}

#[test]
fn undo_and_redo_move_between_the_states_without_writing() {
    let e = env();
    let path = work_copy(&e);
    let original = fs::read(&path).unwrap();
    let handle = handle_of(&e.kk.pdf_open(source(&path), None).unwrap());
    rotate(&e, handle, 1);

    let undone = e.kk.pdf_undo(handle).unwrap();
    assert_eq!(undone["can_redo"], true);
    assert_eq!(undone["can_undo"], false);
    assert_eq!(undone["modified"], false);
    let redone = e.kk.pdf_redo(handle).unwrap();

    assert_eq!(redone["modified"], true);
    assert_eq!(redone["changed_pages"], json!([1]));
    assert_eq!(fs::read(&path).unwrap(), original);
}

/// The answer and the pixels of a `pdf_render` frame: a 32-bit little-endian
/// length, that many bytes of the engine's JSON answer, then the pixels.
fn unframe(frame: &[u8]) -> (serde_json::Value, &[u8]) {
    let (length, rest) = frame.split_at(4);
    let length = u32::from_le_bytes(length.try_into().unwrap()) as usize;
    let (answer, pixels) = rest.split_at(length);
    (serde_json::from_slice(answer).unwrap(), pixels)
}

#[test]
fn a_page_is_drawn_to_the_size_it_was_asked_for_on_a_white_page() {
    let e = env();
    let path = work_copy(&e);
    let handle = handle_of(&e.kk.pdf_open(source(&path), None).unwrap());

    let size = e.kk.pdf_render_size(handle, 1, None, 200).unwrap();
    let frame = e.kk.pdf_render(handle, 1, None, 200, None).unwrap();
    let (answer, picture) = unframe(&frame);

    assert_eq!(size["width"], 200);
    let (width, height) = (
        size["width"].as_u64().unwrap(),
        size["height"].as_u64().unwrap(),
    );
    assert_eq!(size["bytes"], width * height * 4);
    assert_eq!(picture.len() as u64, width * height * 4);
    assert_eq!(answer["width"], size["width"]);
    assert_eq!(answer["height"], size["height"]);
    assert_eq!(answer["bytes"], size["bytes"]);
    // A page is drawn on an opaque white sheet: every alpha is 255, and
    // the corner of a page with margins is white.
    assert!(picture.chunks(4).all(|pixel| pixel[3] == 255));
    assert_eq!(&picture[..4], &[255, 255, 255, 255]);
}

#[test]
fn the_frame_of_a_render_carries_the_text_it_left_out() {
    // testdata/kern-sample.pdf shows its text in Helvetica-Bold (`/F1`) and
    // Helvetica (`/F2`), neither embedded, and nothing gave the engine fonts.
    let e = env();
    let path = work_copy(&e);
    let handle = handle_of(&e.kk.pdf_open(source(&path), None).unwrap());

    let frame = e.kk.pdf_render(handle, 1, None, 200, None).unwrap();
    let (answer, _) = unframe(&frame);

    assert_eq!(
        answer["left_out"],
        json!([
            { "kind": "font_unavailable", "resource": "F1", "base_font": "Helvetica-Bold" },
            { "kind": "font_unavailable", "resource": "F2", "base_font": "Helvetica" },
        ])
    );
}

/// The fonts of page 1 of the sample, as the frontend asks for them.
fn page_fonts(e: &Env, handle: i64, near: Option<[f64; 2]>) -> Value {
    let view = e.webview("pdf");
    let mut args = json!({ "handle": handle, "page": 1, "job": 7 });
    if let Some(near) = near {
        args["near"] = json!(near);
    }
    invoke(&view, "pdf_page_fonts", args).unwrap()
}

/// The characters of each entry, which must not grow down the list.
fn assert_most_used_first(fonts: &[Value]) {
    let chars: Vec<u64> = fonts.iter().map(|f| f["chars"].as_u64().unwrap()).collect();
    assert!(chars.windows(2).all(|pair| pair[0] >= pair[1]), "{chars:?}");
}

#[test]
fn the_fonts_of_a_page_are_listed_most_used_first_with_the_nearest_marked() {
    // Page 1 of testdata/kern-sample.pdf opens with its heading in `/F1`
    // (Helvetica-Bold, not embedded) at 24 points, before any colour is set,
    // so in the initial black (ISO 32000-1 8.4.1, Table 52). Its baseline is
    // at 785.08 of a 841.89 point page, 6.7 percent from the top, and it is
    // centred, starting at x 110.27: (0.5, 0.06) is inside its letters.
    let e = env();
    let path = work_copy(&e);
    let handle = handle_of(&e.kk.pdf_open(source(&path), None).unwrap());

    let answer = page_fonts(&e, handle, Some([0.5, 0.06]));

    assert_eq!(answer["revision"], 0);
    let fonts = answer["fonts"].as_array().unwrap();
    let heading = fonts
        .iter()
        .find(|font| font["font"] == "Helvetica-Bold" && font["size"] == 24.0)
        .unwrap_or_else(|| panic!("no heading font in {fonts:?}"));
    assert_eq!(heading["embedded"], false);
    assert_eq!(heading["colour"], json!([0.0, 0.0, 0.0]));
    assert_eq!(heading["nearest"], true);
    assert_eq!(answer["nearest"], heading["blocks"][0]);
    assert_eq!(fonts.iter().filter(|f| f["nearest"] == true).count(), 1);
    // The body text is Helvetica (`/F2`) at 11 points.
    assert!(
        fonts
            .iter()
            .any(|font| font["font"] == "Helvetica" && font["size"] == 11.0),
        "{fonts:?}"
    );
    assert_most_used_first(fonts);
}

#[test]
fn the_fonts_of_a_page_asked_without_a_point_mark_no_block() {
    let e = env();
    let path = work_copy(&e);
    let handle = handle_of(&e.kk.pdf_open(source(&path), None).unwrap());

    let answer = page_fonts(&e, handle, None);

    let fonts = answer["fonts"].as_array().unwrap();
    assert!(!fonts.is_empty());
    assert!(fonts.iter().all(|f| f["nearest"] == false), "{fonts:?}");
    assert_eq!(answer["nearest"], Value::Null);
    assert_most_used_first(fonts);
}

#[test]
fn the_fonts_of_a_page_of_an_unknown_handle_are_refused_as_any_pdf_command_is() {
    let e = env();
    let view = e.webview("pdf");

    let fonts = invoke(&view, "pdf_page_fonts", json!({ "handle": 99, "page": 1 })).unwrap_err();
    let links = invoke(&view, "pdf_links", json!({ "handle": 99, "page": 1 })).unwrap_err();

    assert_eq!(fonts["kind"], "UnknownHandle");
    assert_eq!(fonts["kind"], links["kind"]);
}

#[test]
fn the_picture_of_a_page_that_does_not_exist_is_refused() {
    let e = env();
    let path = work_copy(&e);
    let handle = handle_of(&e.kk.pdf_open(source(&path), None).unwrap());

    let refused = e.kk.pdf_render(handle, 9, None, 200, None).unwrap_err();

    assert_eq!(refused.kind, "PageOutOfRange");
}

#[test]
fn merge_extract_and_split_make_new_files_and_never_replace_one() {
    let e = env();
    let path = work_copy(&e);
    let dir = e.dir("out");

    let merged =
        e.kk.pdf_merge(
            vec![source(&path), source(&path)],
            w(&dir.join("merged.pdf")),
            None,
            None,
        )
        .unwrap();
    let extracted =
        e.kk.pdf_extract(
            source(&path),
            vec![2],
            w(&dir.join("page2.pdf")),
            None,
            None,
        )
        .unwrap();
    let split =
        e.kk.pdf_split(source(&path), "1,2".to_owned(), w(&dir), None, None)
            .unwrap();

    let pages = |file: &Path| {
        let opened = e.kk.pdf_open(source(file), None).unwrap();
        let count = opened["pages"].as_u64().unwrap();
        e.kk.pdf_close(handle_of(&opened)).unwrap();
        count
    };
    assert_eq!(pages(&to_path(&merged)), 4);
    assert_eq!(pages(&to_path(&extracted)), 1);
    assert_eq!(
        split.iter().map(to_path).collect::<Vec<_>>(),
        vec![dir.join("work_1.pdf"), dir.join("work_2.pdf")]
    );
    let again =
        e.kk.pdf_extract(
            source(&path),
            vec![1],
            w(&dir.join("page2.pdf")),
            None,
            None,
        )
        .unwrap_err();
    assert_eq!(again.kind, "Exists");
}

#[test]
fn a_file_with_a_rebuilt_cross_reference_opens_for_reading_and_compacts_from_its_session() {
    let e = env();
    let path = rebuilt_copy(&e);
    let before = fs::read(&path).unwrap();
    let opened = e.kk.pdf_open(source(&path), None).unwrap();
    assert_eq!(opened["pages"], 2);
    assert_eq!(opened["editable"], false);
    assert_eq!(opened["not_editable"], "RebuiltNotEditable");
    let handle = handle_of(&opened);
    e.kk.pdf_page_info(handle, 1).unwrap();

    let op =
        serde_json::from_value(json!({ "op": "rotate", "pages": [1], "degrees": 90 })).unwrap();
    assert_eq!(
        e.kk.pdf_apply(handle, op, None).unwrap_err().kind,
        "RebuiltNotEditable"
    );
    let refused =
        e.kk.pdf_save(
            handle,
            w(&path),
            WireExpect::Unchanged {
                stamp: stamp_of(&opened),
            },
            DATE.to_owned(),
            None,
        )
        .unwrap_err();
    assert_eq!(refused.kind, "RebuiltNotEditable");
    assert_eq!(fs::read(&path).unwrap(), before);

    let out = e.dir("out").join("repaired.pdf");
    e.kk.pdf_compact(handle, w(&out), None).unwrap();
    let copy = e.kk.pdf_open(source(&out), None).unwrap();
    assert_eq!(copy["editable"], true);
    rotate(&e, handle_of(&copy), 1);
}

#[test]
fn a_file_with_a_rebuilt_cross_reference_compacts_to_a_new_file_and_the_original_is_untouched() {
    let e = env();
    let path = rebuilt_copy(&e);
    let before = fs::read(&path).unwrap();
    let out = e.dir("out").join("repaired.pdf");

    let written =
        e.kk.pdf_compact_file(source(&path), w(&out), None, None)
            .unwrap();

    assert_eq!(to_path(&written), out);
    assert_eq!(fs::read(&path).unwrap(), before);
    let opened = e.kk.pdf_open(source(&out), None).unwrap();
    assert_eq!(opened["pages"], 2);
    assert_eq!(opened["editable"], true);
    let again =
        e.kk.pdf_compact_file(source(&path), w(&out), None, None)
            .unwrap_err();
    assert_eq!(again.kind, "Exists");
}

#[test]
fn the_font_folders_are_searched_by_extension_and_what_cannot_be_read_is_counted() {
    let e = env();
    let fonts = e.xdg.data.join("fonts");
    fs::create_dir_all(fonts.join("sub")).unwrap();
    fs::write(fonts.join("a.ttf"), b"not a font").unwrap();
    fs::write(fonts.join("sub/b.OTF"), b"not a font").unwrap();
    fs::write(fonts.join("notes.txt"), b"not a font file at all").unwrap();
    let locked = fonts.join("locked");
    fs::create_dir(&locked).unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    let unreadable = fs::read_dir(&locked).is_err();

    let answer = e.kk.pdf_set_system_fonts(None).unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();

    assert_eq!(answer["faces"], 0);
    // Two files with a font's extension, neither a font: skipped and counted.
    assert_eq!(answer["skipped"], 2);
    assert_eq!(answer["unreadable_dirs"], u64::from(unreadable));
}

#[test]
fn the_cmyk_profile_is_read_from_a_file_and_taken_away_by_no_path() {
    let e = env();
    let profile =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/icc/cmyk-grey-by-black.icc");

    assert_eq!(
        e.kk.pdf_set_cmyk_profile(Some(profile)).unwrap()["source"],
        "application"
    );
    // A file that is not a profile is refused, and the profile stays.
    let not_a_profile = e.xdg.data.join("not-a-profile.icc");
    fs::create_dir_all(&e.xdg.data).unwrap();
    fs::write(&not_a_profile, b"not a profile").unwrap();
    assert_eq!(
        e.kk.pdf_set_cmyk_profile(Some(not_a_profile))
            .unwrap_err()
            .kind,
        "Invalid"
    );
    assert_eq!(
        e.kk.pdf_set_cmyk_profile(None).unwrap()["source"],
        "bundled"
    );
}

#[test]
fn the_commands_take_their_arguments_as_the_frontend_writes_them() {
    let e = env();
    let view = e.webview("pdf");
    let file = work_copy(&e);
    let wp = |p: &Path| serde_json::to_value(w(p)).unwrap();

    let opened = invoke(&view, "pdf_open", json!({ "path": wp(&file) })).unwrap();
    let handle = opened["handle"].as_i64().unwrap();
    assert_eq!(opened["ok"], Value::Null);
    let info = invoke(
        &view,
        "pdf_page_info",
        json!({ "handle": handle, "page": 1 }),
    )
    .unwrap();
    assert_eq!(info["rotate"], 0);
    let applied = invoke(
        &view,
        "pdf_apply",
        json!({ "handle": handle, "op": { "op": "rotate", "pages": [1], "degrees": 90 } }),
    )
    .unwrap();
    assert_eq!(applied["changed_pages"], json!([1]));
    let saved = invoke(
        &view,
        "pdf_save",
        json!({ "handle": handle, "path": wp(&file),
                "expect": { "kind": "unchanged", "stamp": opened["stamp"] },
                "modified": DATE }),
    )
    .unwrap();
    assert!(saved.is_string());
    let size = invoke(
        &view,
        "pdf_render_size",
        json!({ "handle": handle, "page": 1, "widthPx": 120 }),
    )
    .unwrap();
    let frame = invoke_raw(
        &view,
        "pdf_render",
        json!({ "handle": handle, "page": 1, "region": [0.0, 0.0, 1.0, 1.0], "widthPx": 120 }),
    )
    .unwrap();
    let (answer, picture) = unframe(&frame);
    assert_eq!(picture.len() as u64, size["bytes"].as_u64().unwrap());
    assert_eq!(answer["bytes"], size["bytes"]);
    let found = invoke(
        &view,
        "pdf_search",
        json!({ "handle": handle, "page": 1, "query": "zzzzqq" }),
    )
    .unwrap();
    assert_eq!(found["matches"], json!([]));
    for command in ["pdf_text", "pdf_links", "pdf_annotations"] {
        let answer = invoke(&view, command, json!({ "handle": handle, "page": 1 })).unwrap();
        assert!(answer.is_object(), "{command}: {answer}");
    }
    invoke(&view, "pdf_undo", json!({ "handle": handle })).unwrap();
    invoke(&view, "pdf_redo", json!({ "handle": handle })).unwrap();
    invoke(&view, "pdf_close", json!({ "handle": handle })).unwrap();
}

#[test]
fn a_long_command_given_a_job_stops_when_the_job_is_cancelled() {
    let e = env();
    let view = e.webview("pdf");
    let file = work_copy(&e);
    let wp = |p: &Path| serde_json::to_value(w(p)).unwrap();
    let opened = invoke(&view, "pdf_open", json!({ "path": wp(&file) })).unwrap();
    let handle = opened["handle"].as_i64().unwrap();
    let dir = e.dir("jobs");

    // A cancel before the command is made is kept for it.
    for job in 41..=44 {
        let asked = invoke(&view, "pdf_cancel_job", json!({ "job": job })).unwrap();
        assert_eq!(asked["running"], false);
    }
    let text = invoke(
        &view,
        "pdf_text",
        json!({ "handle": handle, "page": 1, "job": 41 }),
    )
    .unwrap_err();
    let saved = invoke(
        &view,
        "pdf_save",
        json!({ "handle": handle, "path": wp(&file),
                "expect": { "kind": "unchanged", "stamp": opened["stamp"] },
                "modified": DATE, "job": 42 }),
    )
    .unwrap_err();
    let merged = invoke(
        &view,
        "pdf_merge",
        json!({ "sources": [{ "path": wp(&file) }, { "path": wp(&file) }],
                "out": wp(&dir.join("merged.pdf")), "job": 43 }),
    )
    .unwrap_err();
    let drawn = invoke_raw(
        &view,
        "pdf_render",
        json!({ "handle": handle, "page": 1, "widthPx": 120, "job": 44 }),
    )
    .unwrap_err();

    for stopped in [&text, &saved, &merged, &drawn] {
        assert_eq!(stopped["kind"], "Cancelled", "{stopped}");
    }
    assert!(!dir.join("merged.pdf").exists());
    assert_eq!(rotation_of(&e, &file, 1), 0);
    // A job that is over is not running.
    let progress = invoke(&view, "pdf_job_progress", json!({ "job": 41 })).unwrap();
    assert_eq!(progress["running"], false);
    // The same command without a job is not affected by any of this.
    invoke(&view, "pdf_text", json!({ "handle": handle, "page": 1 })).unwrap();
}

#[test]
fn a_failure_is_a_wire_error_with_the_name_of_its_variant() {
    let e = env();
    let view = e.webview("pdf");

    let err = invoke(&view, "pdf_page_info", json!({ "handle": 99, "page": 1 })).unwrap_err();

    let mut keys: Vec<&str> = err
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(keys, ["details", "kind", "message", "path"]);
    assert_eq!(err["kind"], "UnknownHandle");
}

#[test]
fn an_edit_the_engine_does_not_know_is_refused() {
    let e = env();
    let view = e.webview("pdf");
    let file = work_copy(&e);
    let opened = invoke(
        &view,
        "pdf_open",
        json!({ "path": serde_json::to_value(w(&file)).unwrap() }),
    )
    .unwrap();

    let refused = invoke(
        &view,
        "pdf_apply",
        json!({ "handle": opened["handle"], "op": { "op": "shred" } }),
    );

    assert!(refused.is_err(), "{refused:?}");
}

#[test]
fn a_pdf_command_is_granted_by_its_own_permission() {
    let e = env_with_permissions(&["kernkraft-tauri:allow-pdf-close"]);
    let view = e.webview("pdf");

    // Allowed: it reaches the plugin, which does not know the handle.
    let allowed = invoke(&view, "pdf_close", json!({ "handle": 1 })).unwrap_err();
    let refused = invoke(
        &view,
        "pdf_open",
        json!({ "path": serde_json::to_value(w(&sample())).unwrap() }),
    )
    .unwrap_err();

    assert_eq!(allowed["kind"], "UnknownHandle");
    assert!(
        refused.as_str().unwrap().contains("not allowed"),
        "{refused}"
    );
}
