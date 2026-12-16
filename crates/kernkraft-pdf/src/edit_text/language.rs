// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Which faces suit the language of new Chinese, Japanese and Korean text.
//! One character is drawn differently in each of these languages, and a
//! font collection holds a face for each. The language is a BCP 47 tag
//! (RFC 5646, 2.1); a document states its own in the catalog's `Lang`
//! (ISO 32000-1:2008, 14.9.2). A face says which it is made for by the
//! region at the end of its family name or, with no region there, by the
//! code pages of its `OS/2` table (OpenType 1.9, `ulCodePageRange1`).

use kernkraft_font::FaceInfo;
use unicode_script::{Script, UnicodeScript};

use crate::doc::{decode_text_string, Document};
use crate::syntax::Value;
use crate::PdfError;

const LANG_KEY: &[u8] = b"Lang";

/// The bits of `ulCodePageRange1`: JIS/Japan, Chinese simplified, Korean
/// Wansung and Johab, Chinese traditional.
const PAGES_JAPANESE: u32 = 1 << 17;
const PAGES_SIMPLIFIED: u32 = 1 << 18;
const PAGES_KOREAN: u32 = 1 << 19 | 1 << 21;
const PAGES_TRADITIONAL: u32 = 1 << 20;

/// The words of a family name that say which language a face is made for.
const REGIONS: [&str; 5] = ["JP", "KR", "SC", "TC", "HK"];
/// The rank of a face matched by its code pages: after every face matched by
/// its name, of which a language lists at most two.
const BY_CODE_PAGES: usize = 2;

/// The Unicode blocks `CJK Symbols and Punctuation` and `Halfwidth and
/// Fullwidth Forms`, whose characters are not all marked with a CJK script.
const CJK_PUNCTUATION: std::ops::RangeInclusive<char> = '\u{3000}'..='\u{303F}';
const WIDTH_FORMS: std::ops::RangeInclusive<char> = '\u{FF00}'..='\u{FFEF}';

/// The forms Chinese, Japanese and Korean text is drawn in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Cjk {
    Japanese,
    Korean,
    Simplified,
    Traditional,
    HongKong,
}

impl Cjk {
    /// The forms a BCP 47 tag asks for; `None` when its language is none of
    /// these. For Chinese the script says which, else the region; Cantonese
    /// with neither is written as in Hong Kong, other Chinese as in the
    /// mainland. Subtags from the first extension or private use one on are
    /// not read.
    pub(super) fn of_tag(tag: &str) -> Option<Self> {
        let mut subtags = tag.split('-').take_while(|subtag| subtag.len() > 1);
        let language = subtags.next()?.to_ascii_lowercase();
        let (mut script, mut region) = (None, None);
        for subtag in subtags {
            match subtag.len() {
                4 => script = script.or(Some(subtag.to_ascii_lowercase())),
                2 => region = region.or(Some(subtag.to_ascii_lowercase())),
                _ => {}
            }
        }
        match language.as_str() {
            "ja" => Some(Self::Japanese),
            "ko" => Some(Self::Korean),
            "zh" | "cmn" | "yue" => Some(match (script.as_deref(), region.as_deref()) {
                (Some("hans"), _) => Self::Simplified,
                (_, Some("hk" | "mo")) => Self::HongKong,
                (Some("hant"), _) | (_, Some("tw")) => Self::Traditional,
                _ if language == "yue" => Self::HongKong,
                _ => Self::Simplified,
            }),
            _ => None,
        }
    }

    /// The regions of the family names that suit, the closest first. Hong
    /// Kong and Taiwan both write traditional characters.
    fn regions(self) -> &'static [&'static str] {
        match self {
            Self::Japanese => &["JP"],
            Self::Korean => &["KR"],
            Self::Simplified => &["SC"],
            Self::Traditional => &["TC", "HK"],
            Self::HongKong => &["HK", "TC"],
        }
    }

    fn code_pages(self) -> u32 {
        match self {
            Self::Japanese => PAGES_JAPANESE,
            Self::Korean => PAGES_KOREAN,
            Self::Simplified => PAGES_SIMPLIFIED,
            Self::Traditional | Self::HongKong => PAGES_TRADITIONAL,
        }
    }

    /// How well `face` suits, less being better; `None` when it does not. A
    /// region in a family name decides alone: a pan-CJK face declares the
    /// code pages of languages its forms are not for.
    pub(super) fn rank(self, face: &FaceInfo) -> Option<usize> {
        let mut named = face
            .families
            .iter()
            .flat_map(|family| family.split_whitespace())
            .filter(|word| REGIONS.contains(word))
            .peekable();
        if named.peek().is_some() {
            let regions = self.regions();
            return named
                .filter_map(|word| regions.iter().position(|region| *region == word))
                .min();
        }
        (face.code_page_range & self.code_pages() != 0).then_some(BY_CODE_PAGES)
    }
}

/// Whether `text` has a character whose form depends on which of these
/// languages it is written in.
pub(super) fn has_cjk(text: &str) -> bool {
    const SCRIPTS: [Script; 5] = [
        Script::Han,
        Script::Hiragana,
        Script::Katakana,
        Script::Hangul,
        Script::Bopomofo,
    ];
    text.chars().any(|c| {
        let scripts = c.script_extension();
        CJK_PUNCTUATION.contains(&c)
            || WIDTH_FORMS.contains(&c)
            || (!scripts.is_common()
                && !scripts.is_inherited()
                && SCRIPTS
                    .iter()
                    .any(|&script| scripts.contains_script(script)))
    })
}

/// The language the catalog's `Lang` states; `None` when there is none or it
/// is not a string.
pub(super) fn of_document(document: &Document) -> Result<Option<String>, PdfError> {
    let catalog = document.catalog()?;
    let Some(dictionary) = catalog.dictionary() else {
        return Ok(None);
    };
    Ok(match document.get(dictionary, LANG_KEY)?.value() {
        Value::String(string) => Some(decode_text_string(string.as_bytes()).text),
        _ => None,
    })
}
