// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Decoding and scaling: raster images through `image`, SVG through `resvg`.
//!
//! Thumbnail Managing Standard 0.9.0, "Thumbnail Saving": a thumbnail fits
//! its size class and keeps the source's aspect ratio. A source smaller than
//! the class is not enlarged. An image carrying an EXIF orientation is
//! rotated to display upright, since the thumbnail has no orientation tag.
//!
//! A JPEG is decoded at the smallest reduced size that still covers the
//! thumbnail: ITU-T T.81 codes an image in blocks of 8 by 8 samples, so a
//! reduced inverse DCT gives `n/8` of each side straight from the
//! coefficients, without making the full-size picture first.
//!
//! SVG 1.1 (W3C Recommendation) `<image>` elements may reference other files
//! and URLs. A thumbnailer opens files a user merely browsed past, so nothing
//! outside the SVG's own directory is ever read and no URL is ever followed;
//! `data:` URLs are decoded in place.

use std::borrow::Cow;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufReader, Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError};

use image::metadata::Orientation;
use image::{DynamicImage, ImageBuffer, ImageDecoder, ImageFormat, ImageReader, Limits, Pixel};
use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg::{self, FontdbResolver, ImageHrefResolver};
use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;
use zune_jpeg::{JpegDecoder, JpegScale};

use crate::cache::{store_failure, store_thumbnail, Source};
use crate::{ThumbError, ThumbSize};

/// Widest or tallest raster accepted. WebP cannot exceed 16383 (RFC 9649
/// section 2.2) and no thumbnail source above 16384 is a photograph a person
/// browses; larger headers are the shape of a decompression bomb.
const MAX_SIDE: u32 = 16384;

/// Allocation cap for one decode, 512 MiB: room for a 100 megapixel RGBA8
/// image (400 MB) and nothing like the gigabytes a forged header can ask for.
const MAX_ALLOC: u64 = 512 * 1024 * 1024;

/// Bytes the raster decodes running at once may hold between them: the
/// most one decode may hold. Thumbnails are made on several threads, and
/// a folder of camera photos would otherwise decode several of them at
/// once at up to [`MAX_ALLOC`] each.
const MAX_IN_FLIGHT: u64 = MAX_ALLOC;

/// Samples to a side of a JPEG block (ITU-T T.81): the reduced decode
/// gives `n` of every [`JPEG_BLOCK`] samples, for `n` from 1 to 7.
const JPEG_BLOCK: usize = 8;

/// Bytes a progressive JPEG keeps for each sample of the whole image while
/// it decodes: its DCT coefficients, 16 bits each.
const COEFFICIENT_BYTES: u64 = 2;

/// Largest SVG or embedded file read, in bytes. A hand-made or exported SVG
/// is far below this; the cap bounds memory and parse time.
const MAX_INPUT_BYTES: u64 = 32 * 1024 * 1024;

/// Stack of the thread that parses and draws an SVG, 16 MiB. It is address
/// space reserved, not memory used until touched. A debug build, whose frames
/// are the largest, draws usvg's maximum nesting on it (see `MAX_SVG_DEPTH`),
/// about thirty times the depth the scan allows.
const RENDER_STACK_BYTES: usize = 16 * 1024 * 1024;

/// Deepest effective element nesting accepted in an SVG, the root counted as
/// 1 and every `<use>` or other reference expanded in place. usvg and resvg
/// recurse once per level. Measured with nested `<g opacity="0.9">`:
/// - debug build, 2 MiB thread: depth 130 renders, 140 overflows the stack
///   and aborts;
/// - debug build, 16 MiB thread (`RENDER_STACK_BYTES`): usvg's own limit of
///   about 1020 renders without overflow;
/// - release build, 2 MiB thread: 1020 renders without overflow.
///
/// 32 is a quarter of the lowest limit measured (debug, 2 MiB) and sits above
/// the 10 to 15 levels graphics editors write.
const MAX_SVG_DEPTH: usize = 32;

/// Most elements the SVG scan keeps. The table holds about a hundred bytes
/// per element, attributes aside, so this bounds its memory at tens of
/// megabytes; no drawing a person browses has a quarter of a million.
const MAX_ELEMENTS: usize = 250_000;

/// Deepest chain of entities defined in terms of entities the scan follows.
/// Real files declare namespace URIs and nothing nested; a few levels leave
/// room, and the expansion of a deeper chain is how entity bombs are built.
const MAX_ENTITY_DEPTH: usize = 3;

/// Longest entity or character reference name accepted, in bytes.
const MAX_ENTITY_NAME: usize = 64;

/// Largest value an entity expansion may reach, 1 MiB.
const MAX_DECODED_BYTES: usize = 1024 * 1024;

/// Most (rule, element) selector tests the style sheet may cost: rules that
/// carry a `url(#id)` reference times elements. Each test is a few
/// comparisons, so 50 million is about a second; Illustrator exports are
/// tens of rules over thousands of elements.
const MAX_CSS_MATCHES: usize = 50_000_000;

/// Most elements instantiated through references (`<use>` copies and the
/// like) in one SVG. usvg builds a node for every copy, so a chain of
/// references that doubles at each level costs memory and time exponential
/// in the file size. 100 000 copies is a sprite sheet of thousands of icons
/// and builds in well under a second; beyond it a document is a blow-up,
/// not a picture.
const MAX_INSTANCED_ELEMENTS: usize = 100_000;

/// Whether [`generate`] handles `mime`.
pub fn can_thumbnail(mime: &str) -> bool {
    matches!(
        mime,
        "image/png" | "image/jpeg" | "image/webp" | "image/gif" | "image/svg+xml"
    )
}

