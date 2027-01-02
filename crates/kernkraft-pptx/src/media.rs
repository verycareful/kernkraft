// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The pictures of a deck, decoded once while anything drawn still holds one.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::Cursor;
use std::sync::{Arc, Weak};

use image::{ImageReader, Limits};
use kernkraft_drawing::Picture;
use kernkraft_fs::NoProgress;
use kernkraft_model3d::{read_glb, Model, ModelLimits};
use kernkraft_opc::{Package, PartName};
use kernkraft_scene::Bitmap;

/// The most pixels a picture is decoded to, the painter's own limit for a
/// layer (2^26): 256 MiB of them.
const PIXELS: u64 = 1 << 26;
/// Pixels to the inch where a picture says none, as Windows takes it.
const DPI: f64 = 96.0;

/// The most models kept read, the last used: reading one decodes its textures.
const MODELS: usize = 2;

#[derive(Default)]
pub struct Media {
    decoded: RefCell<BTreeMap<PartName, Held>>,
    /// The most recently used last.
    models: RefCell<Vec<(PartName, Arc<Model>)>>,
}

/// A picture that may still be held, and its size in points.
struct Held {
    image: Weak<Bitmap>,
    width: f64,
    height: f64,
}

/// Whether a part holds a metafile or a vector picture, by its type and name.
pub fn is_vector(content_type: Option<&str>, part: &PartName) -> bool {
    let name = part.as_str().to_ascii_lowercase();
    content_type.is_some_and(|t| t.contains("wmf") || t.contains("emf") || t.contains("svg"))
        || [".wmf", ".emf", ".wmz", ".emz", ".svg"]
            .iter()
            .any(|end| name.ends_with(end))
}

impl Media {
    /// The 3-D model in `part`.
    pub fn model(&self, package: &Package, part: &PartName) -> Result<Arc<Model>, String> {
        let mut models = self.models.borrow_mut();
        if let Some(at) = models.iter().position(|(name, _)| name == part) {
            let found = models.remove(at);
            let model = found.1.clone();
            models.push(found);
            return Ok(model);
        }
        let bytes = package.part(part).map_err(|e| e.to_string())?;
        let model = read_glb(&bytes, &ModelLimits::default(), &NoProgress)
            .map_err(|e| format!("{}: {e}", part.as_str()))?;
        let model = Arc::new(model);
        if models.len() >= MODELS {
            models.remove(0);
        }
        models.push((part.clone(), model.clone()));
        Ok(model)
    }

    /// The raster picture in `part`, its size in points at its own
    /// resolution.
    pub fn picture(&self, package: &Package, part: &PartName) -> Result<Picture, String> {
        if let Some(held) = self.decoded.borrow().get(part) {
            if let Some(image) = held.image.upgrade() {
                return Ok(Picture {
                    image,
                    width: held.width,
                    height: held.height,
                });
            }
        }
        let bytes = package.part(part).map_err(|e| e.to_string())?;
        let bitmap = Arc::new(decode(&bytes).map_err(|why| format!("{}: {why}", part.as_str()))?);
        let (x, y) = resolution(&bytes).unwrap_or((DPI, DPI));
        let width = f64::from(bitmap.width) * 72.0 / x;
        let height = f64::from(bitmap.height) * 72.0 / y;
        let held = Held {
            image: Arc::downgrade(&bitmap),
            width,
            height,
        };
        self.decoded.borrow_mut().insert(part.clone(), held);
        Ok(Picture {
            image: bitmap,
            width,
            height,
        })
    }
}

fn decode(bytes: &[u8]) -> Result<Bitmap, String> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let mut limits = Limits::default();
    limits.max_alloc = Some(PIXELS * 4);
    reader.limits(limits);
    let image = reader.decode().map_err(|e| e.to_string())?;
    if u64::from(image.width()) * u64::from(image.height()) > PIXELS {
        return Err("the picture has too many pixels".to_owned());
    }
    let image = image.into_rgba8();
    Ok(Bitmap {
        width: image.width(),
        height: image.height(),
        rgba: image.into_raw(),
    })
}

/// The pixels to the inch a PNG (`pHYs`) or a JFIF file says it has.
fn resolution(bytes: &[u8]) -> Option<(f64, f64)> {
    const INCHES_PER_METRE: f64 = 39.370_078_740_157_48;
    let both = |x: f64, y: f64| (x > 0.0 && y > 0.0).then_some((x, y));
    if let Some(mut rest) = bytes.strip_prefix(b"\x89PNG\r\n\x1a\n") {
        while let Some((head, tail)) = rest.split_first_chunk::<8>() {
            let length = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
            if &head[4..] == b"pHYs" {
                let data = tail.get(..9)?;
                let per = |at: usize| {
                    let four = [data[at], data[at + 1], data[at + 2], data[at + 3]];
                    f64::from(u32::from_be_bytes(four)) / INCHES_PER_METRE
                };
                // Unit 1 is the metre; 0 gives only the pixels' shape.
                return (data[8] == 1).then(|| both(per(0), per(4))).flatten();
            }
            if &head[4..] == b"IDAT" {
                return None;
            }
            // The data and the four bytes of its CRC.
            rest = tail.get(length.checked_add(4)?..)?;
        }
        return None;
    }
    let jfif = bytes.strip_prefix(b"\xff\xd8\xff\xe0")?.get(2..14)?;
    if &jfif[..5] != b"JFIF\0" {
        return None;
    }
    let value = |at: usize| f64::from(u16::from_be_bytes([jfif[at], jfif[at + 1]]));
    match jfif[7] {
        1 => both(value(8), value(10)),
        2 => both(value(8) * 2.54, value(10) * 2.54),
        _ => None,
    }
}
