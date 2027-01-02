// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The OCF container (EPUB 3.3 section 4): where the package document is,
//! and whether the book is protected.

use kernkraft_opc::Archive;
use percent_encoding::percent_decode_str;

use crate::charset;
use crate::markup::{Dialect, Markup};
use crate::EpubError;

pub(crate) const CONTAINER: &str = "META-INF/container.xml";
pub(crate) const SIGNATURES: &str = "META-INF/signatures.xml";
pub(crate) const MIMETYPE: &str = "mimetype";
pub(crate) const MIMETYPE_CONTENT: &[u8] = b"application/epub+zip";
const ENCRYPTION: &str = "META-INF/encryption.xml";
/// The package document's media type (EPUB 3.3 appendix I.1).
const PACKAGE_TYPE: &str = "application/oebps-package+xml";
/// Font obfuscation, which is not protection (EPUB 3.3 section 4.4, and the
/// older form Adobe's programs write).
const OBFUSCATION: [&str; 2] = [
    "http://www.idpf.org/2008/embedding",
    "http://ns.adobe.com/pdf/enc#RC",
];
/// The files that only a rights management scheme writes.
const SCHEMES: [(&str, &str); 3] = [
    ("META-INF/license.lcpl", "Readium LCP"),
    ("META-INF/sinf.xml", "Apple FairPlay"),
    ("META-INF/rights.xml", "Adobe ADEPT or another scheme"),
];

fn read_markup(archive: &Archive, name: &str, depth: usize) -> Result<Markup, EpubError> {
    let bytes = archive.read(name)?;
    Markup::parse(charset::decode(&bytes).text, Dialect::Xml, depth, name)
}

/// Refuses a protected book, by the scheme's name.
pub(crate) fn check_protection(archive: &Archive, depth: usize) -> Result<(), EpubError> {
    for (file, scheme) in SCHEMES {
        if archive.contains(file) {
            return Err(EpubError::Drm(scheme));
        }
    }
    if !archive.contains(ENCRYPTION) {
        return Ok(());
    }
    let markup = read_markup(archive, ENCRYPTION, depth)?;
    for data in markup
        .elements()
        .filter(|&e| markup.name(e) == "encrypteddata")
    {
        let obfuscated = markup.descendants(data, "encryptionmethod").any(|m| {
            markup
                .attr(m, "Algorithm")
                .is_some_and(|a| OBFUSCATION.contains(&a))
        });
        if !obfuscated {
            return Err(EpubError::Drm("encrypted content"));
        }
    }
    Ok(())
}

/// The entry that holds the package document.
pub(crate) fn package_path(archive: &Archive, depth: usize) -> Result<String, EpubError> {
    if !archive.contains(CONTAINER) {
        return Err(EpubError::NotABook("it has no META-INF/container.xml"));
    }
    let markup = read_markup(archive, CONTAINER, depth)?;
    let rootfiles: Vec<_> = markup
        .elements()
        .filter(|&e| markup.name(e) == "rootfile")
        .collect();
    let rootfile = rootfiles
        .iter()
        .find(|&&r| markup.attr(r, "media-type") == Some(PACKAGE_TYPE))
        .or(rootfiles.first())
        .ok_or(EpubError::NotABook(
            "its container names no package document",
        ))?;
    let path = markup
        .attr(*rootfile, "full-path")
        .filter(|p| !p.is_empty())
        .ok_or(EpubError::NotABook(
            "its container names no package document",
        ))?;
    // A full path is written from the root of the container (section 4.2.6.3.1).
    let path = resolve("", path);
    if !archive.contains(&path) {
        return Err(EpubError::NotABook("its package document is missing"));
    }
    Ok(path)
}

/// The entry `href` names from the folder `base` (no fragment), as EPUB 3.3
/// section 4.2.5 resolves a path: percent-decoded, with `.` and `..` walked.
pub(crate) fn resolve(base: &str, href: &str) -> String {
    let path = href.split('#').next().unwrap_or_default();
    let decoded = percent_decode_str(path).decode_utf8_lossy();
    let mut segments: Vec<&str> = if decoded.starts_with('/') {
        Vec::new()
    } else {
        base.split('/').filter(|s| !s.is_empty()).collect()
    };
    for segment in decoded.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            s => segments.push(s),
        }
    }
    segments.join("/")
}

/// The folder of an entry, without the last slash.
pub(crate) fn folder(entry: &str) -> &str {
    entry.rsplit_once('/').map_or("", |(folder, _)| folder)
}

/// `target` written as an href from the folder `base`.
pub(crate) fn relative(base: &str, target: &str) -> String {
    let from: Vec<&str> = base.split('/').filter(|s| !s.is_empty()).collect();
    let to: Vec<&str> = target.split('/').collect();
    let shared = from
        .iter()
        .zip(&to[..to.len().saturating_sub(1)])
        .take_while(|(a, b)| a == b)
        .count();
    let up = std::iter::repeat_n("..", from.len() - shared);
    let path: Vec<&str> = up.chain(to[shared..].iter().copied()).collect();
    percent_encoding::utf8_percent_encode(&path.join("/"), HREF).to_string()
}

/// What an href cannot hold as it is.
const HREF: &percent_encoding::AsciiSet = &percent_encoding::CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'%')
    .add(b'?')
    .add(b'<')
    .add(b'>');

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_resolve_and_go_back() {
        assert_eq!(
            resolve("OEBPS/text", "../img/a%20b.png#x"),
            "OEBPS/img/a b.png"
        );
        assert_eq!(resolve("", "content.opf"), "content.opf");
        assert_eq!(resolve("a", "../../b"), "b");
        assert_eq!(
            relative("OEBPS/text", "OEBPS/img/a b.png"),
            "../img/a%20b.png"
        );
        assert_eq!(relative("OEBPS", "OEBPS/c.xhtml"), "c.xhtml");
        assert_eq!(relative("", "c.xhtml"), "c.xhtml");
    }
}