/// Makes the thumbnail of `path` (of MIME type `mime`) at `size`, stores it
/// in the cache under `cache_home`, and returns its path.
///
/// The image is scaled down to fit `size.pixels()` on its longer side,
/// keeping its aspect ratio, and never scaled up. The PNG carries
/// `Thumb::URI`, `Thumb::MTime`, `Thumb::Size` and `Software`. If the file
/// cannot be decoded, a failure entry is stored so [`crate::lookup`] reports
/// [`crate::Lookup::Failed`], and the result is [`ThumbError::Decode`].
pub fn generate(
    cache_home: &Path,
    path: &Path,
    mime: &str,
    size: ThumbSize,
) -> Result<PathBuf, ThumbError> {
    if !can_thumbnail(mime) {
        return Err(ThumbError::Unsupported {
            mime: mime.to_string(),
        });
    }
    // Taken before decoding: if the file changes meanwhile, the recorded
    // time is the older one and the thumbnail reads as stale.
    let source = Source::of(path)?;
    let rendered = if mime == "image/svg+xml" {
        render_svg(path, size.pixels())
    } else {
        render_raster(path, size.pixels())
    };
    match rendered {
        Ok(img) => store_thumbnail(cache_home, &source, size, img.width, img.height, &img.rgba),
        Err(ThumbError::Decode { path, reason }) => {
            let reason = match store_failure(cache_home, &source) {
                Ok(()) => reason,
                Err(e) => format!("{reason} (failure entry not stored: {e})"),
            };
            Err(ThumbError::Decode { path, reason })
        }
        Err(other) => Err(other),
    }
}

/// Straight-alpha RGBA8 pixels.
struct Rendered {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

fn limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_ALLOC);
    limits
}

fn is_supported_raster(format: ImageFormat) -> bool {
    matches!(
        format,
        ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP | ImageFormat::Gif
    )
}

fn render_raster(path: &Path, fit: u32) -> Result<Rendered, ThumbError> {
    let file = File::open(path).map_err(|e| ThumbError::io(path, e))?;
    let reader = ImageReader::new(BufReader::new(file))
        .with_guessed_format()
        .map_err(|e| ThumbError::io(path, e))?;
    match reader.format() {
        Some(ImageFormat::Jpeg) => return render_jpeg(path, reader.into_inner(), fit),
        Some(format) if is_supported_raster(format) => {}
        Some(format) => {
            return Err(ThumbError::decode(path, format!("unsupported {format:?}")));
        }
        None => return Err(ThumbError::decode(path, "unrecognised image data")),
    }
    let mut decoder = reader
        .into_decoder()
        .map_err(|e| ThumbError::decode(path, e))?;
    decoder
        .set_limits(limits())
        .map_err(|e| ThumbError::decode(path, e))?;
    // Orientation metadata that cannot be read leaves the image as stored.
    let orientation = decoder.orientation().ok();
    let _held = DECODES.hold(decoder.total_bytes());
    let img = DynamicImage::from_decoder(decoder).map_err(|e| ThumbError::decode(path, e))?;
    Ok(fit_upright(img, fit, orientation))
}

/// Decodes the JPEG read from `input` at the smallest reduced size that
/// covers `fit`. The limits are those of the other formats: no side over
/// [`MAX_SIDE`], and no image whose full-size pixels would pass
/// [`MAX_ALLOC`], whatever size it is decoded at.
fn render_jpeg(path: &Path, mut input: impl Read, fit: u32) -> Result<Rendered, ThumbError> {
    let mut bytes = Vec::new();
    input
        .read_to_end(&mut bytes)
        .map_err(|e| ThumbError::io(path, e))?;
    let side = usize::try_from(MAX_SIDE).unwrap_or(usize::MAX);
    let options = DecoderOptions::default()
        .set_strict_mode(false)
        .set_max_width(side)
        .set_max_height(side);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes.as_slice()), options);
    let headers = |e| ThumbError::decode(path, format!("{e:?}"));
    decoder.decode_headers().map_err(headers)?;
    let no_headers = || ThumbError::decode(path, "the JPEG headers were not read");
    let info = decoder.info().ok_or_else(no_headers)?;
    let colorspace = output_colorspace(decoder.input_colorspace().ok_or_else(no_headers)?);
    let samples = u64::from(info.width) * u64::from(info.height);
    let full = samples.saturating_mul(colorspace.num_components() as u64);
    if full > MAX_ALLOC {
        return Err(ThumbError::decode(
            path,
            format!(
                "{} by {} pixels is over the decode limit",
                info.width, info.height
            ),
        ));
    }
    let longer = usize::from(info.width.max(info.height));
    // A lossless JPEG has no DCT to reduce, and one whose height comes
    // after its first scan has no reduced size yet: both decode in full.
    let scale = jpeg_scale(longer, fit).filter(|&scale| decoder.scaled_dimensions(scale).is_some());
    decoder.set_options(
        decoder
            .options()
            .jpeg_set_out_colorspace(colorspace)
            .jpeg_set_scale(scale),
    );
    let (width, height) = decoder.output_dimensions().ok_or_else(no_headers)?;
    let out = decoder.output_buffer_size().ok_or_else(no_headers)? as u64;
    let coefficients = if info.sof.is_progressive() {
        samples
            .saturating_mul(u64::from(info.components))
            .saturating_mul(COEFFICIENT_BYTES)
    } else {
        0
    };
    let _held = DECODES.hold(out.saturating_add(coefficients));
    let pixels = decoder.decode().map_err(headers)?;
    let orientation = decoder
        .exif()
        .and_then(|exif| Orientation::from_exif_chunk(exif));
    let img = jpeg_image(colorspace, width, height, pixels)
        .ok_or_else(|| ThumbError::decode(path, "the JPEG decoded to the wrong size"))?;
    Ok(fit_upright(img, fit, orientation))
}

/// The colour space a JPEG decodes to: its own where `image` has a pixel
/// type for it, RGB for the rest (YCbCr, CMYK, YCCK).
fn output_colorspace(input: ColorSpace) -> ColorSpace {
    match input {
        ColorSpace::RGB | ColorSpace::RGBA | ColorSpace::Luma | ColorSpace::LumaA => input,
        _ => ColorSpace::RGB,
    }
}

