// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The encodings a chapter may be written in. EPUB 3.3 section 3.9 allows
//! UTF-8 and UTF-16; older books also declare ISO 8859-1 or Windows-1252,
//! which are read and written back as they are.

/// The bytes 0x80 to 0x9F of Windows-1252 (the Unicode Consortium's mapping
/// table CP1252.TXT); a zero is a byte it leaves undefined.
const CP1252_HIGH: [u16; 32] = [
    0x20AC, 0, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039,
    0x0152, 0, 0x017D, 0, 0, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC,
    0x2122, 0x0161, 0x203A, 0x0153, 0, 0x017E, 0x0178,
];

/// How far an XML declaration is looked for.
const DECLARATION_LENGTH: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Charset {
    Utf8,
    Utf16Le,
    Utf16Be,
    Ascii,
    Latin1,
    Windows1252,
}

/// A document's characters and how to put them back.
pub(crate) struct Decoded {
    /// Whether the file starts with a byte order mark.
    pub bom: bool,
    pub charset: Charset,
    pub text: String,
}

/// Reads `bytes` in the encoding they are marked or declared as. A byte that
/// the encoding does not have reads as U+FFFD, and [`Decoded::encode`] then
/// does not give the bytes back.
pub(crate) fn decode(bytes: &[u8]) -> Decoded {
    let (charset, marked) = match bytes {
        [0xEF, 0xBB, 0xBF, ..] => (Charset::Utf8, 3),
        [0xFF, 0xFE, ..] => (Charset::Utf16Le, 2),
        [0xFE, 0xFF, ..] => (Charset::Utf16Be, 2),
        _ => (declared(bytes), 0),
    };
    let rest = &bytes[marked..];
    let text = match charset {
        Charset::Utf8 | Charset::Ascii => String::from_utf8_lossy(rest).into_owned(),
        Charset::Utf16Le => utf16(rest, u16::from_le_bytes),
        Charset::Utf16Be => utf16(rest, u16::from_be_bytes),
        Charset::Latin1 => rest.iter().map(|&b| char::from(b)).collect(),
        Charset::Windows1252 => rest.iter().map(|&b| cp1252(b)).collect(),
    };
    Decoded {
        bom: marked > 0,
        charset,
        text,
    }
}

fn utf16(bytes: &[u8], unit: fn([u8; 2]) -> u16) -> String {
    let (pairs, odd) = bytes.as_chunks::<2>();
    let mut text: String = char::decode_utf16(pairs.iter().map(|c| unit(*c)))
        .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect();
    if !odd.is_empty() {
        text.push(char::REPLACEMENT_CHARACTER);
    }
    text
}

fn cp1252(byte: u8) -> char {
    match byte {
        0x80..=0x9F => match CP1252_HIGH[usize::from(byte - 0x80)] {
            0 => char::REPLACEMENT_CHARACTER,
            code => char::from_u32(u32::from(code)).unwrap_or(char::REPLACEMENT_CHARACTER),
        },
        _ => char::from(byte),
    }
}

/// The encoding an XML declaration names, UTF-8 where it names none or one
/// not listed here. A declaration readable as single bytes is not UTF-16.
fn declared(bytes: &[u8]) -> Charset {
    let start = &bytes[..bytes.len().min(DECLARATION_LENGTH)];
    let start: String = start.iter().map(|&b| char::from(b)).collect();
    let name = start
        .strip_prefix("<?xml")
        .and_then(|rest| rest.split_once("?>"))
        .and_then(|(declaration, _)| declaration.split_once("encoding"))
        .map(|(_, rest)| {
            rest.trim_start()
                .trim_start_matches('=')
                .trim_start()
                .trim_start_matches(['"', '\''])
                .split(['"', '\''])
                .next()
                .unwrap_or_default()
                .to_ascii_lowercase()
        });
    match name.as_deref() {
        Some("us-ascii") => Charset::Ascii,
        Some("iso-8859-1") => Charset::Latin1,
        Some("windows-1252" | "cp1252") => Charset::Windows1252,
        _ => Charset::Utf8,
    }
}

