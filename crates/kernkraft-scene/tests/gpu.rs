// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The painter on the GPU: which device it takes, what it says when it takes
//! none, and that its pictures are the CPU's within the tolerance.
//!
//! The tests need a Vulkan and an OpenGL ES driver; Mesa's software ones
//! (`mesa-vulkan-drivers`, `libegl-mesa0`, `libgles2`) are enough. A test that
//! needs a particular driver setup runs itself again as a process of its own
//! with the environment the system's loaders read.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::path::Path as FsPath;
use std::process::{Command, Output};
use std::slice::from_ref;
use std::sync::Arc;

use common::*;
use kernkraft_fs::{NoProgress, Progress};
use kernkraft_scene::*;
use kernkraft_typeset::fonts::{FontRequest, FontSet};

/// Names the test a child process is to run.
const CHILD: &str = "KERN_SCENE_CHILD";

/// Has EGL's default display be one with no window system, as a test machine
/// has none.
const HEADLESS: (&str, &str) = ("EGL_PLATFORM", "surfaceless");
/// Leaves the Vulkan loader with no driver.
const NO_VULKAN: [(&str, &str); 3] = [
    ("VK_DRIVER_FILES", "/dev/null/none"),
    ("VK_ICD_FILENAMES", "/dev/null/none"),
    HEADLESS,
];
/// Leaves EGL with no driver.
const NO_EGL: (&str, &str) = ("__EGL_VENDOR_LIBRARY_FILENAMES", "/dev/null/none");
/// Holds both loaders to Mesa's software drivers, whatever chips there are.
const SOFTWARE_ONLY: [(&str, &str); 3] = [
    ("VK_LOADER_DRIVERS_SELECT", "*lvp*"),
    ("LIBGL_ALWAYS_SOFTWARE", "1"),
    HEADLESS,
];
/// Puts the Khronos validation layer over Vulkan and has the loader say so.
const VALIDATED: [(&str, &str); 2] = [
    ("VK_INSTANCE_LAYERS", "VK_LAYER_KHRONOS_validation"),
    ("VK_LOADER_DEBUG", "layer"),
];

/// The most of a picture's pixels that may differ by more than [`FAR`].
const MOST_FAR: f64 = 0.01;
/// A difference in one channel that counts as far.
const FAR: u8 = 32;
/// The most the channels may differ on average.
const MOST_MEAN: f64 = 3.0;