/// The smallest reduced JPEG size, `n/8` of each side, whose longer side
/// still covers the thumbnail of an image `longer` pixels on its longer
/// side; `None` when only the full size does.
fn jpeg_scale(longer: usize, fit: u32) -> Option<JpegScale> {
    let wanted = longer.min(usize::try_from(fit).unwrap_or(usize::MAX));
    (1..JPEG_BLOCK)
        .find(|&eighths| (longer * eighths).div_ceil(JPEG_BLOCK) >= wanted)
        .and_then(|eighths| match eighths {
            1 => Some(JpegScale::Eighth),
            2 => Some(JpegScale::Quarter),
            3 => Some(JpegScale::ThreeEighths),
            4 => Some(JpegScale::Half),
            5 => Some(JpegScale::FiveEighths),
            6 => Some(JpegScale::ThreeQuarters),
            7 => Some(JpegScale::SevenEighths),
            _ => None,
        })
}

fn jpeg_image(
    colorspace: ColorSpace,
    width: usize,
    height: usize,
    pixels: Vec<u8>,
) -> Option<DynamicImage> {
    fn buffer<P: Pixel<Subpixel = u8>>(
        width: usize,
        height: usize,
        pixels: Vec<u8>,
    ) -> Option<ImageBuffer<P, Vec<u8>>> {
        ImageBuffer::from_raw(
            u32::try_from(width).ok()?,
            u32::try_from(height).ok()?,
            pixels,
        )
    }
    Some(match colorspace {
        ColorSpace::Luma => DynamicImage::ImageLuma8(buffer(width, height, pixels)?),
        ColorSpace::LumaA => DynamicImage::ImageLumaA8(buffer(width, height, pixels)?),
        ColorSpace::RGBA => DynamicImage::ImageRgba8(buffer(width, height, pixels)?),
        _ => DynamicImage::ImageRgb8(buffer(width, height, pixels)?),
    })
}

/// `img` scaled down to fit `fit`, turned upright, as RGBA8.
fn fit_upright(mut img: DynamicImage, fit: u32, orientation: Option<Orientation>) -> Rendered {
    if img.width() > fit || img.height() > fit {
        img = img.thumbnail(fit, fit);
    }
    if let Some(orientation) = orientation {
        img.apply_orientation(orientation);
    }
    let rgba = img.to_rgba8();
    Rendered {
        width: rgba.width(),
        height: rgba.height(),
        rgba: rgba.into_raw(),
    }
}

/// What the raster decodes running at once hold between them.
static DECODES: Budget = Budget::new(MAX_IN_FLIGHT);

/// Bytes shared by the decodes that run at once: a decode waits until what
/// it will hold fits beside what the others hold. One that holds more than
/// the whole limit runs when it is alone.
struct Budget {
    limit: u64,
    used: Mutex<u64>,
    freed: Condvar,
}

impl Budget {
    const fn new(limit: u64) -> Budget {
        Budget {
            limit,
            used: Mutex::new(0),
            freed: Condvar::new(),
        }
    }

    /// Waits until `bytes` fit, then holds them until the answer is dropped.
    fn hold(&self, bytes: u64) -> Held<'_> {
        let mut used = self.used.lock().unwrap_or_else(PoisonError::into_inner);
        while *used > 0 && used.saturating_add(bytes) > self.limit {
            used = self
                .freed
                .wait(used)
                .unwrap_or_else(PoisonError::into_inner);
        }
        *used += bytes;
        Held {
            budget: self,
            bytes,
        }
    }
}

/// Bytes held in a [`Budget`], given back when dropped.
struct Held<'a> {
    budget: &'a Budget,
    bytes: u64,
}

impl Drop for Held<'_> {
    fn drop(&mut self) {
        let mut used = self
            .budget
            .used
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        *used -= self.bytes;
        self.budget.freed.notify_all();
    }
}

/// System fonts, loaded once: reading the font directories is the slow part
/// of the first SVG with text and is not repeated.
fn fonts() -> &'static FontdbResolver {
    static FONTS: OnceLock<FontdbResolver> = OnceLock::new();
    FONTS.get_or_init(FontdbResolver::system)
}

/// Mime type usvg's data resolver expects for a raster format.
fn raster_mime(format: ImageFormat) -> Option<&'static str> {
    match format {
        ImageFormat::Png => Some("image/png"),
        ImageFormat::Jpeg => Some("image/jpeg"),
        ImageFormat::Gif => Some("image/gif"),
        ImageFormat::WebP => Some("image/webp"),
        _ => None,
    }
}

/// Whether the embedded raster `data` has a header within the decode limits.
/// Data that is not a raster at all is not this check's concern.
fn raster_within_limits(data: &[u8]) -> bool {
    let Ok(reader) = ImageReader::new(Cursor::new(data)).with_guessed_format() else {
        return true;
    };
    if !reader.format().is_some_and(is_supported_raster) {
        return true;
    }
    match reader.into_dimensions() {
        Ok((w, h)) => {
            w <= MAX_SIDE && h <= MAX_SIDE && u64::from(w) * u64::from(h) * 4 <= MAX_ALLOC
        }
        Err(_) => false,
    }
}

