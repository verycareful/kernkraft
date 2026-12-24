// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A new book, with what EPUB 3.3 requires and an NCX for older readers, and
//! the source of a new chapter.

use kernkraft_opc::{Archive, Limits};

use crate::container::{CONTAINER, MIMETYPE, MIMETYPE_CONTENT};
use crate::markup::escape;
use crate::package::{DC, NCX_TYPE, XHTML_TYPE};
use crate::EpubError;

/// What a new book is called and by whom; the title of its first chapter is
/// the app's, in the reader's language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewBook {
    pub title: String,
    pub author: String,
    /// A BCP 47 tag, such as `en` or `hi`.
    pub language: String,
    pub chapter_title: String,
}

const FOLDER: &str = "EPUB";
/// The size of a UUID, in bytes (RFC 9562 section 4).
const UUID_BYTES: usize = 16;

/// Whether `tag` is made as a BCP 47 language tag is: letters and digits in
/// parts joined by hyphens.
pub(crate) fn is_language(tag: &str) -> bool {
    !tag.is_empty()
        && tag
            .split('-')
            .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_alphanumeric()))
}

/// The time now in UTC, as EPUB 3.3 section 5.5.5 writes it.
pub(crate) fn now() -> String {
    jiff::Timestamp::now()
        .strftime("%Y-%m-%dT%H:%M:%SZ")
        .to_string()
}

/// A random UUID (RFC 9562 section 5.4) as a URN.
fn identifier() -> Result<String, EpubError> {
    let mut bytes = [0u8; UUID_BYTES];
    getrandom::fill(&mut bytes)
        .map_err(|_| EpubError::Refused("no random number to name it by"))?;
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    Ok(format!(
        "urn:uuid:{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    ))
}

/// The source of a chapter holding its title and an empty paragraph.
pub(crate) fn chapter(title: &str, language: &str) -> String {
    let title = escape(title);
    let lang = match language {
        "" => String::new(),
        tag => format!(" lang=\"{0}\" xml:lang=\"{0}\"", escape(tag)),
    };
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE html>\n\
         <html xmlns=\"http://www.w3.org/1999/xhtml\"{lang}>\n<head>\n<meta charset=\"utf-8\"/>\n\
         <title>{title}</title>\n</head>\n<body>\n<h1>{title}</h1>\n<p></p>\n</body>\n</html>\n"
    )
}

/// The entries of a new book.
pub(crate) fn archive(book: &NewBook, limits: &Limits) -> Result<Archive, EpubError> {
    let title = book.title.trim();
    if title.is_empty() {
        return Err(EpubError::BadValue("an empty title".to_owned()));
    }
    if !is_language(&book.language) {
        return Err(EpubError::BadValue(format!(
            "the language {}",
            book.language
        )));
    }
    let id = identifier()?;
    let language = &book.language;
    let (title, author) = (escape(title), escape(book.author.trim()));
    let creator = match author.is_empty() {
        true => String::new(),
        false => format!("    <dc:creator>{author}</dc:creator>\n"),
    };
    let chapter_title = match book.chapter_title.trim() {
        "" => book.title.trim(),
        t => t,
    };
    let label = escape(chapter_title);
    let container = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <container version=\"1.0\" xmlns=\"urn:oasis:names:tc:opendocument:xmlns:container\">\n  \
         <rootfiles>\n    <rootfile full-path=\"{FOLDER}/package.opf\" \
         media-type=\"application/oebps-package+xml\"/>\n  </rootfiles>\n</container>\n"
    );
    let package = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\" unique-identifier=\"book-id\">\n  \
         <metadata xmlns:dc=\"{DC}\">\n    <dc:identifier id=\"book-id\">{id}</dc:identifier>\n    \
         <dc:title>{title}</dc:title>\n    <dc:language>{language}</dc:language>\n{creator}    \
         <meta property=\"dcterms:modified\">{}</meta>\n  </metadata>\n  <manifest>\n    \
         <item id=\"nav\" href=\"nav.xhtml\" media-type=\"{XHTML_TYPE}\" properties=\"nav\"/>\n    \
         <item id=\"ncx\" href=\"toc.ncx\" media-type=\"{NCX_TYPE}\"/>\n    \
         <item id=\"chapter-1\" href=\"chapter-1.xhtml\" media-type=\"{XHTML_TYPE}\"/>\n  \
         </manifest>\n  <spine toc=\"ncx\">\n    <itemref idref=\"chapter-1\"/>\n  </spine>\n</package>\n",
        now()
    );
    let nav = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE html>\n\
         <html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\">\n\
         <head>\n<meta charset=\"utf-8\"/>\n<title>{title}</title>\n</head>\n<body>\n\
         <nav epub:type=\"toc\">\n<ol>\n<li><a href=\"chapter-1.xhtml\">{label}</a></li>\n</ol>\n\
         </nav>\n</body>\n</html>\n"
    );
    let ncx = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <ncx xmlns=\"http://www.daisy.org/z3986/2005/ncx/\" version=\"2005-1\">\n<head>\n\
         <meta name=\"dtb:uid\" content=\"{id}\"/>\n</head>\n<docTitle><text>{title}</text></docTitle>\n\
         <navMap>\n<navPoint id=\"navpoint-1\" playOrder=\"1\"><navLabel><text>{label}</text></navLabel>\
         <content src=\"chapter-1.xhtml\"/></navPoint>\n</navMap>\n</ncx>\n"
    );
    let mut archive = Archive::empty(limits);
    archive.set(MIMETYPE, MIMETYPE_CONTENT.to_vec());
    archive.set(CONTAINER, container.into_bytes());
    archive.set(&format!("{FOLDER}/package.opf"), package.into_bytes());
    archive.set(&format!("{FOLDER}/nav.xhtml"), nav.into_bytes());
    archive.set(&format!("{FOLDER}/toc.ncx"), ncx.into_bytes());
    archive.set(
        &format!("{FOLDER}/chapter-1.xhtml"),
        chapter(chapter_title, language).into_bytes(),
    );
    Ok(archive)
}
