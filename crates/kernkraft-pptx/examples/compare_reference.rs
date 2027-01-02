// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Compares Kern's drawing of decks with PowerPoint's: where lines break,
//! how far they stand from PowerPoint's, how the pictures of the slides
//! differ and which fonts were replaced.
//!
//! `compare_reference <reference folder> <table file> [picture folder]`
//!
//! With a picture folder, Kern's own picture of each compared slide is
//! written there.
//!
//! The folder holds each deck with `text.json` (PowerPoint's lines, in
//! points), `info.json` (fonts) and `slides/NNN.png`, either beside the
//! deck or in a folder of the deck's name.

#![allow(clippy::unwrap_used, clippy::print_stderr)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use kernkraft_drawing::{turn_of, turned, Frame};
use kernkraft_fs::NoProgress;
use kernkraft_pptx::{Deck, Layer, OpenOptions, Origin, SlideDrawing, SlideId, TextLine};
use kernkraft_scene::{LayerId, Painter, PainterOptions, Pixels, Rect, Step};
use serde_json::Value;

/// Fonts whose stand-ins have the same letter widths.
const SAME_WIDTHS: [&str; 7] = [
    "calibri",
    "calibri light",
    "cambria",
    "arial",
    "times new roman",
    "courier new",
    "cambria math",
];
/// The width PowerPoint's slide pictures were exported at.
const PICTURE_WIDTH: f64 = 1920.0;
/// A channel difference of more than this counts a pixel as different.
const FAR: u8 = 32;

#[derive(Default)]
struct Tally {
    /// PowerPoint's lines in shapes whose fonts have known widths.
    lines: usize,
    matched: usize,
    other_lines: usize,
    other_matched: usize,
    offsets: Vec<f64>,
    pictures: Vec<(f64, f64)>,
    replaced: Vec<String>,
}

impl Tally {
    fn add(&mut self, other: &Tally) {
        self.lines += other.lines;
        self.matched += other.matched;
        self.other_lines += other.other_lines;
        self.other_matched += other.other_matched;
        self.offsets.extend(&other.offsets);
        self.pictures.extend(&other.pictures);
    }

    fn row(&self, name: &str) -> String {
        let share = |n: usize, of: usize| {
            if of == 0 {
                "-".to_owned()
            } else {
                format!("{:.1}% of {of}", 100.0 * n as f64 / of as f64)
            }
        };
        let mut offsets = self.offsets.clone();
        offsets.sort_by(f64::total_cmp);
        let median = offsets.get(offsets.len() / 2).copied().unwrap_or(0.0);
        let largest = offsets.last().copied().unwrap_or(0.0);
        let count = self.pictures.len().max(1) as f64;
        let mean: f64 = self.pictures.iter().map(|p| p.0).sum::<f64>() / count;
        let far: f64 = self.pictures.iter().map(|p| p.1).sum::<f64>() / count;
        format!(
            "| {name} | {} | {} | {median:.2} | {largest:.1} | {mean:.2} | {far:.2}% | {} |",
            share(self.matched, self.lines),
            share(self.other_matched, self.other_lines),
            self.replaced.join(", ")
        )
    }
}

/// A line as both sides are compared: without its end marks and trailing
/// spaces.
fn trimmed(text: &str) -> String {
    text.replace(['\r', '\u{b}', '\n'], "")
        .trim_end()
        .to_owned()
}