/// `<image>` href resolvers: `data:` raster URLs through usvg's own decoder,
/// after a size check; a relative path only when it resolves, symlinks followed,
/// to a PNG, JPEG, GIF or WebP file inside `dir`; everything else (URLs of
/// any scheme, absolute paths elsewhere, `..` escapes, nested SVG, by path or `data:`) is
/// refused and the element is left out.
fn href_resolver(dir: Option<PathBuf>, refused: Arc<AtomicUsize>) -> ImageHrefResolver<'static> {
    let inner_data = ImageHrefResolver::default_data_resolver();
    // Only PNG, JPEG, GIF and WebP reach usvg, judged by the content and not
    // by the declared type. usvg would parse a nested SVG with no depth or
    // compression checks, and this scan covers only the outer document.
    let data = Arc::new(
        move |_declared: &str,
              bytes: Arc<Vec<u8>>,
              opts: &usvg::Options,
              resolvers: &usvg::Resolvers| {
            let mime = raster_mime(image::guess_format(&bytes).ok()?)?;
            if raster_within_limits(&bytes) {
                inner_data(mime, bytes, opts, resolvers)
            } else {
                None
            }
        },
    );
    let for_files = Arc::clone(&data);
    let count = move |image: Option<usvg::ImageKind>, refused: &AtomicUsize| {
        if image.is_none() {
            refused.fetch_add(1, Ordering::Relaxed);
        }
        image
    };
    let refused_files = Arc::clone(&refused);
    ImageHrefResolver {
        resolve_data: Box::new(move |mime, bytes, opts, resolvers| {
            count(data(mime, bytes, opts, resolvers), &refused)
        }),
        resolve_string: Box::new(move |href, opts, resolvers| {
            let image = dir
                .as_deref()
                .and_then(|dir| read_inside(dir, href))
                .and_then(|bytes| for_files("", Arc::new(bytes), opts, resolvers));
            count(image, &refused_files)
        }),
    }
}

/// The bytes of `href` if it is a plain relative or absolute path whose real
/// location is inside `dir`, else `None`.
fn read_inside(dir: &Path, href: &str) -> Option<Vec<u8>> {
    // A scheme (`http:`, `file:`, `ftp:`) before the first `/` marks a URL.
    let head = href.split('/').next().unwrap_or("");
    if head.contains(':') {
        return None;
    }
    let real_dir = dir.canonicalize().ok()?;
    let real = dir.join(href).canonicalize().ok()?;
    if !real.starts_with(&real_dir) {
        return None;
    }
    // A FIFO or device named in an href would block the read.
    if !fs::metadata(&real).ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    File::open(&real)
        .ok()?
        .take(MAX_INPUT_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() as u64 <= MAX_INPUT_BYTES).then_some(bytes)
}

/// Refuses an SVG whose effective nesting is deeper than [`MAX_SVG_DEPTH`] or
/// that instantiates more than [`MAX_INSTANCED_ELEMENTS`] elements through
/// references, before any XML parser or renderer recurses through it.
///
/// usvg expands a `<use>` into a copy of its target, and a pattern, mask,
/// clip path, filter or gradient is resolved the same way, so the depth the
/// renderer sees is the document depth plus the depth of everything
/// referenced along the way. The scan builds a flat element table (one pass
/// over the bytes, no recursion) with each element's `id` and the targets of
/// its `href`, `xlink:href` and `url(#id)` references, then walks the
/// expanded tree depth first. That walk is itself bounded by the depth cap,
/// so its recursion is at most [`MAX_SVG_DEPTH`] frames.
///
/// References are seen as the XML parser sees them: attribute values have
/// their predefined entities, character references and DOCTYPE internal
/// entities decoded first, and a reference to an undeclared entity, or one
/// nested deeper than [`MAX_ENTITY_DEPTH`], is refused, as is any general
/// entity used in element content (it could expand to markup). References
/// that arrive through CSS (`<style>` text, CDATA included) are attached to
/// every element the rule's selector matches, with the same selector engine
/// usvg uses; a pseudo-class other than `first-child` is treated as matching,
/// which can only add references.
///
/// A reference cycle is refused. A reference to an id that does not exist,
/// or to something outside the document, is skipped: usvg skips it too, so
/// it adds no depth. A document the scan cannot follow to its end (an
/// unterminated tag or comment) is refused; the parser would reject it
/// anyway, and refusing keeps a confused scan from waving through a deep
/// document. An entity whose value holds markup could add depth the scan
/// cannot see, so it is refused.
fn check_depth(path: &Path, data: &[u8]) -> Result<(), ThumbError> {
    scan(data)
        .and_then(|mut doc| {
            doc.apply_css()?;
            doc.check()
        })
        .map_err(|reason| ThumbError::decode(path, reason))
}

type Bytes<'a> = Cow<'a, [u8]>;
type Entities<'a> = HashMap<&'a [u8], &'a [u8]>;

/// One element of the scanned document.
struct Element<'a> {
    parent: Option<usize>,
    prev_sibling: Option<usize>,
    children: Vec<usize>,
    /// Local name (after any prefix).
    name: &'a [u8],
    /// Attributes, kept only when the document has a style sheet to match.
    attrs: Vec<(&'a [u8], Bytes<'a>)>,
    /// Ids this element refers to.
    refs: Vec<Vec<u8>>,
    /// Index into `Doc::styles` when this is a `<style>` element.
    style: Option<usize>,
}

struct Doc<'a> {
    elements: Vec<Element<'a>>,
    roots: Vec<usize>,
    by_id: HashMap<Vec<u8>, Vec<usize>>,
    /// Text of each `<style>` element, entities decoded, CDATA literal.
    styles: Vec<String>,
}

/// An element as simplecss's selector matching sees it.
#[derive(Clone, Copy)]
struct ElementRef<'e, 'a> {
    elements: &'e [Element<'a>],
    index: usize,
}

impl ElementRef<'_, '_> {
    fn at(&self, index: usize) -> Self {
        ElementRef {
            elements: self.elements,
            index,
        }
    }
}

impl simplecss::Element for ElementRef<'_, '_> {
    fn parent_element(&self) -> Option<Self> {
        self.elements[self.index].parent.map(|i| self.at(i))
    }

    fn prev_sibling_element(&self) -> Option<Self> {
        self.elements[self.index].prev_sibling.map(|i| self.at(i))
    }

    fn has_local_name(&self, name: &str) -> bool {
        self.elements[self.index].name == name.as_bytes()
    }

    fn attribute_matches(
        &self,
        local_name: &str,
        operator: simplecss::AttributeOperator<'_>,
    ) -> bool {
        let found = self.elements[self.index]
            .attrs
            .iter()
            .find(|(name, _)| *name == local_name.as_bytes());
        match found {
            None => false,
            Some((_, value)) => std::str::from_utf8(value).map_or(true, |v| operator.matches(v)),
        }
    }

