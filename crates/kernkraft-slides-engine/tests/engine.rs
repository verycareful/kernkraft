// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

#![allow(clippy::unwrap_used)]

#[path = "../../kernkraft-pptx/tests/common/mod.rs"]
mod common;

use std::path::PathBuf;

use common::{shape, xfrm, Builder, Slide, RED};
use kernkraft_slides_engine::{
    Engine, FontsRequest, HandleRequest, Memory, OpenRequest, PasswordRequest, RenderRequest,
    SaveRequest, SearchRequest, SlideRequest, ThumbnailRequest,
};
use kernkraft_spell::{DictionarySource, Speller, UserWords};
use serde_json::{json, Value};

/// An engine whose painter is the processor's: a folder that cannot be
/// written takes no GPU.
fn engine() -> Engine {
    Engine::new(PathBuf::from("/dev/null/painter"), Memory::default())
}

fn opened(engine: &Engine) -> (i64, Value) {
    let square = shape(2, "", &format!("{}{RED}", xfrm(10, 10, 20, 20)), "");
    let words = shape(3, "", &xfrm(100, 100, 300, 50), "Find these Words");
    let builder = Builder::new(vec![Slide::with(&format!("{square}{words}"))]);
    let fields = engine
        .open(OpenRequest {
            path: builder.file(),
            job: None,
            date_format: None,
            password: None,
        })
        .unwrap();
    (fields["handle"].as_i64().unwrap(), Value::Object(fields))
}

fn layers(engine: &Engine, handle: i64) -> Value {
    Value::Object(engine.slide(SlideRequest { handle, slide: 256 }).unwrap())
}

fn render(handle: i64, layer: u64, revision: u64) -> RenderRequest {
    RenderRequest {
        handle,
        slide: 256,
        layer,
        revision,
        scale: 2.0,
        area: None,
        part: None,
        emphasis: None,
        job: None,
    }
}

#[test]
fn a_deck_opens_with_its_slides_and_how_it_paints() {
    let engine = engine();
    let (_, fields) = opened(&engine);
    assert_eq!(
        fields["slides"],
        json!([{ "id": 256, "name": "", "hidden": false }])
    );
    assert_eq!(
        (&fields["width"], &fields["height"]),
        (&json!(720.0), &json!(540.0))
    );
    assert_eq!(fields["readOnly"], false);
    assert_eq!(fields["backend"]["gpu"], false);
    assert_eq!(fields["backend"]["reason"], "NoGpu");
}

#[test]
fn a_layer_is_rendered_where_it_stands() {
    let engine = engine();
    let (handle, _) = opened(&engine);
    let slide = layers(&engine, handle);
    let square = &slide["layers"][0];
    assert_eq!(square["rect"], json!([10.0, 10.0, 20.0, 20.0]));
    assert_eq!(square["kind"], "shape");
    let id = square["id"].as_u64().unwrap();
    let (fields, pixels) = engine.render(render(handle, id, 1)).unwrap();
    assert_eq!((&fields["left"], &fields["top"]), (&json!(20), &json!(20)));
    assert_eq!(
        (&fields["width"], &fields["height"]),
        (&json!(40), &json!(40))
    );
    assert_eq!(pixels.len(), 40 * 40 * 4);
    assert_eq!(&pixels[(20 * 40 + 20) * 4..][..4], [255, 0, 0, 255]);
}

#[test]
fn a_thumbnail_holds_the_whole_slide() {
    let engine = engine();
    let (handle, _) = opened(&engine);
    let (fields, pixels) = engine
        .thumbnail(ThumbnailRequest {
            handle,
            slide: 256,
            width: 72,
            job: None,
        })
        .unwrap();
    assert_eq!(
        (&fields["width"], &fields["height"]),
        (&json!(72), &json!(54))
    );
    // The square's middle, at 20 pt of 720 in 72 pixels.
    assert_eq!(&pixels[(2 * 72 + 2) * 4..][..4], [255, 0, 0, 255]);
}