impl Charset {
    /// Whether the encoding has a byte for `c`.
    pub fn holds(self, c: char) -> bool {
        match self {
            Charset::Utf8 | Charset::Utf16Le | Charset::Utf16Be => true,
            Charset::Ascii => c.is_ascii(),
            Charset::Latin1 => u32::from(c) <= 0xFF,
            Charset::Windows1252 => {
                c.is_ascii()
                    || (0xA0..=0xFF).contains(&u32::from(c))
                    || CP1252_HIGH
                        .iter()
                        .any(|&h| h != 0 && u32::from(h) == u32::from(c))
            }
        }
    }

    /// `text` in this encoding, or `None` where it has no byte for one of
    /// its characters.
    fn encode(self, text: &str) -> Option<Vec<u8>> {
        match self {
            Charset::Utf8 => Some(text.as_bytes().to_vec()),
            Charset::Utf16Le => Some(text.encode_utf16().flat_map(u16::to_le_bytes).collect()),
            Charset::Utf16Be => Some(text.encode_utf16().flat_map(u16::to_be_bytes).collect()),
            Charset::Ascii => text.is_ascii().then(|| text.as_bytes().to_vec()),
            Charset::Latin1 => text.chars().map(|c| u8::try_from(c).ok()).collect(),
            Charset::Windows1252 => text
                .chars()
                .map(|c| match u32::from(c) {
                    code @ (0..=0x7F | 0xA0..=0xFF) => u8::try_from(code).ok(),
                    code => CP1252_HIGH
                        .iter()
                        .position(|&h| h != 0 && u32::from(h) == code)
                        .and_then(|at| u8::try_from(at + 0x80).ok()),
                })
                .collect(),
        }
    }
}

impl Decoded {
    /// `text` written as this document was: the mark, then the encoding.
    pub fn encode(&self, text: &str) -> Option<Vec<u8>> {
        let mut out = match (self.bom, self.charset) {
            (false, _) => Vec::new(),
            (true, Charset::Utf16Le) => vec![0xFF, 0xFE],
            (true, Charset::Utf16Be) => vec![0xFE, 0xFF],
            (true, _) => vec![0xEF, 0xBB, 0xBF],
        };
        out.extend(self.charset.encode(text)?);
        Some(out)
    }

    /// Whether writing the text back gives the bytes it was read from.
    pub fn is_lossless(&self, bytes: &[u8]) -> bool {
        self.encode(&self.text).is_some_and(|out| out == bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_encoding_gives_its_bytes_back() {
        for bytes in [
            b"\xEF\xBB\xBFcaf\xC3\xA9".to_vec(),
            vec![0xFF, 0xFE, b'a', 0, 0xE9, 0],
            vec![0xFE, 0xFF, 0, b'a', 0, 0xE9],
            b"<?xml version=\"1.0\" encoding=\"windows-1252\"?>\x93caf\xE9\x94".to_vec(),
            b"<?xml version='1.0' encoding='ISO-8859-1'?>\xE9".to_vec(),
        ] {
            assert!(decode(&bytes).is_lossless(&bytes), "{bytes:?}");
        }
    }

    #[test]
    fn a_byte_the_encoding_lacks_is_not_kept() {
        for bytes in [b"a\xE9b".to_vec(), vec![0xFF, 0xFE, 0, 0xD8]] {
            assert!(!decode(&bytes).is_lossless(&bytes), "{bytes:?}");
        }
    }

    #[test]
    fn windows_1252_reads_its_own_quotes() {
        let bytes = b"<?xml version=\"1.0\" encoding=\"windows-1252\"?>\x93";
        assert!(decode(bytes).text.ends_with('\u{201C}'));
        assert!(Charset::Windows1252.holds('\u{20AC}'));
        assert!(!Charset::Latin1.holds('\u{20AC}'));
    }
}