    fn pseudo_class_matches(&self, class: simplecss::PseudoClass<'_>) -> bool {
        match class {
            simplecss::PseudoClass::FirstChild => self.elements[self.index].prev_sibling.is_none(),
            _ => true,
        }
    }
}

impl Doc<'_> {
    /// Adds the references in style rules to every element they select.
    fn apply_css(&mut self) -> Result<(), String> {
        if self.styles.is_empty() {
            return Ok(());
        }
        let mut sheet = simplecss::StyleSheet::new();
        for text in &self.styles {
            sheet.parse_more(text);
        }
        let mut additions: Vec<(usize, Vec<Vec<u8>>)> = Vec::new();
        let mut rules_with_refs = 0usize;
        for rule in &sheet.rules {
            let mut ids = Vec::new();
            for declaration in &rule.declarations {
                collect_urls(declaration.value.as_bytes(), &mut ids);
            }
            if ids.is_empty() {
                continue;
            }
            rules_with_refs += 1;
            if rules_with_refs.saturating_mul(self.elements.len()) > MAX_CSS_MATCHES {
                return Err("SVG style sheet with too many rules using references".to_string());
            }
            for index in 0..self.elements.len() {
                let element = ElementRef {
                    elements: &self.elements,
                    index,
                };
                if rule.selector.matches(&element) {
                    additions.push((index, ids.clone()));
                }
            }
        }
        for (index, ids) in additions {
            self.elements[index].refs.extend(ids);
        }
        Ok(())
    }

    fn check(&self) -> Result<(), String> {
        let mut instanced = 0usize;
        let mut path = Vec::new();
        for &root in &self.roots {
            self.visit(root, 1, false, &mut path, &mut instanced)?;
        }
        Ok(())
    }

    /// Visits element `i` at effective depth `depth`; `path` holds the
    /// reference targets being expanded, innermost last.
    fn visit(
        &self,
        i: usize,
        depth: usize,
        instance: bool,
        path: &mut Vec<usize>,
        instanced: &mut usize,
    ) -> Result<(), String> {
        if depth > MAX_SVG_DEPTH {
            return Err(format!("SVG nested deeper than {MAX_SVG_DEPTH} elements"));
        }
        if instance {
            *instanced += 1;
            if *instanced > MAX_INSTANCED_ELEMENTS {
                return Err(format!(
                    "SVG references expand to more than {MAX_INSTANCED_ELEMENTS} elements"
                ));
            }
        }
        let element = &self.elements[i];
        for target in element
            .refs
            .iter()
            .filter_map(|r| self.by_id.get(r.as_slice()))
        {
            for &t in target {
                if path.contains(&t) || t == i {
                    // With one element of that id the reference is a cycle.
                    // With several, which one usvg resolves is not known
                    // here (icon sets reuse a name for a shape and its
                    // gradient), so the edge back into the path is skipped.
                    if target.len() == 1 {
                        return Err("SVG references form a cycle".to_string());
                    }
                    continue;
                }
                path.push(t);
                let result = self.visit(t, depth + 1, true, path, instanced);
                path.pop();
                result?;
            }
        }
        for &child in &element.children {
            self.visit(child, depth + 1, instance, path, instanced)?;
        }
        Ok(())
    }
}

fn scan(data: &[u8]) -> Result<Doc<'_>, String> {
    const UNFINISHED: &str = "SVG ends inside a tag, comment or declaration";
    let find = |from: usize, needle: &[u8]| {
        data.get(from..)
            .and_then(|rest| rest.windows(needle.len()).position(|w| w == needle))
            .map(|p| from + p + needle.len())
            .ok_or_else(|| UNFINISHED.to_string())
    };
    // Attributes are needed only to match selectors, and only a document
    // with a `<style>` element has any.
    let has_style = data
        .windows(6)
        .any(|w| w == b"<style" || w.starts_with(b":style"));
    let mut doc = Doc {
        elements: Vec::new(),
        roots: Vec::new(),
        by_id: HashMap::new(),
        styles: Vec::new(),
    };
    let mut entities = Entities::new();
    let mut open: Vec<usize> = Vec::new();
    let mut i = 0;
    while let Some(offset) = data
        .get(i..)
        .and_then(|r| r.iter().position(|&b| b == b'<'))
    {
        // Text between tags: style text is kept, other text may not use
        // general entities, which could expand to markup.
        let text = &data[i..i + offset];
        match open.last().and_then(|&cur| doc.elements[cur].style) {
            Some(style) => {
                let decoded = decode(text, &entities, 0)?;
                doc.styles[style].push_str(&String::from_utf8_lossy(&decoded));
            }
            None => check_text_entities(text)?,
        }
        i += offset;
        let rest = &data[i..];
        if rest.starts_with(b"<!--") {
            i = find(i + 4, b"-->")?;
        } else if rest.starts_with(b"<![CDATA[") {
            let end = find(i + 9, b"]]>")?;
            if let Some(style) = open.last().and_then(|&cur| doc.elements[cur].style) {
                doc.styles[style].push_str(&String::from_utf8_lossy(&data[i + 9..end - 3]));
            }
            i = end;
        } else if rest.starts_with(b"<?") {
            i = find(i + 2, b"?>")?;
        } else if rest.starts_with(b"<!") {
            let end = skip_declaration(data, i + 2)?;
            collect_entities(&data[i..end], &mut entities);
            i = end;
        } else if rest.starts_with(b"</") {
            open.pop();
            i = find(i + 2, b">")?;
        } else {
            let tag = parse_tag(data, i + 1, &entities, has_style)?;
            if open.len() + 1 > MAX_SVG_DEPTH {
                return Err(format!("SVG nested deeper than {MAX_SVG_DEPTH} elements"));
            }
            if doc.elements.len() >= MAX_ELEMENTS {
                return Err(format!("SVG has more than {MAX_ELEMENTS} elements"));
            }
            let index = doc.elements.len();
            let parent = open.last().copied();
            let prev_sibling = match parent {
                Some(p) => doc.elements[p].children.last().copied(),
                None => doc.roots.last().copied(),
            };
            match parent {
                Some(p) => doc.elements[p].children.push(index),
                None => doc.roots.push(index),
            }
            if let Some(id) = tag.id {
                doc.by_id.entry(id).or_default().push(index);
            }
            let style = (tag.name == b"style" && !tag.self_closing).then(|| {
                doc.styles.push(String::new());
                doc.styles.len() - 1
            });
            doc.elements.push(Element {
                parent,
                prev_sibling,
                children: Vec::new(),
                name: tag.name,
                attrs: tag.attrs,
                refs: tag.refs,
                style,
            });
            if !tag.self_closing {
                open.push(index);
            }
            i = tag.end;
        }
    }
    Ok(doc)
}