#[test]
fn text_and_search_say_where_words_stand() {
    let engine = engine();
    let (handle, _) = opened(&engine);
    let text = Value::Object(engine.text(SlideRequest { handle, slide: 256 }).unwrap());
    assert_eq!(text["shapes"][0]["lines"][0]["text"], "Find these Words");
    let search = |query: &str, match_case| {
        let request: SearchRequest = serde_json::from_value(json!({
            "handle": handle, "query": query, "options": { "matchCase": match_case }
        }))
        .unwrap();
        engine.search(request).unwrap()["matches"]
            .as_array()
            .unwrap()
            .len()
    };
    assert_eq!(search("words", false), 1);
    assert_eq!(search("words", true), 0);
}

#[test]
fn a_picture_asked_of_an_older_drawing_is_outdated() {
    let engine = engine();
    let (handle, _) = opened(&engine);
    let id = layers(&engine, handle)["layers"][0]["id"].as_u64().unwrap();
    engine
        .set_system_fonts(FontsRequest { paths: Vec::new() }, &[handle])
        .unwrap();
    let error = engine.render(render(handle, id, 1)).unwrap_err();
    assert_eq!(error.kind, "Outdated");
    assert_eq!(layers(&engine, handle)["layers"][0]["revision"], 2);
    engine.render(render(handle, id, 2)).unwrap();
}

#[test]
fn a_closed_deck_is_gone() {
    let engine = engine();
    let (handle, _) = opened(&engine);
    assert_eq!(engine.close(HandleRequest { handle })["closed"], true);
    let error = engine
        .slide(SlideRequest { handle, slide: 256 })
        .unwrap_err();
    assert_eq!(error.kind, "UnknownHandle");
}

fn request<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).unwrap()
}

/// A place in the text box, shape 3.
fn range(handle: i64, from: usize, to: usize) -> Value {
    let place = |offset| json!({ "paragraph": 0, "offset": offset });
    json!({
        "handle": handle,
        "range": { "target": { "slide": 256, "shape": 3 }, "from": place(from), "to": place(to) },
    })
}

