// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Local images inlined as `data:` URIs, the one kind of image the preview
//! page loads, whether the document writes them in Markdown or as an
//! `<img>` tag in raw HTML, with Kern Android's rules: a relative `src` is
//! read from the document's folder (`../` as on disk, a leading `/` from the
//! folder itself), the extension decides the type, and an image is at most
//! [`Limits::max_image_bytes`], and all of them together at most
//! [`Limits::max_total_bytes`]. A file written more than once is read once.
//! Nothing on the network is fetched. A rejected image is reported on its
//! line and gets `src="data:,"`, which fails to load, so the page puts its
//! labelled placeholder there.

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::Read;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use rustix::fs::OFlags;

use crate::html_images::img_sources;
use crate::parse::{Kind, NodeId, Tree, ROOT};
use crate::{Limits, Problem, ProblemKind};

/// What a rejected image's `src` becomes.
const REJECTED: &str = "data:,";

/// Rewrites the `src` of every image in `tree`, Markdown images and the
/// `<img>` tags of raw HTML alike, and returns the problems, in document
/// order.
pub(crate) fn inline_images(
    tree: &mut Tree,
    base_dir: Option<&Path>,
    limits: &Limits,
) -> Vec<Problem> {
    let mut problems = Vec::new();
    let mut reader = Reader {
        base_dir,
        limits,
        read: HashMap::new(),
        used: 0,
    };
    for id in images(tree) {
        let line = u32::try_from(tree.nodes[id].start.line).unwrap_or(u32::MAX);
        let mut report = |line: u32, problem: Option<(ProblemKind, String)>| {
            if let Some((kind, message)) = problem {
                problems.push(Problem {
                    lines: (line, line),
                    kind,
                    message,
                });
            }
        };
        match &mut tree.nodes[id].kind {
            Kind::Image { url, .. } => {
                let (src, problem) = reader.resolve(url);
                report(line, problem);
                if let Some(src) = src {
                    *url = src;
                }
            }
            // Each tag is reported on its own line.
            Kind::HtmlBlock { literal } | Kind::HtmlInline(literal) => {
                // The tags come in order, so the line breaks before each are
                // counted on from the last problem's, and only for a problem.
                let mut counted = (0, 0u32);
                *literal = inline_html(literal, &mut reader, |offset, problem| {
                    if problem.is_some() {
                        let more = literal_lines(&literal[counted.0..offset]);
                        counted = (offset, counted.1.saturating_add(more));
                    }
                    report(line.saturating_add(counted.1), problem);
                });
            }
            _ => {}
        }
    }
    problems
}

/// `html` with the `src` of each of its `<img>` tags resolved as a Markdown
/// image's; `report` gets each problem with the byte offset of its tag's
/// `src` in `html`.
fn inline_html(
    html: &str,
    reader: &mut Reader<'_>,
    mut report: impl FnMut(usize, Option<(ProblemKind, String)>),
) -> String {
    let mut out = String::with_capacity(html.len());
    let mut copied = 0;
    for img in img_sources(html) {
        let (src, problem) = reader.resolve(&img.value);
        report(img.span.start, problem);
        if let Some(src) = src {
            out.push_str(&html[copied..img.span.start]);
            // A resolved `src` is a `data:` URI, which holds no quote.
            out.push('"');
            out.push_str(&src);
            out.push('"');
            copied = img.span.end;
        }
    }
    out.push_str(&html[copied..]);
    out
}

/// The number of line breaks in `text`.
fn literal_lines(text: &str) -> u32 {
    let count = text.bytes().filter(|&b| b == b'\n').count();
    u32::try_from(count).unwrap_or(u32::MAX)
}

/// The images of `tree` and its raw HTML, in document order.
fn images(tree: &Tree) -> Vec<NodeId> {
    let mut out = Vec::new();
    let mut stack = vec![ROOT];
    while let Some(id) = stack.pop() {
        if matches!(
            tree.nodes[id].kind,
            Kind::Image { .. } | Kind::HtmlBlock { .. } | Kind::HtmlInline(_)
        ) {
            out.push(id);
        }
        let from = stack.len();
        stack.extend(tree.children(id));
        stack[from..].reverse();
    }
    out
}

/// What one render has read, so a file written more than once is read
/// once, and how many image bytes its body holds so far.
struct Reader<'a> {
    base_dir: Option<&'a Path>,
    limits: &'a Limits,
    /// Each file read, by its canonical path: its `data:` URI and its size.
    read: HashMap<PathBuf, (Rc<str>, u64)>,
    /// The image bytes inlined so far.
    used: u64,
}