struct Tag<'a> {
    end: usize,
    self_closing: bool,
    name: &'a [u8],
    id: Option<Vec<u8>>,
    refs: Vec<Vec<u8>>,
    attrs: Vec<(&'a [u8], Bytes<'a>)>,
}

/// Parses a start tag whose name begins at `from`: its attributes, of which
/// `id`, `href` (any prefix) and anything holding `url(#id)` matter here.
/// Values are decoded as the XML parser decodes them. A `>` inside a quoted
/// value does not end the tag.
fn parse_tag<'a>(
    data: &'a [u8],
    from: usize,
    entities: &Entities<'a>,
    keep_attrs: bool,
) -> Result<Tag<'a>, String> {
    const MALFORMED: &str = "malformed SVG tag";
    let is_space = |b: u8| matches!(b, b' ' | b'\t' | b'\n' | b'\r');
    let mut j = from;
    while j < data.len() && !is_space(data[j]) && !matches!(data[j], b'>' | b'/') {
        j += 1;
    }
    let qualified = &data[from..j];
    let mut tag = Tag {
        end: 0,
        self_closing: false,
        name: qualified.rsplit(|&b| b == b':').next().unwrap_or(qualified),
        id: None,
        refs: Vec::new(),
        attrs: Vec::new(),
    };
    loop {
        while j < data.len() && is_space(data[j]) {
            j += 1;
        }
        match data.get(j) {
            None => return Err(MALFORMED.to_string()),
            Some(b'>') => {
                tag.end = j + 1;
                return Ok(tag);
            }
            Some(b'/') if data.get(j + 1) == Some(&b'>') => {
                tag.end = j + 2;
                tag.self_closing = true;
                return Ok(tag);
            }
            Some(b'/') => return Err(MALFORMED.to_string()),
            Some(_) => {}
        }
        let name_start = j;
        while j < data.len() && !is_space(data[j]) && !matches!(data[j], b'=' | b'>' | b'/') {
            j += 1;
        }
        let name = &data[name_start..j];
        while j < data.len() && is_space(data[j]) {
            j += 1;
        }
        if data.get(j) != Some(&b'=') {
            return Err(MALFORMED.to_string());
        }
        j += 1;
        while j < data.len() && is_space(data[j]) {
            j += 1;
        }
        let quote = match data.get(j) {
            Some(&q) if q == b'"' || q == b'\'' => q,
            _ => return Err(MALFORMED.to_string()),
        };
        let value_start = j + 1;
        let value_end = data[value_start..]
            .iter()
            .position(|&b| b == quote)
            .map(|p| value_start + p)
            .ok_or_else(|| MALFORMED.to_string())?;
        let value = decode(&data[value_start..value_end], entities, 0)?;
        j = value_end + 1;

        let local = name.rsplit(|&b| b == b':').next().unwrap_or(name);
        if local == b"id" {
            tag.id = Some(value.to_vec());
        } else if local == b"href" {
            if let Some(target) = value.trim_ascii().strip_prefix(b"#") {
                tag.refs.push(target.to_vec());
            }
        }
        collect_urls(&value, &mut tag.refs);
        if keep_attrs {
            tag.attrs.push((name, value));
        }
    }
}

/// Adds the id of every `url(#id)` in `text` to `refs`.
fn collect_urls(text: &[u8], refs: &mut Vec<Vec<u8>>) {
    let mut rest = text;
    while let Some(p) = rest.windows(4).position(|w| w == b"url(") {
        rest = &rest[p + 4..];
        let inner = rest.trim_ascii_start();
        let inner = inner
            .strip_prefix(b"\"")
            .or(inner.strip_prefix(b"'"))
            .unwrap_or(inner);
        if let Some(id) = inner.strip_prefix(b"#") {
            let len = id
                .iter()
                .position(|&b| matches!(b, b')' | b'"' | b'\'' | b' ' | b'\t' | b'\n' | b'\r'))
                .unwrap_or(id.len());
            refs.push(id[..len].to_vec());
        }
    }
}

/// Records the internal general entities of a DOCTYPE declaration. External
/// entities and parameter entities are not recorded, so a reference to one
/// is refused as undeclared. The first declaration of a name wins, as in XML.
fn collect_entities<'a>(decl: &'a [u8], entities: &mut Entities<'a>) {
    const OPEN: &[u8] = b"<!ENTITY";
    let mut rest = decl;
    while let Some(p) = rest.windows(OPEN.len()).position(|w| w == OPEN) {
        let after = rest[p + OPEN.len()..].trim_ascii_start();
        rest = after;
        if after.starts_with(b"%") {
            continue;
        }
        let name_len = after
            .iter()
            .position(|b| b.is_ascii_whitespace())
            .unwrap_or(after.len());
        let (name, tail) = after.split_at(name_len);
        let tail = tail.trim_ascii_start();
        if let Some(&quote) = tail.first().filter(|&&b| b == b'"' || b == b'\'') {
            if let Some(end) = tail[1..].iter().position(|&b| b == quote) {
                entities.entry(name).or_insert(&tail[1..1 + end]);
                rest = &tail[end + 2..];
            }
        }
    }
}