#[test]
fn an_edit_answers_the_layer_to_render_again_and_counts_places_in_utf_16() {
    let engine = engine();
    let (handle, _) = opened(&engine);
    let before = layers(&engine, handle);
    let ids: Vec<u64> = before["layers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["id"].as_u64().unwrap())
        .collect();
    let mut edit = range(handle, 0, 0);
    let insert = |mut at: Value, text: &str| {
        let range = at.as_object_mut().unwrap().remove("range").unwrap();
        json!({ "type": "insertText", "range": range, "text": text })
    };
    // One emoji is two UTF-16 units: the caret after it is at 2.
    edit = json!({ "handle": handle, "edits": [insert(edit, "\u{1F600}")] });
    let made = engine.edit(request(edit)).unwrap();
    assert_eq!(made["caret"]["offset"], json!(2));
    assert_eq!(made["layers"].as_array().unwrap().len(), 1);
    assert_eq!(made["layers"][0]["layer"], json!(ids[1]));
    assert_eq!(made["modified"], json!(true));
    let revision = made["layers"][0]["revision"].as_u64().unwrap();
    assert!(revision > 1);
    assert!(engine.render(render(handle, ids[0], 1)).is_ok());
    let outdated = engine.render(render(handle, ids[1], 1)).unwrap_err();
    assert_eq!(outdated.kind, "Outdated");
    assert!(engine.render(render(handle, ids[1], revision)).is_ok());

    let caret = engine.caret(request(json!({
        "handle": handle,
        "target": { "slide": 256, "shape": 3 },
        "at": { "paragraph": 0, "offset": 2 },
    })));
    assert!(caret.unwrap()["top"][0].as_f64().unwrap() > 107.2);
    // An offset inside the emoji's pair is no place.
    let inside = engine.selection(request(range(handle, 0, 1))).unwrap_err();
    assert_eq!(inside.kind, "BadPosition");

    let found = engine
        .find(request(json!({ "handle": handle, "query": "these" })))
        .unwrap();
    assert_eq!(found["matches"][0]["from"]["offset"], json!(7));
    let undone = engine.undo(HandleRequest { handle }).unwrap();
    assert_eq!(undone["modified"], json!(false));
}

#[test]
fn edits_given_together_are_all_made_or_none() {
    let engine = engine();
    let (handle, _) = opened(&engine);
    let target = json!({ "slide": 256, "shape": 3 });
    let split = json!({ "type": "splitParagraph", "target": target, "at": { "paragraph": 0, "offset": 4 } });
    let bad = json!({ "type": "joinParagraph", "target": target, "paragraph": 9 });
    let paragraphs = |engine: &Engine| {
        engine
            .paragraphs(request(json!({ "handle": handle, "target": target })))
            .unwrap()["paragraphs"]
            .clone()
    };
    let refused = engine.edit(request(json!({ "handle": handle, "edits": [split, bad] })));
    assert_eq!(refused.unwrap_err().kind, "BadPosition");
    assert_eq!(paragraphs(&engine), json!(["Find these Words"]));
    let made = engine
        .edit(request(
            json!({ "handle": handle, "edits": [split, split], "name": "twice" }),
        ))
        .unwrap();
    assert_eq!(made["undo"], json!("twice"));
    engine.undo(HandleRequest { handle }).unwrap();
    assert_eq!(paragraphs(&engine), json!(["Find these Words"]));
}

fn edit(engine: &Engine, handle: i64, one: Value) -> Value {
    let made = engine.edit(request(json!({ "handle": handle, "edits": [one] })));
    Value::Object(made.unwrap())
}

#[test]
fn an_object_edit_moves_it_and_names_the_layer() {
    let engine = engine();
    let (handle, _) = opened(&engine);
    let moved = edit(
        &engine,
        handle,
        json!({ "type": "object", "slide": 256, "op": { "type": "move", "shapes": [2], "by": [5.0, 0.0] } }),
    );
    assert_eq!(moved["layers"][0]["slide"], 256);
    assert_eq!(layers(&engine, handle)["layers"][0]["rect"][0], 15.0);
}

#[test]
fn a_slide_changed_as_a_whole_makes_older_drawings_outdated() {
    let engine = engine();
    let (handle, _) = opened(&engine);
    let first = layers(&engine, handle)["layers"][0].clone();
    let (id, revision) = (
        first["id"].as_u64().unwrap(),
        first["revision"].as_u64().unwrap(),
    );
    let made = edit(
        &engine,
        handle,
        json!({ "type": "slides", "op": { "type": "setBackground", "slides": [256], "fill": { "solid": { "colour": { "rgb": "00FF00" }, "transparency": 0.0 } } } }),
    );
    assert_eq!(made["redrawn"], json!([256]));
    assert!(engine.render(render(handle, id, revision)).is_err());
    let now = layers(&engine, handle)["layers"][0]["revision"]
        .as_u64()
        .unwrap();
    assert!(engine.render(render(handle, id, now)).is_ok());
}

#[test]
fn slides_and_objects_copied_in_one_deck_paste_into_another() {
    let engine = engine();
    let (from, _) = opened(&engine);
    let (into, _) = opened(&engine);
    engine
        .copy(request(
            json!({ "handle": from, "slide": 256, "shapes": [2] }),
        ))
        .unwrap();
    let pasted = edit(&engine, into, json!({ "type": "paste", "slide": 256 }));
    assert_eq!(pasted["shapes"].as_array().unwrap().len(), 1);
    engine
        .copy(request(json!({ "handle": from, "slides": [256] })))
        .unwrap();
    let pasted = edit(
        &engine,
        into,
        json!({ "type": "pasteSlides", "at": 1, "look": "target" }),
    );
    assert_eq!(pasted["slides"].as_array().unwrap().len(), 2);
}

#[test]
fn a_new_deck_lists_its_layouts_takes_a_picture_and_saves() {
    let engine = engine();
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("new.pptx");
    let theme = engine.themes()["themes"][0]["name"].clone();
    engine
        .new_deck(request(
            json!({ "theme": theme, "width": 960.0, "height": 540.0, "path": path }),
        ))
        .unwrap();
    let opened = engine
        .open(OpenRequest {
            path: path.clone(),
            job: None,
            date_format: None,
            password: None,
        })
        .unwrap();
    let handle = opened["handle"].as_i64().unwrap();
    let layouts = engine.layouts(HandleRequest { handle }).unwrap();
    assert_eq!(layouts["layouts"].as_array().unwrap().len(), 11);
    let picture = folder.path().join("dot.png");
    image::RgbaImage::new(2, 2).save(&picture).unwrap();
    let made = engine
        .insert_picture(request(
            json!({ "handle": handle, "slide": 256, "path": picture, "at": [10.0, 10.0, 20.0, 20.0] }),
        ))
        .unwrap();
    assert_eq!(made["modified"], true);
    let guides = engine
        .guides(request(
            json!({ "handle": handle, "slide": 256, "moving": [] }),
        ))
        .unwrap();
    assert!(!guides["guides"].as_array().unwrap().is_empty());
    let saved = engine.save(request(json!({ "handle": handle }))).unwrap();
    assert_eq!(
        (&saved["saved"], &saved["modified"]),
        (&json!(true), &json!(false))
    );
    // A file in the way is kept.
    let copy = engine.save(request(
        json!({ "handle": handle, "path": path, "copy": true }),
    ));
    assert!(copy.is_err());
}

#[test]
fn a_slide_is_marked_in_each_texts_own_language() {
    let engine = engine();
    let runs =
        |lang: &str, text: &str| format!(r#"<a:r><a:rPr lang="{lang}"/><a:t>{text}</a:t></a:r>"#);
    let body = format!(
        "<p:txBody><a:bodyPr/><a:p>{}{}{}</a:p></p:txBody>",
        runs("en-US", "\u{1F600} color colour "),
        runs("en-GB", "colour col"),
        runs("en-GB", "or"),
    );
    let german = format!(
        "<p:txBody><a:bodyPr/><a:p>{}</a:p></p:txBody>",
        runs("de-DE", "Wort"),
    );
    let one =
        shape(2, "", &xfrm(10, 10, 600, 50), "").replace("</p:sp>", &format!("{body}</p:sp>"));
    let two =
        shape(3, "", &xfrm(10, 100, 600, 50), "").replace("</p:sp>", &format!("{german}</p:sp>"));
    let builder = Builder::new(vec![Slide::with(&format!("{one}{two}"))]);
    let fields = engine
        .open(OpenRequest {
            path: builder.file(),
            job: None,
            date_format: None,
            password: None,
        })
        .unwrap();
    let handle = fields["handle"].as_i64().unwrap();
    let speller = Speller::new(vec![DictionarySource::Bundled], UserWords::default());
    let marked = engine
        .spelling(
            request(json!({ "handle": handle, "slide": 256, "language": "en-US" })),
            &speller,
        )
        .unwrap();
    let marks = marked["marks"].as_array().unwrap();
    let words: Vec<(&str, u64, &str)> = marks
        .iter()
        .map(|m| {
            (
                m["word"].as_str().unwrap(),
                m["from"]["offset"].as_u64().unwrap(),
                m["language"].as_str().unwrap(),
            )
        })
        .collect();
    // The emoji is two UTF-16 units. "colour" is wrong only in American
    // text, "color" only in British, and the word split over two runs is one.
    assert_eq!(words, [("colour", 9, "en-US"), ("color", 23, "en-GB")]);
    assert_eq!(marks[0]["target"]["shape"], json!(2));
    assert_eq!(marked["missing"], json!(["de-DE"]));
}

#[test]
fn layers_carets_and_styles_say_where_they_belong() {
    let engine = engine();
    let (handle, _) = opened(&engine);
    let slide = layers(&engine, handle);
    let layer = &slide["layers"][0];
    assert_eq!(layer["origin"], "slide");
    assert_eq!(
        layer["id"].as_u64().unwrap() & 0xffff_ffff,
        layer["shape"].as_u64().unwrap()
    );
    let caret = engine
        .caret(request(serde_json::json!({
            "handle": handle,
            "target": { "slide": 256, "shape": 3 },
            "at": { "paragraph": 0, "offset": 0 },
        })))
        .unwrap();
    assert_eq!(caret["layer"], slide["layers"][1]["id"]);
    let link = serde_json::json!({ "url": "https://example.org/" });
    edit(
        &engine,
        handle,
        serde_json::json!({ "type": "setLink", "range": range(handle, 0, 2)["range"], "link": link }),
    );
    let style = engine
        .selection_style(request(serde_json::json!({
            "handle": handle, "range": range(handle, 1, 1)["range"],
        })))
        .unwrap();
    assert_eq!(style["link"], link);
    assert_eq!(style["baseline"], serde_json::json!(0.0));
    let stops = json!([{ "position": 72.0, "align": "decimal" }]);
    edit(
        &engine,
        handle,
        json!({ "type": "setParagraphStyle", "range": range(handle, 1, 1)["range"], "change": { "tabs": stops } }),
    );
    let style = engine
        .selection_style(request(serde_json::json!({
            "handle": handle, "range": range(handle, 1, 1)["range"],
        })))
        .unwrap();
    assert_eq!(style["tabs"], stops);
    assert_eq!(
        (&style["highlight"], &style["caps"], &style["rtl"]),
        (&json!("none"), &json!("none"), &json!("off"))
    );
    edit(
        &engine,
        handle,
        json!({ "type": "setRunStyle", "range": range(handle, 0, 2)["range"],
            "style": { "highlight": { "rgb": "FFFF00" }, "caps": "small", "spacing": 2.0 } }),
    );
    edit(
        &engine,
        handle,
        json!({ "type": "setParagraphStyle", "range": range(handle, 1, 1)["range"],
            "change": { "rtl": true, "line": { "percent": 150.0 }, "before": { "points": 6.0 } } }),
    );
    let style = engine
        .selection_style(request(json!({
            "handle": handle, "range": range(handle, 0, 2)["range"],
        })))
        .unwrap();
    assert_eq!(style["highlight"], json!({ "rgb": "FFFF00" }));
    assert_eq!(style["caps"], "small");
    assert_eq!(style["spacing"], 2.0);
    assert_eq!(style["rtl"], "on");
    assert_eq!(style["line"], json!({ "percent": 150.0 }));
    assert_eq!(style["before"], json!({ "points": 6.0 }));
    assert_eq!(style["after"], json!({ "points": 0.0 }));
}

#[test]
fn objects_and_what_one_shows_are_asked_for() {
    let engine = engine();
    let (handle, _) = opened(&engine);
    let listed = engine.objects(SlideRequest { handle, slide: 256 }).unwrap();
    assert_eq!(
        listed["objects"][1],
        json!({ "shape": 3, "kind": "shape", "name": "Shape 3", "hidden": false, "group": null })
    );
    let found = engine
        .object_details(request(
            json!({ "handle": handle, "slide": 256, "shape": 2 }),
        ))
        .unwrap();
    assert_eq!(found["fill"]["paint"]["kind"], "solid");
    assert_eq!(found["fill"]["paint"]["colour"]["rgb"], 0xFF_0000);
    assert_eq!(found["textBox"]["anchor"], "top");
    assert_eq!(found["bounds"]["width"], 20.0);
}

#[test]
fn an_equation_is_typed_in_and_read_back() {
    let engine = engine();
    let (handle, _) = opened(&engine);
    let target = json!({ "slide": 256, "shape": 3 });
    let put = json!({ "type": "insertEquation", "target": target,
        "at": { "paragraph": 0, "offset": 0 }, "linear": "a/b", "display": false });
    engine
        .edit(request(json!({ "handle": handle, "edits": [put] })))
        .unwrap();
    let read = engine
        .paragraphs(request(json!({ "handle": handle, "target": target })))
        .unwrap();
    assert_eq!(
        read["equations"],
        json!([{ "paragraph": 0, "offset": 0, "linear": "a/b", "display": false }])
    );
}

#[test]
fn a_comment_is_added_and_listed_without_drawing_anything_again() {
    let engine = engine();
    let (handle, _) = opened(&engine);
    let made = edit(
        &engine,
        handle,
        json!({ "type": "comment", "slide": 256, "op": { "type": "add", "author": "Ann Lee", "text": "Wider?" } }),
    );
    assert_eq!(made["comments"], json!([256]));
    assert_eq!(made["redrawn"], json!([]));
    assert_eq!(made["layers"], json!([]));
    let listed = engine
        .comments(SlideRequest { handle, slide: 256 })
        .unwrap();
    assert_eq!(listed["kind"], "modern");
    assert_eq!(listed["comments"][0]["author"], "Ann Lee");
    assert_eq!(listed["comments"][0]["initials"], "AL");
    assert_eq!(listed["comments"][0]["text"], "Wider?");
    assert_eq!(listed["comments"][0]["resolved"], false);
}

#[test]
fn a_footer_applied_to_all_is_told_back() {
    let engine = engine();
    let held = |id: u32, kind: &str, y: i64| {
        shape(
            id,
            &format!("<p:ph type=\"{kind}\" sz=\"quarter\" idx=\"{id}\"/>"),
            &xfrm(10, y, 200, 20),
            "",
        )
    };
    let mut builder = Builder::new(vec![Slide::with("")]);
    builder.layout = held(11, "ftr", 500) + &held(12, "sldNum", 520);
    let fields = engine
        .open(OpenRequest {
            path: builder.file(),
            job: None,
            date_format: None,
            password: None,
        })
        .unwrap();
    let handle = fields["handle"].as_i64().unwrap();
    let made = edit(
        &engine,
        handle,
        json!({ "type": "slides", "op": {
            "type": "setHeaderFooter",
            "settings": { "footer": "Physics", "number": true },
        } }),
    );
    assert_eq!(made["slides"], Value::Null, "the list of slides stands");
    let told = engine
        .header_footer(SlideRequest { handle, slide: 256 })
        .unwrap();
    assert_eq!(told["slide"]["footer"], "Physics");
    assert_eq!(told["slide"]["number"], true);
    assert_eq!(told["notes"]["number"], false);
}

#[test]
fn a_theme_colour_changes_and_the_pages_over_it_are_told() {
    let engine = engine();
    let (handle, _) = opened(&engine);
    let listed = engine.design(HandleRequest { handle }).unwrap();
    let master = listed["masters"][0]["page"].as_u64().unwrap();
    let layout = listed["masters"][0]["layouts"][0]["page"].as_u64().unwrap();
    let made = edit(
        &engine,
        handle,
        json!({ "type": "design", "op": {
            "type": "setColours", "master": master, "colours": { "accent1": "010203" },
        } }),
    );
    assert_eq!(made["design"], true);
    let redrawn = made["redrawn"].as_array().unwrap();
    for page in [256, layout, master] {
        assert!(redrawn.contains(&json!(page)), "{page} in {redrawn:?}");
    }
    let page = engine
        .slide(SlideRequest {
            handle,
            slide: u32::try_from(layout).unwrap(),
        })
        .unwrap();
    assert!(page["background"].is_object());
    assert_eq!(page["notes"], "");
}

#[test]
fn a_part_of_a_shape_is_rendered_alone() {
    let engine = engine();
    let labelled = shape(2, "", &format!("{}{RED}", xfrm(10, 10, 200, 100)), "Word");
    let builder = Builder::new(vec![Slide::with(&labelled)]);
    let fields = engine
        .open(OpenRequest {
            path: builder.file(),
            job: None,
            date_format: None,
            password: None,
        })
        .unwrap();
    let handle = fields["handle"].as_i64().unwrap();
    let id = layers(&engine, handle)["layers"][0]["id"].as_u64().unwrap();
    let red = |part: Value| {
        let mut request = render(handle, id, 1);
        request.part = serde_json::from_value(part).unwrap();
        let (_, pixels) = engine.render(request).unwrap();
        pixels.chunks(4).filter(|p| *p == [255, 0, 0, 255]).count()
    };
    let background = red(json!({ "type": "background" }));
    let text = red(json!({ "type": "paragraphs", "from": 0, "to": 0 }));
    assert!(background > 0);
    assert_eq!(text, 0);
}

/// A protected deck asks for its password, tells a wrong one, and the password
/// is set and removed on the open deck.
#[test]
fn a_password_is_asked_for_set_and_removed() {
    let engine = engine();
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("locked.pptx");
    let open = |password: Option<&str>| {
        engine.open(OpenRequest {
            path: path.clone(),
            job: None,
            date_format: None,
            password: password.map(str::to_owned),
        })
    };
    let save = |handle: i64, to: Option<PathBuf>| {
        engine
            .save(SaveRequest {
                handle,
                path: to,
                copy: false,
                replace: true,
                accepted: Vec::new(),
            })
            .unwrap()
    };
    let protect = |handle: i64, password: Option<&str>| {
        engine
            .set_password(PasswordRequest {
                handle,
                password: password.map(str::to_owned),
            })
            .unwrap()
    };

    let (handle, fields) = opened(&engine);
    assert_eq!(fields["protected"], false);
    let set = protect(handle, Some("moss"));
    assert_eq!(
        (&set["protected"], &set["modified"]),
        (&json!(true), &json!(true))
    );
    save(handle, Some(path.clone()));

    assert_eq!(open(None).unwrap_err().kind, "PasswordNeeded");
    let wrong = open(Some("fern")).unwrap_err();
    assert_eq!(wrong.kind, "WrongPassword");
    assert!(!wrong.message.contains("fern"), "{}", wrong.message);
    let held = open(Some("moss")).unwrap();
    assert_eq!(held["protected"], true);
    let handle = held["handle"].as_i64().unwrap();
    let removed = protect(handle, None);
    assert_eq!(
        (&removed["protected"], &removed["modified"]),
        (&json!(false), &json!(true))
    );
    save(handle, None);
    assert_eq!(open(None).unwrap()["protected"], false);

    let mut bytes = std::fs::read(&path).unwrap();
    bytes.truncate(100);
    bytes[..8].copy_from_slice(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]);
    std::fs::write(&path, bytes).unwrap();
    assert_eq!(open(Some("moss")).unwrap_err().kind, "Package");
}

#[test]
fn an_export_is_written_beside_the_deck_and_replaces_nothing_unasked() {
    let engine = engine();
    let (handle, _) = opened(&engine);
    let folder = tempfile::tempdir().unwrap();
    let pdf = folder.path().join("deck.pdf");
    let to = |path: &PathBuf, replace: bool| {
        engine.export_pdf(request(json!({
            "handle": handle, "path": path, "replace": replace,
            "layout": "handouts", "perPage": 3, "paper": "letter",
        })))
    };
    to(&pdf, false).unwrap();
    assert!(std::fs::read(&pdf).unwrap().starts_with(b"%PDF-"));
    std::fs::write(&pdf, b"mine").unwrap();
    assert_eq!(to(&pdf, false).unwrap_err().kind, "Exists");
    assert_eq!(std::fs::read(&pdf).unwrap(), b"mine");
    to(&pdf, true).unwrap();
    assert!(std::fs::read(&pdf).unwrap().starts_with(b"%PDF-"));
    // A name that could be a document's is not written over.
    let deck = folder.path().join("deck.pptx");
    assert!(to(&deck, true).is_err());
    assert!(!deck.exists());

    let picture = folder.path().join("slide.JPG");
    engine
        .export_picture(request(json!({
            "handle": handle, "slide": 256, "path": picture, "width": 320,
        })))
        .unwrap();
    assert_eq!(&std::fs::read(&picture).unwrap()[..3], [0xFF, 0xD8, 0xFF]);
}

#[test]
fn shapes_slides_and_bullets_take_a_picture_file() {
    let engine = engine();
    let (handle, _) = opened(&engine);
    let folder = tempfile::tempdir().unwrap();
    let picture = folder.path().join("dot.png");
    image::RgbaImage::new(2, 2).save(&picture).unwrap();
    let filled = engine
        .picture_fill(request(
            json!({ "handle": handle, "slide": 256, "shapes": [2], "path": picture }),
        ))
        .unwrap();
    assert_eq!(filled["modified"], true);
    let found = engine
        .object_details(request(
            json!({ "handle": handle, "slide": 256, "shape": 2 }),
        ))
        .unwrap();
    assert_eq!(found["fill"]["paint"]["kind"], "picture", "{found:?}");
    let behind = engine
        .picture_fill(request(
            json!({ "handle": handle, "slide": 256, "shapes": [], "path": picture, "tile": true }),
        ))
        .unwrap();
    assert_eq!(behind["modified"], true);
    let range = json!({
        "target": { "slide": 256, "shape": 3 },
        "from": { "paragraph": 0, "offset": 0 },
        "to": { "paragraph": 0, "offset": 0 },
    });
    engine
        .picture_bullet(request(
            json!({ "handle": handle, "range": range, "path": picture }),
        ))
        .unwrap();
    let style = engine
        .selection_style(request(json!({ "handle": handle, "range": range })))
        .unwrap();
    assert_eq!(style["bullet"], "on", "{style:?}");
    let missing = engine.picture_fill(request(json!({
        "handle": handle, "slide": 256, "shapes": [2], "path": folder.path().join("none.png"),
    })));
    assert!(missing.is_err());
}

#[test]
fn an_embedded_file_is_described_and_saved_out() {
    let engine = engine();
    let mut slide = Slide::with(
        "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"2\" name=\"Object\"/><p:cNvGraphicFramePr/><p:nvPr/>\
         </p:nvGraphicFramePr><p:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"1270000\" cy=\"1270000\"/></p:xfrm>\
         <a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/presentationml/2006/ole\">\
         <p:oleObj progId=\"Excel.Sheet.12\" r:id=\"rId2\"><p:embed/></p:oleObj></a:graphicData></a:graphic>\
         </p:graphicFrame>",
    );
    slide.rels.push((
        "rId2".to_owned(),
        "package".to_owned(),
        "../embeddings/sheet.xlsx".to_owned(),
    ));
    let mut builder = Builder::new(vec![slide]);
    builder.parts = vec![("ppt/embeddings/sheet.xlsx".to_owned(), b"PK sheet".to_vec())];
    let fields = engine
        .open(OpenRequest {
            path: builder.file(),
            job: None,
            date_format: None,
            password: None,
        })
        .unwrap();
    let handle = fields["handle"].as_i64().unwrap();
    let found = engine
        .embedded_file(request(
            json!({ "handle": handle, "slide": 256, "shape": 2 }),
        ))
        .unwrap();
    assert_eq!(found["name"], "sheet.xlsx");
    assert_eq!(found["program"], "Excel.Sheet.12");
    assert_eq!(found["size"], 8);
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("out.xlsx");
    let ask = json!({ "handle": handle, "slide": 256, "shape": 2, "path": path });
    engine.save_embedded(request(ask.clone())).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"PK sheet");
    let again = engine.save_embedded(request(ask)).unwrap_err();
    assert_eq!(again.kind, "Exists");
}

