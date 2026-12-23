// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

// A trial: the speed probe's slides painted by today's painter and by Skia,
// on the CPU and on the GPU, with the pixels read back. The slides are the
// probe's own code, unchanged. Built for a PC it measures a 2560x1440 screen
// against the desktop targets, built for Android a phone's.
//
//   cargo build --release && ./target/release/skia-trial
mod egl;
mod skia;

include!("scenes.rs");

use skia::{Skia, Text};

const BACKENDS: [(&str, &str); 5] = [
    (
        "today",
        "today's painter (tiny-skia, one thread), for comparison",
    ),
    (
        "cpu-paths",
        "Skia on the CPU, glyphs as kernkraft's outlines",
    ),
    ("cpu-font", "Skia on the CPU, Skia's own glyph drawing"),
    (
        "gpu-paths",
        "Skia on the GPU (GL), glyphs as kernkraft's outlines, pixels read back",
    ),
    (
        "gpu-font",
        "Skia on the GPU (GL), Skia's own glyph drawing, pixels read back",
    ),
];
/// Seconds between two painters, so that one does not start on a hot phone.
const REST: u64 = 30;
/// Whether this build is for a PC, which picks the screen and the targets.
const DESKTOP: bool = cfg!(not(target_os = "android"));
const SCREEN: (f64, f64) = if DESKTOP {
    (2560.0, 1440.0)
} else {
    (1080.0, 2340.0)
};

/// The target of this build's screen, from a phone and desktop pair.
fn aim(pair: (f64, f64)) -> f64 {
    if DESKTOP {
        pair.1
    } else {
        pair.0
    }
}

enum Painter {
    Today,
    Skia(Skia),
}

impl Painter {
    fn paint(&mut self, layer: &Layer, scale: f64, out: &mut Pixels) -> Outcome<()> {
        match self {
            Painter::Today => kernkraft_scene::paint(layer, scale, out, &NoProgress)?,
            Painter::Skia(s) => s.paint(std::slice::from_ref(layer), scale, out)?,
        }
        Ok(())
    }

    fn reset(&mut self) {
        if let Painter::Skia(s) = self {
            s.reset();
        }
    }
}

fn paint_all(p: &mut Painter, layers: &[Layer], scale: f64, out: &mut Pixels) -> Outcome<()> {
    for layer in layers {
        p.paint(layer, scale, out)?;
    }
    Ok(())
}