/// Refuses a general entity reference in element content, where it could
/// expand to markup the scan does not see. Predefined entities and character
/// references are text.
fn check_text_entities(text: &[u8]) -> Result<(), String> {
    let mut rest = text;
    while let Some(p) = rest.iter().position(|&b| b == b'&') {
        rest = &rest[p + 1..];
        let end = rest.iter().position(|&b| b == b';').unwrap_or(rest.len());
        let name = &rest[..end];
        if !(name.starts_with(b"#") || PREDEFINED.iter().any(|(n, _)| *n == name)) {
            return Err("SVG uses a general entity in element content".to_string());
        }
    }
    Ok(())
}

/// XML 1.0 section 4.6 predefined entities.
const PREDEFINED: [(&[u8], u8); 5] = [
    (b"lt", b'<'),
    (b"gt", b'>'),
    (b"amp", b'&'),
    (b"apos", b'\''),
    (b"quot", b'"'),
];

/// Decodes predefined entities, character references and internal entities
/// the way an XML parser does in an attribute value or in text. An undeclared
/// entity, a malformed reference, entities nested deeper than
/// [`MAX_ENTITY_DEPTH`] and an expansion over [`MAX_DECODED_BYTES`] are
/// errors.
fn decode<'a>(raw: &'a [u8], entities: &Entities<'_>, depth: usize) -> Result<Bytes<'a>, String> {
    if !raw.contains(&b'&') {
        return Ok(Cow::Borrowed(raw));
    }
    let mut out = Vec::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(p) = rest.iter().position(|&b| b == b'&') {
        out.extend_from_slice(&rest[..p]);
        rest = &rest[p + 1..];
        let end = rest
            .iter()
            .take(MAX_ENTITY_NAME + 1)
            .position(|&b| b == b';')
            .ok_or("malformed entity or character reference in SVG")?;
        let name = &rest[..end];
        rest = &rest[end + 1..];
        if let Some(number) = name.strip_prefix(b"#") {
            let (digits, radix) = match number.strip_prefix(b"x") {
                Some(hex) => (hex, 16),
                None => (number, 10),
            };
            let code = std::str::from_utf8(digits)
                .ok()
                .and_then(|d| u32::from_str_radix(d, radix).ok())
                .and_then(char::from_u32)
                .ok_or("invalid character reference in SVG")?;
            let mut buf = [0u8; 4];
            out.extend_from_slice(code.encode_utf8(&mut buf).as_bytes());
        } else if let Some((_, byte)) = PREDEFINED.iter().find(|(n, _)| *n == name) {
            out.push(*byte);
        } else if let Some(value) = entities.get(name) {
            if depth >= MAX_ENTITY_DEPTH {
                return Err("SVG entities nested too deeply".to_string());
            }
            out.extend_from_slice(&decode(value, entities, depth + 1)?);
        } else {
            return Err("SVG uses an undeclared entity".to_string());
        }
        if out.len() > MAX_DECODED_BYTES {
            return Err("SVG entity expansion too large".to_string());
        }
    }
    out.extend_from_slice(rest);
    Ok(Cow::Owned(out))
}

/// End of a `<!...>` declaration (DOCTYPE) starting after `<!`, honouring
/// quoted strings, comments, processing instructions and the bracketed
/// internal subset. `Err` when a quoted value holds `<`, which only an
/// entity with markup does.
fn skip_declaration(data: &[u8], from: usize) -> Result<usize, String> {
    let mut quote = None;
    let mut brackets = 0usize;
    let mut j = from;
    while j < data.len() {
        let b = data[j];
        match quote {
            Some(q) if b == q => quote = None,
            Some(_) if b == b'<' => return Err("SVG entity containing markup".to_string()),
            Some(_) => {}
            None => match b {
                b'"' | b'\'' => quote = Some(b),
                b'[' => brackets += 1,
                b']' => brackets = brackets.saturating_sub(1),
                b'>' if brackets == 0 => return Ok(j + 1),
                b'<' if data[j..].starts_with(b"<!--") => {
                    let p = data[j + 4..].windows(3).position(|w| w == b"-->");
                    j += 4 + p.ok_or("SVG ends inside a comment")? + 2;
                }
                b'<' if data[j..].starts_with(b"<?") => {
                    let p = data[j + 2..].windows(2).position(|w| w == b"?>");
                    j += 2 + p.ok_or("SVG ends inside a processing instruction")? + 1;
                }
                _ => {}
            },
        }
        j += 1;
    }
    Err("SVG ends inside a declaration".to_string())
}

fn render_svg(path: &Path, fit: u32) -> Result<Rendered, ThumbError> {
    let mut data = Vec::new();
    File::open(path)
        .and_then(|f| f.take(MAX_INPUT_BYTES + 1).read_to_end(&mut data))
        .map_err(|e| ThumbError::io(path, e))?;
    let dir = path.parent().unwrap_or(Path::new(".")).to_path_buf();
    let target = Target {
        side: fit,
        enlarge: false,
    };
    Ok(guarded_svg(path, data, Some(dir), target)?.image)
}

/// An SVG drawn from bytes alone.
pub struct SvgImage {
    /// The document's size, in CSS pixels.
    pub width: f64,
    pub height: f64,
    /// The size of `rgba`, straight alpha, rows from the top.
    pub image_width: u32,
    pub image_height: u32,
    pub rgba: Vec<u8>,
    /// How many pictures it points to were left out.
    pub refused: usize,
}

