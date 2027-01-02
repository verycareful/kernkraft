// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Takes from the store what a painting before made, and makes and keeps what
//! it lacks: decoded pictures, and the shadows and reflections of groups.

use std::rc::Rc;
use std::sync::Arc;

use skia_safe::{Color, Image};

use crate::brush::{self, Picture};
use crate::error::SceneError;
use crate::geometry::{self, Rect, Transform};
use crate::key::Key;
use crate::painter::Region;
use crate::scene::{Bitmap, Crop};
use crate::store::Kept;
use crate::walk::{pixels_info, Walk};

/// The sorts of thing a key names.
const PICTURE: u8 = b'P';
const TILE: u8 = b'T';
pub(crate) const EFFECT: u8 = b'E';

/// Bytes a pixel takes.
const PIXEL: usize = 4;

/// The bytes of a picture of `pixels` with the copies of it halved ahead,
/// which together add a third.
fn mipmapped(pixels: usize) -> usize {
    (pixels * PIXEL).saturating_add(pixels * PIXEL / 3)
}

/// Where a shadow or reflection goes: the map its object is placed by, the map
/// of the copy, and the device pixels it can paint.
pub(crate) struct Cast {
    pub map: Transform,
    pub copy: Transform,
    pub within: Rect,
}

impl Walk<'_> {
    /// The decoded pixels of a picture step.
    pub fn decoded(
        &self,
        bitmap: &Arc<Bitmap>,
        crop: Crop,
    ) -> Result<Rc<Option<Picture>>, SceneError> {
        let Some(store) = self.store else {
            return Ok(Rc::new(Picture::new(bitmap, crop)?));
        };
        let mut key = Key::of(PICTURE);
        key.bitmap(bitmap);
        key.crop(crop);
        if let Some(Kept::Picture(kept)) = store.borrow_mut().get(&key.bytes) {
            return Ok(kept);
        }
        let made = Rc::new(Picture::new(bitmap, crop)?);
        let bytes = made.as_ref().as_ref().map_or(0, |picture| {
            let (width, height) = picture.size();
            mipmapped(width as usize * height as usize)
        });
        store.borrow_mut().put(
            key.bytes.into(),
            Kept::Picture(made.clone()),
            key.pins,
            bytes,
        );
        Ok(made)
    }

    /// The decoded pixels of a tiled fill.
    pub fn tile(&self, bitmap: &Arc<Bitmap>) -> Result<Image, SceneError> {
        let made = || brush::tile(bitmap).ok_or(SceneError::Skia("a picture"));
        let Some(store) = self.store else {
            return made();
        };
        let mut key = Key::of(TILE);
        key.bitmap(bitmap);
        if let Some(Kept::Tile(kept)) = store.borrow_mut().get(&key.bytes) {
            return Ok(kept);
        }
        let image = made()?;
        let bytes = mipmapped(bitmap.width as usize * bitmap.height as usize);
        store
            .borrow_mut()
            .put(key.bytes.into(), Kept::Tile(image.clone()), key.pins, bytes);
        Ok(image)
    }

    /// Draws a shadow or reflection, which `draw` paints given the two maps of
    /// `cast`. A picture of it made before for the same `key` is laid down
    /// instead. One is made and kept only where the canvas shows all of it, so
    /// that a kept picture is never a cut one and painting a part of a slide
    /// stays quick, and only while the store takes them.
    pub fn kept(
        &self,
        mut key: Key,
        cast: &Cast,
        draw: impl Fn(&Walk<'_>, &Transform, &Transform) -> Result<(), SceneError>,
    ) -> Result<(), SceneError> {
        let direct = |walk: &Walk<'_>| draw(walk, &cast.map, &cast.copy);
        let Some(store) = self.store else {
            return direct(self);
        };
        // A move by whole pixels shifts the picture and changes nothing in it.
        let (x, y) = (cast.map.x0.floor(), cast.map.y0.floor());
        let mut placed = cast.map;
        placed.x0 -= x;
        placed.y0 -= y;
        key.transform(&placed);
        if let Some(Kept::Effect {
            image,
            x: left,
            y: top,
        }) = store.borrow_mut().get(&key.bytes)
        {
            self.lay(&image, (x as i64 + left, y as i64 + top));
            return Ok(());
        }
        if !store.borrow().casting {
            return direct(self);
        }
        let Ok(region) = Region::around(cast.within) else {
            return direct(self);
        };
        let fits = region.pixels().saturating_mul(PIXEL) <= store.borrow().budget();
        if !fits || self.too_long(region.width, region.height) || !self.shows(region) {
            return direct(self);
        }
        let info = pixels_info(region.width, region.height);
        let Some(mut surface) = self.canvas.new_surface(&info, None) else {
            return direct(self);
        };
        surface.canvas().clear(Color::TRANSPARENT);
        let apart = Walk {
            canvas: surface.canvas(),
            cancel: self.cancel,
            longest: self.longest,
            store: self.store,
        };
        let corner = geometry::moving(-(region.x as f64), -(region.y as f64));
        draw(
            &apart,
            &geometry::then(&cast.map, &corner),
            &geometry::then(&cast.copy, &corner),
        )?;
        let image = surface.image_snapshot();
        self.lay(&image, (region.x, region.y));
        store.borrow_mut().put(
            key.bytes.into(),
            Kept::Effect {
                image,
                x: region.x - x as i64,
                y: region.y - y as i64,
            },
            key.pins,
            region.pixels() * PIXEL,
        );
        Ok(())
    }

    /// Whether the canvas's clip holds all of `region`.
    fn shows(&self, region: Region) -> bool {
        self.canvas.device_clip_bounds().is_some_and(|clip| {
            i64::from(clip.left) <= region.x
                && i64::from(clip.top) <= region.y
                && i64::from(clip.right) >= region.x + i64::from(region.width)
                && i64::from(clip.bottom) >= region.y + i64::from(region.height)
        })
    }

    /// Lays a picture with its first pixel at a device pixel.
    fn lay(&self, image: &Image, (x, y): (i64, i64)) {
        self.canvas.save();
        self.canvas.reset_matrix();
        self.canvas.draw_image(image, (x as f32, y as f32), None);
        self.canvas.restore();
    }
}