impl Reader<'_> {
    /// The new `src` for an image written as `src` (none to keep it), and
    /// the problem with it.
    fn resolve(&mut self, src: &str) -> (Option<String>, Option<(ProblemKind, String)>) {
        let reject = |kind, message| (Some(REJECTED.to_owned()), Some((kind, message)));
        if src.is_empty() || src.starts_with('#') || has_scheme(src, "data") {
            return (None, None);
        }
        if src.starts_with("//") || scheme(src).is_some() {
            return reject(
                ProblemKind::ImageRemote,
                format!("The preview does not load images from the network: {src}"),
            );
        }
        let Some(base_dir) = self.base_dir else {
            return (
                None,
                Some((
                    ProblemKind::ImageMissing,
                    format!("Image not found, the document has no folder: {src}"),
                )),
            );
        };
        let Some(path) = decode_path(src) else {
            return reject(ProblemKind::ImageMissing, format!("Image not found: {src}"));
        };
        let Some(mime) = mime_for(&path) else {
            return reject(
                ProblemKind::ImageType,
                format!("Not an image type the preview shows: {src}"),
            );
        };
        let file = base_dir.join(path.trim_start_matches('/'));
        let (uri, size) = match self.read(&file, mime) {
            Ok(found) => found,
            Err(Unread::Missing) => {
                return reject(ProblemKind::ImageMissing, format!("Image not found: {src}"))
            }
            Err(Unread::TooLarge) => {
                return reject(
                    ProblemKind::ImageTooLarge,
                    format!(
                        "Image larger than {} bytes, the most the preview shows: {src}",
                        self.limits.max_image_bytes
                    ),
                )
            }
        };
        match self.used.checked_add(size) {
            Some(used) if used <= self.limits.max_total_bytes => {
                self.used = used;
                (Some(uri.as_ref().to_owned()), None)
            }
            _ => reject(
                ProblemKind::ImageTooLarge,
                format!(
                    "Images past {} bytes in all, the most the preview shows: {src}",
                    self.limits.max_total_bytes
                ),
            ),
        }
    }

    /// The `data:` URI and size of the image at `file`, read once per
    /// render.
    fn read(&mut self, file: &Path, mime: &str) -> Result<(Rc<str>, u64), Unread> {
        let key = std::fs::canonicalize(file).ok();
        if let Some(found) = key.as_ref().and_then(|key| self.read.get(key)) {
            return Ok(found.clone());
        }
        let bytes = read_image(file, self.limits.max_image_bytes)?;
        let size = bytes.len() as u64;
        let uri: Rc<str> = format!("data:{mime};base64,{}", base64(&bytes)).into();
        if let Some(key) = key {
            self.read.insert(key, (Rc::clone(&uri), size));
        }
        Ok((uri, size))
    }
}

/// The URL scheme of `src` (`https`, `mailto`, ...), if it has one.
pub(crate) fn scheme(src: &str) -> Option<&str> {
    let colon = src.find(':')?;
    let name = &src[..colon];
    let mut chars = name.chars();
    (chars.next()?.is_ascii_alphabetic()
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-')))
    .then_some(name)
}

fn has_scheme(src: &str, name: &str) -> bool {
    scheme(src).is_some_and(|s| s.eq_ignore_ascii_case(name))
}

/// The file path of a relative `src`: without its query and fragment, with
/// `%` escapes decoded (a `+` stays a `+`). `None` when the escapes do not
/// make UTF-8 text.
pub(crate) fn decode_path(src: &str) -> Option<String> {
    percent_decode(src.split(['?', '#']).next().unwrap_or(src))
}

/// `text` with its `%` escapes decoded; `None` when they do not make UTF-8
/// text.
pub(crate) fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = bytes.get(i + 1..i + 3)?;
            let hex = std::str::from_utf8(hex).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// The type the extension of `path` names, among those the preview shows.
fn mime_for(path: &str) -> Option<&'static str> {
    let name = path.rsplit('/').next().unwrap_or(path);
    let (_, extension) = name.rsplit_once('.')?;
    Some(match extension.to_ascii_lowercase().as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "bmp" => "image/bmp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        _ => return None,
    })
}

enum Unread {
    Missing,
    TooLarge,
}

/// The bytes of the regular file at `path`, at most `max`. The path is first
/// opened with `O_PATH`, which gives a handle without opening the file itself
/// (open(2)), so a device or a FIFO is refused without being touched. The
/// file is then read through that handle, so it is the one that was checked.
fn read_image(path: &Path, max: u64) -> Result<Vec<u8>, Unread> {
    let found = OpenOptions::new()
        .read(true)
        .custom_flags(OFlags::PATH.bits() as i32)
        .open(path)
        .map_err(|_| Unread::Missing)?;
    let meta = found.metadata().map_err(|_| Unread::Missing)?;
    if !meta.is_file() {
        return Err(Unread::Missing);
    }
    if meta.len() > max {
        return Err(Unread::TooLarge);
    }
    // proc(5): opening this link opens what the descriptor refers to,
    // whatever `path` names by now.
    let file =
        File::open(format!("/proc/self/fd/{}", found.as_raw_fd())).map_err(|_| Unread::Missing)?;
    let mut bytes = Vec::with_capacity(usize::try_from(meta.len()).unwrap_or(0) + 1);
    file.take(max.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|_| Unread::Missing)?;
    // The file grew after it was measured.
    if bytes.len() as u64 > max {
        return Err(Unread::TooLarge);
    }
    Ok(bytes)
}

/// Standard base64 (RFC 4648, with `=` padding).
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for (i, shift) in [18, 12, 6, 0].into_iter().enumerate() {
            if i <= chunk.len() {
                out.push(char::from(ALPHABET[(n >> shift) as usize & 63]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{base64, decode_path, mime_for, scheme};

    /// RFC 4648, section 10.
    #[test]
    fn base64_test_vectors() {
        for (plain, encoded) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64(plain.as_bytes()), encoded);
        }
    }

    #[test]
    fn paths_and_types() {
        assert_eq!(
            decode_path("my%20pic.png?x=1#y").as_deref(),
            Some("my pic.png")
        );
        assert_eq!(decode_path("a+b.png").as_deref(), Some("a+b.png"));
        assert_eq!(decode_path("bad%zz.png"), None);
        assert_eq!(decode_path("bad%ff.png"), None);
        assert_eq!(mime_for("x/Photo.JPG"), Some("image/jpeg"));
        assert_eq!(mime_for("dir.png/file"), None);
        assert_eq!(mime_for("x.tiff"), None);
        assert_eq!(scheme("https://x"), Some("https"));
        assert_eq!(scheme("C:/x"), Some("C"));
        assert_eq!(scheme("a/b:c"), None);
    }
}