#[test]
fn a_master_takes_the_theme_of_a_file_named_as_a_path() {
    let engine = engine();
    let (handle, _) = opened(&engine);
    let folder = tempfile::tempdir().unwrap();
    let source = folder.path().join("theme.pptx");
    let theme = engine.themes()["themes"][1]["name"].clone();
    engine
        .new_deck(request(
            json!({ "theme": theme, "width": 960.0, "height": 540.0, "path": source }),
        ))
        .unwrap();
    let master = engine.design(HandleRequest { handle }).unwrap()["masters"][0]["page"].clone();
    let applied = engine
        .apply_theme_file(request(
            json!({ "handle": handle, "master": master, "path": source }),
        ))
        .unwrap();
    assert_eq!(applied["modified"], true);
    let design = engine.design(HandleRequest { handle }).unwrap();
    assert_eq!(design["masters"][0]["name"], theme);
}

#[test]
fn a_deck_opens_with_its_sections() {
    let engine = engine();
    let (handle, fields) = opened(&engine);
    assert_eq!(fields["sections"], json!([]));
    edit(
        &engine,
        handle,
        json!({ "type": "slides", "op": { "type": "setSection", "at": 256, "name": "Start" } }),
    );
    let folder = tempfile::tempdir().unwrap();
    let saved = folder.path().join("sections.pptx");
    engine
        .save(request(json!({ "handle": handle, "path": saved })))
        .unwrap();
    let again = engine.open(request(json!({ "path": saved }))).unwrap();
    assert_eq!(
        again["sections"],
        json!([{ "name": "Start", "slides": [256] }])
    );
}

#[test]
fn a_layer_is_rendered_with_the_emphasis_a_frame_gives() {
    let engine = engine();
    let (handle, _) = opened(&engine);
    let layer = layers(&engine, handle)["layers"][0].clone();
    let shot = |emphasis: Value| {
        let mut request = render(
            handle,
            layer["id"].as_u64().unwrap(),
            layer["revision"].as_u64().unwrap(),
        );
        request.emphasis = serde_json::from_value(emphasis).unwrap();
        let (_, pixels) = engine.render(request).unwrap();
        pixels[pixels.len() / 2..][..4].to_vec()
    };
    assert_eq!(shot(Value::Null), [255, 0, 0, 255]);
    // As a frame's piece carries them.
    let blue = json!({
        "tints": [{ "attribute": "fillcolor", "from": null, "to": [0, 0, 255, 255],
            "shift": [0.0, 0.0, 0.0], "progress": 1.0 }],
        "styles": {},
    });
    assert_eq!(shot(blue), [0, 0, 255, 255]);
}