/// The pairs of the longest run of equal strings, in order.
fn common(a: &[String], b: &[String]) -> Vec<(usize, usize)> {
    let mut most = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            most[i][j] = if a[i] == b[j] {
                most[i + 1][j + 1] + 1
            } else {
                most[i + 1][j].max(most[i][j + 1])
            };
        }
    }
    let (mut i, mut j, mut pairs) = (0, 0, Vec::new());
    while i < a.len() && j < b.len() {
        if a[i] == b[j] {
            pairs.push((i, j));
            i += 1;
            j += 1;
        } else if most[i + 1][j] >= most[i][j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    pairs
}

fn json(path: &Path) -> Option<Value> {
    let text = fs::read_to_string(path).ok()?;
    serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()
}

/// The fonts a deck embeds, lower cased.
fn embedded(info: Option<&Value>) -> Vec<String> {
    info.and_then(|i| i["fonts"].as_array())
        .into_iter()
        .flatten()
        .filter(|f| f["embedded"] == true)
        .filter_map(|f| f["name"].as_str().map(str::to_lowercase))
        .collect()
}

fn known_widths(shape: &Value, embedded: &[String]) -> bool {
    shape["runs"].as_array().is_some_and(|runs| {
        runs.iter().all(|r| {
            r["font"].as_str().is_some_and(|f| {
                let f = f.to_lowercase();
                SAME_WIDTHS.contains(&f.as_str()) || embedded.contains(&f)
            })
        })
    })
}

fn compare_text(
    drawing: &SlideDrawing,
    shapes: &[&Value],
    embedded: &[String],
    misses: &mut Vec<String>,
    tally: &mut Tally,
) {
    for shape in shapes {
        let cell = shape.get("cell").and_then(|c| {
            Some((
                c["row"].as_u64()? as usize - 1,
                c["column"].as_u64()? as usize - 1,
            ))
        });
        // A diagram's parts have no ids of their own here: they are taken
        // with their frame.
        let id = shape["id"]
            .as_u64()
            .or_else(|| shape["parentId"].as_u64())
            .unwrap_or(0) as u32;
        let ours: Vec<&TextLine> = drawing
            .texts
            .iter()
            .filter(|t| t.origin == Origin::Slide && t.shape == id && t.cell == cell)
            .flat_map(|t| &t.lines)
            .filter(|l| !trimmed(&l.text).is_empty())
            .collect();
        let theirs: Vec<&Value> = shape["lines"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|l| l["text"].as_str().is_some_and(|t| !trimmed(t).is_empty()))
            .collect();
        let a: Vec<String> = theirs
            .iter()
            .map(|l| trimmed(l["text"].as_str().unwrap_or_default()))
            .collect();
        let b: Vec<String> = ours.iter().map(|l| trimmed(&l.text)).collect();
        let pairs = common(&a, &b);
        if known_widths(shape, embedded) {
            tally.lines += a.len();
            tally.matched += pairs.len();
            if pairs.len() < a.len() {
                misses.push(format!(
                    "slide {} shape {id} {cell:?}: PowerPoint {a:?} Kern {b:?}",
                    shape["slide"]
                ));
            }
        } else {
            tally.other_lines += a.len();
            tally.other_matched += pairs.len();
        }
        // PowerPoint places a cell's text within its cell, and the text of a
        // diagram's part within the diagram.
        let within = if let Some(c) = shape.get("cell") {
            (c["left"].as_f64(), c["top"].as_f64())
        } else if shape["id"].is_null() {
            let frame = drawing
                .layers
                .iter()
                .find(|l| l.origin == Origin::Slide && l.shape == id);
            (frame.map(|l| l.rect.x), frame.map(|l| l.rect.y))
        } else {
            (None, None)
        };
        let (left, top) = (within.0.unwrap_or(0.0), within.1.unwrap_or(0.0));
        if shape["rotation"].as_f64() == Some(0.0) {
            for (i, j) in pairs {
                let at = |name| theirs[i][name].as_f64();
                if let (Some(x), Some(y)) = (at("boundLeft"), at("boundTop")) {
                    let r = ours[j].rect;
                    let (x, y) = (x + left, y + top);
                    let far = (r.x - x).hypot(r.y - y);
                    if far > 40.0 {
                        misses.push(format!("offset slide {} shape {id} {cell:?} {:?}: ({x:.0},{y:.0}) ours ({:.0},{:.0})", shape["slide"], ours[j].text, r.x, r.y));
                    }
                    tally.offsets.push(far);
                }
            }
        }
    }
}

/// The slide painted whole, each layer turned where it stands.
fn paint(painter: &mut Painter, layers: &[Layer], width: f64, height: f64) -> Option<Pixels> {
    let mut steps: Vec<Step> = Vec::new();
    for layer in layers {
        let turn = turn_of(&Frame {
            rect: layer.rect,
            rotation: layer.rotation,
            flip_horizontal: layer.flip_horizontal,
            flip_vertical: layer.flip_vertical,
        });
        steps.extend(turned(layer.scene.steps.clone(), &turn));
    }
    let whole = kernkraft_scene::Layer::new(LayerId(0), steps).ok()?;
    let mut pixels = Pixels::default();
    let area = Rect {
        x: 0.0,
        y: 0.0,
        width,
        height,
    };
    painter
        .paint(
            &[whole],
            PICTURE_WIDTH / width,
            Some(area),
            &mut pixels,
            &NoProgress,
        )
        .ok()?;
    Some(pixels)
}

/// Our picture over white, at the size of PowerPoint's.
fn over_white(ours: &Pixels, (width, height): (u32, u32)) -> image::RgbImage {
    image::RgbImage::from_fn(width, height, |x, y| {
        let (ox, oy) = (i64::from(x) - ours.left, i64::from(y) - ours.top);
        if ox < 0 || oy < 0 || ox >= i64::from(ours.width) || oy >= i64::from(ours.height) {
            return image::Rgb([255; 3]);
        }
        let at = (oy as usize * ours.width as usize + ox as usize) * 4;
        let p = &ours.data[at..at + 4];
        let under = 255 - p[3];
        image::Rgb([0, 1, 2].map(|c| p[c].saturating_add(under)))
    })
}

/// The mean difference per channel and the share of pixels far apart,
/// against PowerPoint's picture.
fn difference(ours: &Pixels, theirs: &image::RgbImage) -> (f64, f64) {
    let (mut sum, mut far) = (0u64, 0u64);
    let ours = over_white(ours, theirs.dimensions());
    for (got, pixel) in ours.pixels().zip(theirs.pixels()) {
        let mut most = 0;
        for c in 0..3 {
            let d = got[c].abs_diff(pixel[c]);
            sum += u64::from(d);
            most = most.max(d);
        }
        far += u64::from(most > FAR);
    }
    let pixels = f64::from(theirs.width()) * f64::from(theirs.height());
    (sum as f64 / (3.0 * pixels), 100.0 * far as f64 / pixels)
}

fn decks(folder: &Path, found: &mut Vec<(PathBuf, PathBuf)>) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            decks(&path, found);
            continue;
        }
        if path.extension().is_none_or(|e| e != "pptx") {
            continue;
        }
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        let stem = stem.trim_end_matches("-converted");
        let beside = [folder.join(stem), folder.to_path_buf()]
            .into_iter()
            .find(|f| f.join("text.json").is_file());
        if let Some(beside) = beside {
            found.push((path, beside));
        }
    }
}