/// The child's output, or none in the child itself, which then runs the body.
fn in_child(test: &str, environment: &[(&str, &str)]) -> Option<Output> {
    if std::env::var(CHILD).as_deref() == Ok(test) {
        return None;
    }
    let output = Command::new(std::env::current_exe().unwrap())
        .args([test, "--exact", "--nocapture", "--test-threads=1"])
        .env(CHILD, test)
        .envs(environment.iter().copied())
        .output()
        .unwrap();
    Some(output)
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn passed(output: &Output) {
    let all = text(output);
    assert!(output.status.success() && all.contains("1 passed"), "{all}");
}

fn painter(state_dir: &FsPath, allow_software_gpu: bool) -> Painter {
    Painter::new(PainterOptions {
        state_dir: state_dir.to_owned(),
        cache_bytes: 1 << 26,
        allow_software_gpu,
    })
}

fn paint(painter: &mut Painter, layer: &Layer, scale: f64) -> Pixels {
    let mut out = Pixels::default();
    painter
        .paint(from_ref(layer), scale, None, &mut out, &NoProgress)
        .unwrap();
    out
}

fn within_tolerance(gpu: &Pixels, cpu: &Pixels) {
    assert_eq!(
        (gpu.left, gpu.top, gpu.width, gpu.height),
        (cpu.left, cpu.top, cpu.width, cpu.height)
    );
    let (mut far, mut total) = (0u64, 0u64);
    for (a, b) in gpu.data.chunks(4).zip(cpu.data.chunks(4)) {
        let apart = a.iter().zip(b).map(|(a, b)| a.abs_diff(*b));
        total += apart.clone().map(u64::from).sum::<u64>();
        far += u64::from(apart.max().unwrap_or(0) > FAR);
    }
    let pixels = (gpu.data.len() / 4) as f64;
    let (share, mean) = (far as f64 / pixels, total as f64 / (pixels * 4.0));
    assert!(share <= MOST_FAR, "{share} of the pixels differ by far");
    assert!(mean <= MOST_MEAN, "the mean difference is {mean}");
}

fn ramp(from: (f64, f64), to: (f64, f64)) -> Paint {
    Paint::Linear {
        from,
        to,
        stops: colours(),
    }
}

fn colours() -> Stops {
    Stops {
        list: vec![
            (0.0, Rgba::opaque(20, 60, 200)),
            (0.5, Rgba::opaque(240, 200, 40)),
            (1.0, Rgba::opaque(200, 30, 90)),
        ],
        space: Space::Srgb,
    }
}

fn checks(side: u32) -> Arc<Bitmap> {
    let rgba = (0..side * side)
        .flat_map(|i| {
            if (i % side / 4 + i / side / 4).is_multiple_of(2) {
                [220, 40, 40, 255]
            } else {
                [30, 120, 220, 200]
            }
        })
        .collect();
    Arc::new(Bitmap {
        width: side,
        height: side,
        rgba,
    })
}

fn word(text: &str, size: f64, x: f64, y: f64) -> Step {
    let fonts = FontSet::new(Vec::new(), Arc::default());
    let chosen = fonts
        .choose(&FontRequest {
            family: "Calibri",
            bold: false,
            italic: false,
            text,
            language: None,
        })
        .unwrap();
    let face = fonts.face(chosen[0].1).unwrap();
    let (data, index) = face.program();
    let program = kernkraft_font::Program::parse(data, index).unwrap();
    let glyphs = text
        .chars()
        .zip(0..)
        .map(|(c, place)| Glyph {
            id: program.glyph_by_unicode(c).unwrap(),
            x: x + f64::from(place) * size * 0.55,
            y,
            size,
            turn_about: None,
            text: Default::default(),
        })
        .collect();
    Step::Glyphs {
        face,
        glyphs,
        text: Default::default(),
        paint: Paint::Solid(Rgba::BLACK),
        transform: Transform::default(),
    }
}

/// Something of everything the painter draws.
fn scene() -> Layer {
    let shadow = Effect::OuterShadow {
        blur: 12.0,
        distance: 9.0,
        direction: 60.0,
        colour: Rgba {
            r: 0,
            g: 0,
            b: 0,
            a: 160,
        },
        transform: Transform::default(),
    };
    let reflection = Effect::Reflection {
        blur: 3.0,
        distance: 4.0,
        direction: 90.0,
        transform: Transform {
            yy: -1.0,
            y0: 260.0,
            ..Transform::default()
        },
        fade: Fade {
            from: (0.0, 130.0),
            to: (0.0, 190.0),
            start_alpha: 0.6,
            start: 0.0,
            end_alpha: 0.0,
            end: 1.0,
        },
    };
    let inner = Effect::InnerShadow {
        blur: 8.0,
        distance: 5.0,
        direction: 225.0,
        colour: Rgba::BLACK,
    };
    let picture = |x: f64, y: f64| Step::Image {
        image: checks(64),
        placement: Transform {
            xx: 90.0,
            yy: 70.0,
            x0: x,
            y0: y,
            ..Transform::default()
        },
        crop: Crop::default(),
        adjust: Adjust::default(),
    };
    let stroke = Step::Stroke {
        path: Path::ellipse(rect(250.0, 140.0, 120.0, 80.0)),
        paint: ramp((250.0, 140.0), (370.0, 220.0)),
        stroke: Stroke {
            width: 9.0,
            dash: Dash::Dash,
            ..Stroke::default()
        },
    };
    let steps = vec![
        fill(
            Path::rect(rect(0.0, 0.0, 400.0, 240.0)),
            Paint::Solid(Rgba::WHITE),
        ),
        with_effect(
            vec![fill(
                Path::ellipse(rect(20.0, 20.0, 110.0, 80.0)),
                ramp((20.0, 20.0), (130.0, 100.0)),
            )],
            shadow,
        ),
        with_effect(
            vec![square(150.0, 80.0, 50.0, Rgba::opaque(0, 140, 90))],
            reflection,
        ),
        with_effect(
            vec![square(220.0, 20.0, 60.0, Rgba::opaque(250, 180, 0))],
            Effect::Glow {
                radius: 10.0,
                colour: Rgba::opaque(255, 0, 255),
            },
        ),
        with_effect(
            vec![square(300.0, 20.0, 60.0, Rgba::opaque(90, 90, 200))],
            inner,
        ),
        with_effect(
            vec![picture(20.0, 130.0)],
            Effect::SoftEdge { radius: 10.0 },
        ),
        with_effect(vec![picture(150.0, 160.0)], Effect::Blur { radius: 6.0 }),
        grouped(
            vec![picture(260.0, 60.0), square(300.0, 90.0, 40.0, Rgba::BLACK)],
            0.6,
            BlendMode::Multiply,
            Some(Path::ellipse(rect(260.0, 60.0, 90.0, 70.0))),
            Vec::new(),
        ),
        fill(
            Path::rect(rect(130.0, 10.0, 70.0, 50.0)),
            Paint::Radial {
                inner: rect(165.0, 35.0, 0.0, 0.0),
                outer: rect(130.0, 10.0, 70.0, 50.0),
                stops: colours(),
            },
        ),
        fill(
            Path::rect(rect(10.0, 210.0, 60.0, 25.0)),
            Paint::Pattern {
                rows: [0x81, 0x42, 0x24, 0x18, 0x18, 0x24, 0x42, 0x81],
                cell: 1.0,
                foreground: Rgba::BLACK,
                background: Rgba::WHITE,
            },
        ),
        stroke,
        word("Kern paints", 24.0, 90.0, 228.0),
    ];
    Layer::new(LayerId(1), steps).unwrap()
}

fn cpu_picture(layer: &Layer, scale: f64) -> Pixels {
    let mut cpu = cpu_painter();
    assert!(matches!(cpu.backend(), Backend::Cpu(_)));
    paint(&mut cpu, layer, scale)
}

#[test]
fn vulkan_and_cpu_pictures_are_within_tolerance() {
    let test = "vulkan_and_cpu_pictures_are_within_tolerance";
    if let Some(child) = in_child(test, &[NO_EGL]) {
        return passed(&child);
    }
    let state = tempfile::tempdir().unwrap();
    let mut gpu = painter(state.path(), true);
    assert!(
        matches!(
            gpu.backend(),
            Backend::Gpu { api: Api::Vulkan { .. }, chip } if !chip.is_empty()
        ),
        "{:?}",
        gpu.backend()
    );
    for scale in [1.0, 2.5] {
        let layer = scene();
        within_tolerance(&paint(&mut gpu, &layer, scale), &cpu_picture(&layer, scale));
    }
    assert!(matches!(gpu.backend(), Backend::Gpu { .. }));
}

#[test]
fn opengl_and_cpu_pictures_are_within_tolerance() {
    let test = "opengl_and_cpu_pictures_are_within_tolerance";
    if let Some(child) = in_child(test, &[HEADLESS]) {
        return passed(&child);
    }
    let state = tempfile::tempdir().unwrap();
    let mut gpu = painter(state.path(), true);
    for scale in [1.0, 2.5] {
        let layer = scene();
        within_tolerance(&paint(&mut gpu, &layer, scale), &cpu_picture(&layer, scale));
    }
    assert!(
        matches!(
            gpu.backend(),
            Backend::Gpu {
                api: Api::OpenGlEs,
                ..
            }
        ),
        "{:?}",
        gpu.backend()
    );
}

#[test]
fn opengl_is_taken_where_vulkan_works_too() {
    let test = "opengl_is_taken_where_vulkan_works_too";
    if let Some(child) = in_child(test, &[HEADLESS]) {
        return passed(&child);
    }
    let state = tempfile::tempdir().unwrap();
    let gpu = painter(state.path(), true);
    assert!(
        matches!(
            gpu.backend(),
            Backend::Gpu {
                api: Api::OpenGlEs,
                ..
            }
        ),
        "{:?}",
        gpu.backend()
    );
}

#[test]
fn opengl_refused_gives_vulkan_and_says_why() {
    let test = "opengl_refused_gives_vulkan_and_says_why";
    if let Some(child) = in_child(test, &[NO_EGL]) {
        return passed(&child);
    }
    let state = tempfile::tempdir().unwrap();
    let gpu = painter(state.path(), true);
    let Backend::Gpu {
        api: Api::Vulkan { opengl_refused },
        chip,
    } = gpu.backend()
    else {
        panic!("{:?}", gpu.backend());
    };
    // Why the loader or EGL refused is in it, whichever of the two it was.
    assert!(opengl_refused.contains("EGL"), "{opengl_refused}");
    assert!(!chip.is_empty());
}

#[test]
fn a_software_gpu_counts_as_none() {
    if let Some(child) = in_child("a_software_gpu_counts_as_none", &SOFTWARE_ONLY) {
        return passed(&child);
    }
    let state = tempfile::tempdir().unwrap();
    let painter = painter(state.path(), false);
    let Backend::Cpu(CpuReason::SoftwareGpu(names)) = painter.backend() else {
        panic!("{:?}", painter.backend());
    };
    // Both ways to it are named, OpenGL ES's first.
    assert_eq!(names.matches("llvmpipe").count(), 2, "{names}");
    assert!(names.starts_with("OpenGL ES: "), "{names}");
    assert!(names.contains("; Vulkan: "), "{names}");
}

#[test]
fn neither_api_gives_the_cpu_and_says_why() {
    let none = [NO_VULKAN[0], NO_VULKAN[1], HEADLESS, NO_EGL];
    if let Some(child) = in_child("neither_api_gives_the_cpu_and_says_why", &none) {
        return passed(&child);
    }
    let state = tempfile::tempdir().unwrap();
    let mut painter = painter(state.path(), true);
    let Backend::Cpu(CpuReason::NoGpu(why)) = painter.backend() else {
        panic!("{:?}", painter.backend());
    };
    assert!(why.starts_with("OpenGL ES: "), "{why}");
    assert!(why.contains("; Vulkan: "), "{why}");
    let layer = scene();
    assert_eq!(paint(&mut painter, &layer, 1.0), cpu_picture(&layer, 1.0));
}

#[test]
fn a_state_folder_that_cannot_be_written_keeps_to_the_cpu() {
    let painter = painter(FsPath::new("/dev/null/kern"), true);
    let Backend::Cpu(CpuReason::NoGpu(why)) = painter.backend() else {
        panic!("{:?}", painter.backend());
    };
    assert!(why.contains("/dev/null/kern"), "{why}");
}

/// Ends the process the first time painting asks whether to stop, as a driver
/// that crashes while painting would.
struct Crash;

impl Progress for Crash {
    fn report(&self, _done: u64, _total: u64, _stage: &str) {}

    fn is_cancelled(&self) -> bool {
        std::process::abort()
    }
}

/// The folder a crashing child is told to keep its state in.
const STATE: &str = "KERN_SCENE_STATE";

/// Only a body for other tests to run as a process of its own: told a state
/// folder, it dies while its GPU is painting.
#[test]
fn dies_while_painting() {
    let Ok(state) = std::env::var(STATE) else {
        return;
    };
    let mut gpu = painter(FsPath::new(&state), true);
    assert!(matches!(gpu.backend(), Backend::Gpu { .. }));
    let _ = gpu.paint(&[scene()], 1.0, None, &mut Pixels::default(), &Crash);
}

/// Runs a painter with `environment` that dies while painting.
fn crash(state: &FsPath, environment: &[(&str, &str)]) {
    let mut environment = environment.to_vec();
    environment.push((STATE, state.to_str().unwrap()));
    let child = in_child("dies_while_painting", &environment).unwrap();
    assert!(!child.status.success(), "{}", text(&child));
}

#[test]
fn a_crash_in_opengl_starts_on_vulkan_and_says_why() {
    let test = "a_crash_in_opengl_starts_on_vulkan_and_says_why";
    if let Some(child) = in_child(test, &[HEADLESS]) {
        return passed(&child);
    }
    let state = tempfile::tempdir().unwrap();
    crash(state.path(), &[HEADLESS]);

    let next = painter(state.path(), true);
    let Backend::Gpu {
        api: Api::Vulkan { opengl_refused },
        ..
    } = next.backend()
    else {
        panic!("{:?}", next.backend());
    };
    assert!(opengl_refused.contains("crashed"), "{opengl_refused}");
    drop(next);
    // The crash is told once: the start after it takes OpenGL ES again.
    assert!(matches!(
        painter(state.path(), true).backend(),
        Backend::Gpu {
            api: Api::OpenGlEs,
            ..
        }
    ));
}

#[test]
fn a_crash_in_vulkan_starts_on_the_cpu() {
    let test = "a_crash_in_vulkan_starts_on_the_cpu";
    if let Some(child) = in_child(test, &[NO_EGL]) {
        return passed(&child);
    }
    let state = tempfile::tempdir().unwrap();
    crash(state.path(), &[NO_EGL]);

    let mut next = painter(state.path(), true);
    let Backend::Cpu(CpuReason::AfterCrash(why)) = next.backend() else {
        panic!("{:?}", next.backend());
    };
    assert!(why.starts_with("Vulkan: "), "{why}");
    assert!(matches!(next.try_gpu_again(), Backend::Gpu { .. }));
    drop(next);
    // The crash is told once: the start after it takes the GPU again.
    assert!(matches!(
        painter(state.path(), true).backend(),
        Backend::Gpu { .. }
    ));
}

#[test]
fn a_crash_in_opengl_with_no_vulkan_starts_on_the_cpu_and_keeps_both_reasons() {
    let test = "a_crash_in_opengl_with_no_vulkan_starts_on_the_cpu_and_keeps_both_reasons";
    if let Some(child) = in_child(test, &NO_VULKAN) {
        return passed(&child);
    }
    let state = tempfile::tempdir().unwrap();
    crash(state.path(), &NO_VULKAN);

    let next = painter(state.path(), true);
    let Backend::Cpu(CpuReason::AfterCrash(why)) = next.backend() else {
        panic!("{:?}", next.backend());
    };
    assert!(why.starts_with("OpenGL ES: "), "{why}");
    assert!(why.contains("; Vulkan: "), "{why}");
}

#[test]
fn a_clean_run_leaves_the_flag_clear() {
    let state = tempfile::tempdir().unwrap();
    let mut first = painter(state.path(), true);
    paint(&mut first, &scene(), 1.0);
    // Not dropped: a phone closes an idle app without telling it.
    std::mem::forget(first);
    assert!(matches!(
        painter(state.path(), true).backend(),
        Backend::Gpu { .. }
    ));
}

#[test]
fn a_cancelled_painting_leaves_the_flag_clear() {
    struct Stop;
    impl Progress for Stop {
        fn report(&self, _done: u64, _total: u64, _stage: &str) {}
        fn is_cancelled(&self) -> bool {
            true
        }
    }
    let state = tempfile::tempdir().unwrap();
    let mut gpu = painter(state.path(), true);
    let mut out = Pixels::default();
    let result = gpu.paint(&[scene()], 1.0, None, &mut out, &Stop);
    assert!(matches!(result, Err(SceneError::Cancelled)));
    assert_eq!(out, Pixels::default());
    assert!(matches!(gpu.backend(), Backend::Gpu { .. }));
    assert!(matches!(
        painter(state.path(), true).backend(),
        Backend::Gpu { .. }
    ));
}

/// The longest side a texture of Mesa's software drivers can have is 16384, so
/// a picture of this side is larger than any of them takes.
const TOO_WIDE: u32 = 20_000;

#[test]
fn a_picture_larger_than_the_gpu_takes_is_still_painted() {
    if let Some(child) = in_child(
        "a_picture_larger_than_the_gpu_takes_is_still_painted",
        &SOFTWARE_ONLY,
    ) {
        return passed(&child);
    }
    let rgba = (0..TOO_WIDE * 4).flat_map(|_| [0, 128, 0, 255]).collect();
    let green = Arc::new(Bitmap {
        width: TOO_WIDE,
        height: 4,
        rgba,
    });
    let placed = Transform {
        xx: 100.0,
        yy: 20.0,
        ..Transform::default()
    };
    let as_picture = Step::Image {
        image: green.clone(),
        placement: placed,
        crop: Crop::default(),
        adjust: Adjust::default(),
    };
    let as_paint = fill(
        Path::rect(rect(0.0, 30.0, 100.0, 20.0)),
        Paint::Tile {
            image: green,
            placement: Transform { y0: 30.0, ..placed },
            mirror_x: false,
            mirror_y: false,
        },
    );
    let layer = Layer::new(LayerId(1), vec![as_picture, as_paint]).unwrap();
    let state = tempfile::tempdir().unwrap();
    let mut gpu = painter(state.path(), true);
    let out = paint(&mut gpu, &layer, 1.0);
    assert_eq!(at(&out, 50, 10), [0, 128, 0, 255]);
    assert_eq!(at(&out, 50, 40), [0, 128, 0, 255]);
    assert!(matches!(gpu.backend(), Backend::Gpu { .. }));
}

#[test]
fn a_picture_wider_than_the_gpu_takes_is_painted_whole() {
    if let Some(child) = in_child(
        "a_picture_wider_than_the_gpu_takes_is_painted_whole",
        &SOFTWARE_ONLY,
    ) {
        return passed(&child);
    }
    let shadow = Effect::OuterShadow {
        blur: 30.0,
        distance: 10.0,
        direction: 90.0,
        colour: Rgba::BLACK,
        transform: Transform::default(),
    };
    // A shadow under every likely seam between the pieces it is painted in.
    let steps = [4096.0, 8192.0, 16384.0]
        .into_iter()
        .map(|x| {
            with_effect(
                vec![square(x - 40.0, 10.0, 80.0, Rgba::opaque(200, 0, 0))],
                shadow,
            )
        })
        .chain([square(0.0, 0.0, 10.0, Rgba::BLACK)])
        .chain([square(f64::from(TOO_WIDE) - 10.0, 100.0, 10.0, Rgba::BLACK)])
        .collect();
    let layer = Layer::new(LayerId(1), steps).unwrap();
    let state = tempfile::tempdir().unwrap();
    let mut gpu = painter(state.path(), true);
    let (on_gpu, on_cpu) = (paint(&mut gpu, &layer, 1.0), cpu_picture(&layer, 1.0));
    assert!(
        matches!(gpu.backend(), Backend::Gpu { .. }),
        "{:?}",
        gpu.backend()
    );
    within_tolerance(&on_gpu, &on_cpu);
    assert_eq!(at(&on_gpu, i64::from(TOO_WIDE) - 5, 105)[3], 255);
    for x in [4096, 8192, 16384] {
        assert_eq!(at(&on_gpu, x - 1, 40), at(&on_gpu, x + 1, 40));
        near(at(&on_gpu, x - 1, 100)[3], at(&on_gpu, x + 1, 100)[3], 2);
    }
}

#[test]
fn vulkan_painting_breaks_no_validation_rule() {
    let validated = [VALIDATED[0], VALIDATED[1], NO_EGL];
    let Some(child) = in_child("vulkan_painting_breaks_no_validation_rule", &validated) else {
        let state = tempfile::tempdir().unwrap();
        let mut gpu = painter(state.path(), true);
        assert!(matches!(
            gpu.backend(),
            Backend::Gpu {
                api: Api::Vulkan { .. },
                ..
            }
        ));
        paint(&mut gpu, &scene(), 1.0);
        paint(&mut gpu, &scene(), 2.5);
        return;
    };
    passed(&child);
    let all = text(&child);
    assert!(
        all.contains("VK_LAYER_KHRONOS_validation"),
        "no layer: {all}"
    );
    assert!(!all.contains("Validation Error"), "{all}");
}

/// The visible part first is what the person sees on a GPU: the part's pixels
/// are the whole's within the tolerance, and a kept picture stands in for the
/// one it was kept from.
#[test]
fn a_gpu_paints_a_part_as_it_paints_the_whole() {
    let Some(output) = in_child("a_gpu_paints_a_part_as_it_paints_the_whole", &SOFTWARE_ONLY)
    else {
        let state = tempfile::tempdir().unwrap();
        let mut painter = painter(state.path(), true);
        assert!(matches!(painter.backend(), Backend::Gpu { .. }));
        let layer = Layer::new(LayerId(1), busy_steps()).unwrap();
        for scale in [1.0, 2.5] {
            // The second whole painting lays down what the first one kept.
            let first = paint(&mut painter, &layer, scale);
            let whole = paint(&mut painter, &layer, scale);
            assert_eq!(first, whole);
            for area in [rect(33.3, 21.7, 55.5, 47.1), rect(70.0, 50.0, 500.0, 500.0)] {
                let part = painted_part(&mut painter, &layer, scale, Some(area));
                is_near_part_of(&part, &whole);
            }
        }
        return;
    };
    passed(&output);
}