fn milliseconds(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

#[derive(Clone, Copy)]
struct Timed {
    median: f64,
    p95: f64,
}

fn summary(samples: &mut [f64]) -> Timed {
    samples.sort_by(f64::total_cmp);
    let at = |share: f64| {
        let rank = (share * samples.len() as f64).ceil() as usize;
        samples.get(rank.saturating_sub(1)).copied().unwrap_or(0.0)
    };
    Timed {
        median: at(0.5),
        p95: at(0.95),
    }
}

fn sampled(mut once: impl FnMut(usize) -> Outcome<f64>) -> Outcome<Timed> {
    let mut samples = Vec::new();
    let started = Instant::now();
    for i in 0..MOST {
        if i >= FEWEST && started.elapsed() >= BUDGET {
            break;
        }
        samples.push(once(i)?);
    }
    Ok(summary(&mut samples))
}

fn row(name: &str, timed: Timed, target: f64) {
    let verdict = if timed.p95 <= target { "ok" } else { "MISS" };
    println!(
        "{name:<44} {:>9.1} {:>9.1} {target:>8.0} {verdict}",
        timed.median, timed.p95
    );
    let _ = std::io::stdout().flush();
}

fn typed(p: &mut Painter, mut item: TextBox, scale: f64) -> Outcome<Timed> {
    let fonts = fonts();
    let mut out = Pixels::default();
    let base = item
        .paragraphs
        .last()
        .map(|p| p.runs[0].text.clone())
        .unwrap_or_default();
    p.paint(&box_layer(1, &item, &fonts)?, scale, &mut out)?;
    sampled(|i| {
        if let Some(last) = item.paragraphs.last_mut() {
            let letters = i % TYPED.len() + 1;
            last.runs[0].text = format!("{base} {}", &TYPED[..letters]);
        }
        let start = Instant::now();
        let set = layout(&item.paragraphs, &item.frame, &fonts)?;
        let layer = Layer::new(LayerId(1), box_steps(&item, &set, &fonts)?)?;
        p.paint(&layer, scale, &mut out)?;
        Ok(milliseconds(start))
    })
}

/// The ten changing objects of a Morph frame. With `together`, they are drawn
/// into one picture read back once, which only Skia does here.
fn morph(p: &mut Painter, scale: f64, together: bool) -> Outcome<Timed> {
    let fonts = fonts();
    let boxes = many_boxes();
    let mut out = Pixels::default();
    let mut samples = Vec::with_capacity(MORPH_FRAMES);
    for f in 0..MORPH_FRAMES {
        let t = f as f64 / (MORPH_FRAMES - 1) as f64;
        let start = Instant::now();
        let mut layers = Vec::with_capacity(MORPHED);
        for (n, item) in boxes.iter().step_by(boxes.len() / MORPHED).enumerate() {
            let grown = 1.0 + 0.6 * t;
            let origin = (item.origin.0 + 60.0 * t, item.origin.1 + 20.0 * t);
            let (width, height) = (item.frame.width * grown, item.frame.height * grown);
            let steps = if n % 2 == 0 {
                let area = Rect {
                    x: origin.0,
                    y: origin.1,
                    width,
                    height,
                };
                let colour = Rgba::opaque((60.0 + 180.0 * t) as u8, 110, (220.0 - 160.0 * t) as u8);
                let shape = vec![filled(Path::ellipse(area), Paint::Solid(colour))];
                vec![grouped(shape, vec![shadow()])]
            } else {
                let text = item.paragraphs.first().map(|p| p.runs[0].text.as_str());
                let morphed = TextBox {
                    frame: frame(width, height),
                    origin,
                    paragraphs: vec![paragraph(text.unwrap_or_default(), 12.0 * grown, false)],
                    fill: item.fill,
                    effects: false,
                };
                let set = layout(&morphed.paragraphs, &morphed.frame, &fonts)?;
                box_steps(&morphed, &set, &fonts)?
            };
            let layer = Layer::new(LayerId(n as u64), steps)?;
            if together {
                layers.push(layer);
            } else {
                p.paint(&layer, scale, &mut out)?;
            }
        }
        if let (true, Painter::Skia(s)) = (together, &mut *p) {
            s.paint(&layers, scale, &mut out)?;
        }
        samples.push(milliseconds(start));
    }
    Ok(summary(&mut samples))
}

/// A whole slide over white, as the screen would show it.
fn slide_picture(p: &mut Painter, layers: &[Layer], scale: f64) -> Outcome<(u32, u32, Vec<u8>)> {
    let (width, height) = ((SLIDE.0 * scale) as u32, (SLIDE.1 * scale) as u32);
    let mut screen = vec![255u8; (width * height * 4) as usize];
    let mut out = Pixels::default();
    for layer in layers {
        p.paint(layer, scale, &mut out)?;
        for row in 0..out.height {
            for column in 0..out.width {
                let (x, y) = (out.left + i64::from(column), out.top + i64::from(row));
                if x < 0 || y < 0 || x >= i64::from(width) || y >= i64::from(height) {
                    continue;
                }
                let from = ((row * out.width + column) * 4) as usize;
                let to = ((y as u32 * width + x as u32) * 4) as usize;
                let keep = 255 - u32::from(out.data[from + 3]);
                for i in 0..3 {
                    let under = (u32::from(screen[to + i]) * keep + 127) / 255;
                    screen[to + i] = (u32::from(out.data[from + i]) + under).min(255) as u8;
                }
            }
        }
    }
    Ok((width, height, screen))
}

fn save(path: &std::path::Path, width: u32, height: u32, data: &[u8]) -> Outcome<()> {
    let file = std::io::BufWriter::new(std::fs::File::create(path)?);
    let mut encoder = png::Encoder::new(file, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(data)?;
    Ok(())
}

/// How far a painter's slides are from today's, and both pictures kept.
fn compare(p: &mut Painter, name: &str, image: &Arc<Bitmap>, scale: f64) -> Outcome<()> {
    let folder = std::env::current_exe()?
        .parent()
        .map(|d| d.join("kern-trial-pictures"))
        .ok_or("no folder")?;
    std::fs::create_dir_all(&folder)?;
    let fonts = fonts();
    for (i, (slide, title)) in SLIDES.into_iter().enumerate() {
        let layers = slide_layers(slide, image, &fonts)?;
        let (width, height, mine) = slide_picture(p, &layers, scale)?;
        let (_, _, today) = slide_picture(&mut Painter::Today, &layers, scale)?;
        save(
            &folder.join(format!("{name}-{}.png", i + 1)),
            width,
            height,
            &mine,
        )?;
        save(
            &folder.join(format!("today-{}.png", i + 1)),
            width,
            height,
            &today,
        )?;
        let (mut far, mut total) = (0usize, 0u64);
        for (a, b) in mine.chunks_exact(4).zip(today.chunks_exact(4)) {
            let most = (0..3).map(|c| a[c].abs_diff(b[c])).max().unwrap_or(0);
            total += u64::from(most);
            far += usize::from(most > 32);
        }
        let pixels = mine.len() / 4;
        println!(
            "picture, {title:<34} {:>6.2}% of pixels differ by more than 32 of 255, mean {:.2}",
            far as f64 * 100.0 / pixels as f64,
            total as f64 / pixels as f64
        );
    }
    Ok(())
}

fn run_one(name: &str) -> Outcome<()> {
    let (width, height) = SCREEN;
    let scale = (width / SLIDE.0).min(height / SLIDE.1);
    let image = photo();
    let start = Instant::now();
    let mut p = match name {
        "today" => Painter::Today,
        "cpu-paths" => Painter::Skia(Skia::cpu(Text::Paths)),
        "cpu-font" => Painter::Skia(Skia::cpu(Text::Font)),
        "gpu-paths" => Painter::Skia(Skia::gpu(Text::Paths)?),
        "gpu-font" => Painter::Skia(Skia::gpu(Text::Font)?),
        _ => return Err("no such painter".into()),
    };
    println!(
        "{:<44} {:>9.1}",
        "starting the painter (once)",
        milliseconds(start)
    );
    if let Painter::Skia(skia) = &p {
        if let Some(chip) = skia.chip() {
            println!("graphics chip: {chip}");
        }
    }
    println!(
        "{:<44} {:>9} {:>9} {:>8}",
        "measure", "median", "p95", "target"
    );

    // Once each, before anything is warm: a GPU compiles its shaders here.
    for (slide, title) in SLIDES {
        let mut out = Pixels::default();
        let start = Instant::now();
        paint_all(
            &mut p,
            &slide_layers(slide, &image, &fonts())?,
            scale,
            &mut out,
        )?;
        let once = milliseconds(start);
        row(
            &format!("very first paint, {title}"),
            Timed {
                median: once,
                p95: once,
            },
            aim(FIRST_TARGET),
        );
    }

    let small = many_boxes().remove(17);
    let timed = typed(&mut p, small, scale)?;
    row("typed letter, small box", timed, aim(TYPED_TARGET));
    for (effects, title) in [(false, "plain"), (true, "with effects")] {
        let timed = typed(&mut p, large_box(effects), scale)?;
        row(
            &format!("typed letter, large box, {title}"),
            timed,
            aim(TYPED_TARGET),
        );
    }

    let shared = fonts();
    for (slide, title) in SLIDES {
        let layers = slide_layers(slide, &image, &shared)?;
        let mut out = Pixels::default();
        let timed = sampled(|_| {
            let start = Instant::now();
            paint_all(&mut p, &layers, scale * ZOOM, &mut out)?;
            Ok(milliseconds(start))
        })?;
        row(
            &format!("all layers at 2x zoom, {title}"),
            timed,
            aim(ZOOM_TARGET),
        );
    }

    let timed = morph(&mut p, scale, false)?;
    row("Morph frame, 10 objects", timed, aim(MORPH_TARGET));
    if matches!(p, Painter::Skia(_)) {
        let timed = morph(&mut p, scale, true)?;
        row(
            "Morph frame, drawn together, one read-back",
            timed,
            aim(MORPH_TARGET),
        );
    }

    for (slide, title) in SLIDES {
        let mut out = Pixels::default();
        let timed = sampled(|_| {
            p.reset();
            let start = Instant::now();
            let fonts = fonts();
            paint_all(
                &mut p,
                &slide_layers(slide, &image, &fonts)?,
                scale,
                &mut out,
            )?;
            Ok(milliseconds(start))
        })?;
        row(&format!("first paint, {title}"), timed, aim(FIRST_TARGET));
    }

    if name != "today" {
        p.reset();
        compare(&mut p, name, &image, scale)?;
    }
    Ok(())
}

fn main() -> Outcome<()> {
    if let Some(name) = std::env::args().nth(1) {
        return run_one(&name);
    }
    println!(
        "Skia trial on kernkraft label {}, skia-safe 0.159.0",
        LABEL.trim()
    );
    println!(
        "milliseconds, median / 95th percentile; {} targets, {}x{}",
        if DESKTOP { "desktop" } else { "phone" },
        SCREEN.0,
        SCREEN.1
    );
    // Each painter in a process of its own, so that a crash loses one table only.
    let me = std::env::current_exe()?;
    for (i, (name, title)) in BACKENDS.into_iter().enumerate() {
        if i > 0 {
            std::thread::sleep(Duration::from_secs(REST));
        }
        println!("\n== {title}");
        std::io::stdout().flush()?;
        let status = std::process::Command::new(&me).arg(name).status()?;
        if !status.success() {
            println!("this painter stopped: {status}");
        }
    }
    println!("\ndone");
    Ok(())
}