fn compare(
    path: &Path,
    beside: &Path,
    painter: &mut Painter,
    misses: &mut Vec<String>,
    dump: Option<&Path>,
) -> Result<Tally, kernkraft_pptx::PptxError> {
    let mut deck = Deck::open(path, &OpenOptions::default(), &NoProgress)?;
    let (width, height) = deck.size();
    let text = json(&beside.join("text.json")).unwrap_or_default();
    let embedded = embedded(json(&beside.join("info.json")).as_ref());
    let mut by_slide: BTreeMap<u64, Vec<&Value>> = BTreeMap::new();
    for shape in text["shapes"].as_array().into_iter().flatten() {
        if let Some(n) = shape["slide"].as_u64() {
            by_slide.entry(n).or_default().push(shape);
        }
    }
    let ids: Vec<SlideId> = deck.slides().map(|s| s.id).collect();
    let mut tally = Tally::default();
    for (n, id) in (1u64..).zip(ids) {
        let picture = beside.join(format!("slides/{n:03}.png"));
        let shapes = by_slide.get(&n);
        if shapes.is_none() && !picture.is_file() {
            continue;
        }
        let drawing = deck.layers(id)?;
        if let Some(shapes) = shapes {
            compare_text(&drawing, shapes, &embedded, misses, &mut tally);
        }
        if let Ok(theirs) = image::open(&picture) {
            if let Some(ours) = paint(painter, &drawing.layers, width, height) {
                let theirs = theirs.into_rgb8();
                if let Some(folder) = dump {
                    let name = path.file_stem().unwrap_or_default().to_string_lossy();
                    let name = folder.join(format!("{name}-{n:03}.png"));
                    if let Err(error) = over_white(&ours, theirs.dimensions()).save(&name) {
                        eprintln!("{}: {error}", name.display());
                    }
                }
                let found = difference(&ours, &theirs);
                misses.push(format!("picture slide {n}: {:.2} {:.2}%", found.0, found.1));
                tally.pictures.push(found);
            }
        }
    }
    tally.replaced = deck
        .replaced_fonts()
        .into_iter()
        .map(|r| format!("{} -> {}", r.family, r.by))
        .collect();
    tally.replaced.sort();
    tally.replaced.dedup();
    Ok(tally)
}

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let (Some(folder), Some(out)) = (args.next(), args.next()) else {
        eprintln!("usage: compare_reference <reference folder> <table file>");
        return ExitCode::FAILURE;
    };
    let folder = PathBuf::from(folder);
    let dump = args.next().map(PathBuf::from);
    let mut found = Vec::new();
    decks(&folder, &mut found);
    // The processor's painter: a state folder that cannot be written.
    let mut painter = Painter::new(PainterOptions {
        state_dir: PathBuf::from("/dev/null/painter"),
        cache_bytes: 256 << 20,
        allow_software_gpu: false,
    });
    let header = "| Deck | Lines as PowerPoint (known widths) | Lines, other fonts | Median offset pt | Largest offset pt | Picture mean diff | Pixels far | Fonts replaced |\n|---|---|---|---|---|---|---|---|";
    let mut table = vec![header.to_owned()];
    let mut details = Vec::new();
    let (mut real, mut made) = (Tally::default(), Tally::default());
    for (path, beside) in found {
        let name = path.strip_prefix(&folder).unwrap_or(&path);
        let name = name.display().to_string();
        let mut misses = Vec::new();
        match compare(&path, &beside, &mut painter, &mut misses, dump.as_deref()) {
            Ok(tally) => {
                table.push(tally.row(&name));
                // The made decks in Aptos show geometry and colour only:
                // their lines are compared from the Calibri copies.
                if name.starts_with("made/") {
                } else if name.starts_with("made") || name.starts_with("three") {
                    made.add(&tally);
                } else {
                    real.add(&tally);
                }
            }
            Err(error) => table.push(format!("| {name} | {error} |")),
        }
        details.push(format!("== {name}\n{}", misses.join("\n")));
        eprintln!("{name}");
    }
    table.push(real.row("**all real decks**"));
    table.push(made.row("**all made decks (Calibri)**"));
    let out = PathBuf::from(out);
    let written = fs::write(&out, table.join("\n") + "\n")
        .and_then(|()| fs::write(out.with_extension("details.txt"), details.join("\n") + "\n"));
    if let Err(error) = written {
        eprintln!("{}: {error}", out.display());
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