/// Draws the SVG `data` with its longer side `side` pixels. Nothing outside
/// `data` is read: what it points to by path or address is left out and
/// counted.
pub fn draw_svg_bytes(data: &[u8], side: u32) -> Result<SvgImage, ThumbError> {
    let target = Target {
        side: side.clamp(1, MAX_SIDE),
        enlarge: true,
    };
    let drawn = guarded_svg(Path::new("SVG"), data.to_vec(), None, target)?;
    Ok(SvgImage {
        width: drawn.size.0,
        height: drawn.size.1,
        image_width: drawn.image.width,
        image_height: drawn.image.height,
        rgba: drawn.image.rgba,
        refused: drawn.refused,
    })
}

/// How large to draw: within `side` pixels each way, or filling it when
/// `enlarge`.
#[derive(Clone, Copy)]
struct Target {
    side: u32,
    enlarge: bool,
}

struct Drawn {
    image: Rendered,
    size: (f64, f64),
    refused: usize,
}

/// Checks `data` and draws it. `path` names it in errors.
fn guarded_svg(
    path: &Path,
    data: Vec<u8>,
    dir: Option<PathBuf>,
    target: Target,
) -> Result<Drawn, ThumbError> {
    if data.len() as u64 > MAX_INPUT_BYTES {
        return Err(ThumbError::decode(path, "SVG larger than the size limit"));
    }
    // usvg inflates anything starting with the gzip magic without a cap on
    // the output, so compressed SVG is refused here whatever the features.
    if data.starts_with(&[0x1f, 0x8b]) {
        return Err(ThumbError::decode(path, "compressed SVG is not supported"));
    }
    check_depth(path, &data)?;
    // Parsing and drawing recurse once per nesting level, so they run on a
    // thread with a stack of known size and the caller's stack never matters.
    let owned_path = path.to_path_buf();
    let worker = std::thread::Builder::new()
        .name("kernkraft-svg".to_string())
        .stack_size(RENDER_STACK_BYTES)
        .spawn(move || draw_svg(&owned_path, &data, dir, target))
        .map_err(|e| ThumbError::io(path, e))?;
    worker
        .join()
        .unwrap_or_else(|_| Err(ThumbError::decode(path, "the SVG renderer panicked")))
}

fn draw_svg(
    path: &Path,
    data: &[u8],
    dir: Option<PathBuf>,
    target: Target,
) -> Result<Drawn, ThumbError> {
    let refused = Arc::new(AtomicUsize::new(0));
    let options = usvg::Options::default();
    let resolvers = usvg::Resolvers {
        image_href: href_resolver(dir, Arc::clone(&refused)),
        font: fonts(),
    };
    let tree = usvg::Tree::from_data(data, &options, &resolvers)
        .map_err(|e| ThumbError::decode(path, e))?;

    let size = tree.size();
    let (w, h) = (size.width(), size.height());
    let fit = target.side;
    let mut scale = (fit as f32 / w).min(fit as f32 / h);
    if !target.enlarge {
        scale = scale.min(1.0);
    }
    let out_w = ((w * scale).round() as u32).clamp(1, fit);
    let out_h = ((h * scale).round() as u32).clamp(1, fit);
    let mut pixmap =
        Pixmap::new(out_w, out_h).ok_or_else(|| ThumbError::decode(path, "empty render target"))?;
    resvg::render(
        &tree,
        Transform::from_scale(out_w as f32 / w, out_h as f32 / h),
        &mut pixmap.as_mut(),
    );
    // tiny-skia stores premultiplied alpha; PNG stores straight alpha.
    let mut rgba = Vec::with_capacity(pixmap.pixels().len() * 4);
    for pixel in pixmap.pixels() {
        let c = pixel.demultiply();
        rgba.extend_from_slice(&[c.red(), c.green(), c.blue(), c.alpha()]);
    }
    Ok(Drawn {
        image: Rendered {
            width: out_w,
            height: out_h,
            rgba,
        },
        size: (f64::from(w), f64::from(h)),
        refused: refused.load(Ordering::Relaxed),
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::sync::mpsc;
    use std::time::Duration;

    use super::*;

    #[test]
    fn the_smallest_reduced_size_that_covers_the_thumbnail_is_chosen() {
        // A 6000 pixel photo: an eighth is 750, past 256 and 128.
        assert_eq!(jpeg_scale(6000, 256), Some(JpegScale::Eighth));
        // 1500 pixels: an eighth is 188, under 256; a quarter is 375.
        assert_eq!(jpeg_scale(1500, 128), Some(JpegScale::Eighth));
        assert_eq!(jpeg_scale(1500, 256), Some(JpegScale::Quarter));
        // 300 pixels for 256: seven eighths is 263, six eighths 225.
        assert_eq!(jpeg_scale(300, 256), Some(JpegScale::SevenEighths));
        // At or under the thumbnail size, and just over it, only the full
        // size covers it.
        assert_eq!(jpeg_scale(256, 256), None);
        assert_eq!(jpeg_scale(100, 256), None);
        assert_eq!(jpeg_scale(258, 256), None);
        // The side rounds up, as the decoder rounds it.
        assert_eq!(jpeg_scale(1017, 128), Some(JpegScale::Eighth));
    }

    #[test]
    fn a_hold_waits_until_it_fits_beside_the_others() {
        let budget: &'static Budget = Box::leak(Box::new(Budget::new(100)));
        let first = budget.hold(60);
        let (sent, got) = mpsc::channel();
        let waiter = std::thread::spawn(move || {
            let _second = budget.hold(60);
            sent.send(()).unwrap();
        });
        assert!(got.recv_timeout(Duration::from_millis(200)).is_err());
        drop(first);
        got.recv_timeout(Duration::from_secs(5)).unwrap();
        waiter.join().unwrap();
        assert_eq!(*budget.used.lock().unwrap(), 0);
    }

    #[test]
    fn a_hold_over_the_limit_runs_alone() {
        let budget = Budget::new(100);
        let big = budget.hold(500);
        assert_eq!(*budget.used.lock().unwrap(), 500);
        drop(big);
        let small = budget.hold(40);
        let other = budget.hold(60);
        assert_eq!(*budget.used.lock().unwrap(), 100);
        drop((small, other));
    }
}
