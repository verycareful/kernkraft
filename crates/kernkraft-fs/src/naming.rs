// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The names kernkraft makes from other names: the `name (n)` scheme for a
//! clashing name, shared by the trash and by copy and move, and the cut that
//! keeps a name built around another one short enough to create.

use std::ffi::{OsStr, OsString};
use std::os::unix::ffi::{OsStrExt, OsStringExt};

/// Linux's `NAME_MAX` (include/uapi/linux/limits.h): the most bytes in one
/// file name.
pub(crate) const NAME_MAX: usize = 255;

/// The top two bits of a byte, and their value in a UTF-8 continuation byte
/// (RFC 3629 section 3): a cut before such a byte would split a character.
const UTF8_CONTINUATION_MASK: u8 = 0b1100_0000;
const UTF8_CONTINUATION: u8 = 0b1000_0000;

/// As much of `name` as fits in one file name beside `fixed` more bytes: all
/// of it, or its start up to a UTF-8 character boundary. Empty when `fixed`
/// leaves no room. A name that is not UTF-8 is cut the same way, its bytes
/// unchanged.
pub(crate) fn fitting(name: &OsStr, fixed: usize) -> &OsStr {
    let bytes = name.as_bytes();
    let mut end = NAME_MAX.saturating_sub(fixed).min(bytes.len());
    while end > 0
        && bytes
            .get(end)
            .is_some_and(|b| b & UTF8_CONTINUATION_MASK == UTF8_CONTINUATION)
    {
        end -= 1;
    }
    OsStr::from_bytes(&bytes[..end])
}

/// `name`, or `name (n)` when a number is given, cut to fit in one file name
/// beside `reserved` more bytes. A file name is bytes, not text: every byte
/// kept is kept as it is, so a name that is not UTF-8 stays itself, and a name
/// that is UTF-8 gives a result that is too.
///
/// The number goes before the extension (`a.txt` becomes `a (2).txt`), and at
/// the very end with `keep_extension = false` (directories) or when the only
/// dot leads the name (`.bashrc`). The cut takes the end of the part before
/// the number, so the number and the extension stay whole. An extension that
/// leaves no character of that part is cut as part of the name.
pub(crate) fn numbered(
    name: &OsStr,
    n: Option<u32>,
    keep_extension: bool,
    reserved: usize,
) -> OsString {
    let number = n.map(|n| format!(" ({n})")).unwrap_or_default();
    let bytes = name.as_bytes();
    let split = keep_extension
        .then(|| bytes.iter().rposition(|&b| b == b'.'))
        .flatten()
        .filter(|&dot| dot > 0)
        .unwrap_or(bytes.len());
    let (stem, extension) = bytes.split_at(split);
    let cut = fitting(
        OsStr::from_bytes(stem),
        reserved + number.len() + extension.len(),
    )
    .as_bytes();
    let joined = if cut.is_empty() && !extension.is_empty() {
        let whole = fitting(name, reserved + number.len()).as_bytes();
        [whole, number.as_bytes()].concat()
    } else {
        [cut, number.as_bytes(), extension].concat()
    };
    OsString::from_vec(joined)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    use super::{fitting, NAME_MAX};

    /// [`super::numbered`] of a text name, whose result is text.
    fn numbered(name: &str, n: Option<u32>, keep_extension: bool, reserved: usize) -> String {
        super::numbered(OsStr::new(name), n, keep_extension, reserved)
            .into_string()
            .unwrap()
    }

    #[test]
    fn a_number_leaves_every_byte_of_a_name_that_is_not_utf_8() {
        let name = OsStr::from_bytes(b"caf\xe9.\xff");
        let second = super::numbered(name, Some(2), true, 0);
        assert_eq!(second.as_bytes(), b"caf\xe9 (2).\xff");
    }

    #[test]
    fn a_name_that_fits_is_whole() {
        assert_eq!(fitting(OsStr::new("a.txt"), 15), "a.txt");
        let name = "a".repeat(NAME_MAX - 15);
        assert_eq!(fitting(OsStr::new(&name), 15), name.as_str());
    }

    #[test]
    fn a_long_name_is_cut_to_the_bytes_left() {
        let name = "a".repeat(NAME_MAX);
        assert_eq!(fitting(OsStr::new(&name), 15).len(), 240);
    }

    #[test]
    fn a_cut_does_not_split_a_character() {
        // Three bytes each: 240 bytes left is 80 characters, and 241 bytes
        // left is still 80.
        let name = "\u{4e2d}".repeat(85);
        for fixed in [15, 14] {
            assert_eq!(fitting(OsStr::new(&name), fixed), &name[..240]);
        }
    }

    #[test]
    fn a_name_that_is_not_utf_8_keeps_its_bytes() {
        let name = [0xff; NAME_MAX];
        let cut = fitting(OsStr::from_bytes(&name), 15);
        assert_eq!(cut.as_bytes(), &name[..240]);
    }

    #[test]
    fn no_room_leaves_nothing() {
        assert_eq!(fitting(OsStr::new("a"), NAME_MAX + 1), "");
    }

    #[test]
    fn suffix_goes_before_last_extension() {
        assert_eq!(numbered("a.txt", Some(2), true, 0), "a (2).txt");
        assert_eq!(numbered("a.tar.gz", Some(3), true, 0), "a.tar (3).gz");
    }

    #[test]
    fn suffix_goes_last_for_dotfiles_and_directories() {
        assert_eq!(numbered(".bashrc", Some(2), true, 0), ".bashrc (2)");
        assert_eq!(numbered("v1.2", Some(2), false, 0), "v1.2 (2)");
        assert_eq!(numbered("plain", Some(2), true, 0), "plain (2)");
    }

    #[test]
    fn a_name_with_no_number_is_cut_only_past_the_bytes_reserved() {
        assert_eq!(numbered("a.txt", None, true, 10), "a.txt");
        let name = format!("{}.txt", "a".repeat(NAME_MAX - 4));
        assert_eq!(numbered(&name, None, true, 0), name);
        assert_eq!(
            numbered(&name, None, true, 10),
            format!("{}.txt", "a".repeat(NAME_MAX - 14))
        );
    }

    #[test]
    fn a_longer_number_takes_more_of_the_stem() {
        let name = format!("{}.txt", "a".repeat(NAME_MAX - 4));
        for (n, stem) in [(9, NAME_MAX - 8), (10, NAME_MAX - 9)] {
            assert_eq!(
                numbered(&name, Some(n), true, 0),
                format!("{} ({n}).txt", "a".repeat(stem))
            );
        }
    }

    #[test]
    fn an_extension_leaving_no_character_of_the_stem_is_cut_with_it() {
        // ` (2)` and the 249 bytes of extension leave 2 bytes, less than the
        // one 3-byte character of the stem.
        let name = format!("\u{4e2d}.{}", "x".repeat(248));
        assert_eq!(
            numbered(&name, Some(2), true, 0),
            format!("\u{4e2d}.{} (2)", "x".repeat(247))
        );
    }
}
