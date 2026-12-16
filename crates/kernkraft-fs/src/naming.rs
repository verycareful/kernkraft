// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The names kernkraft makes from other names: the `name (n)` scheme for a
//! clashing name, shared by the trash and by copy and move, and the cut that
//! keeps a name built around another one short enough to create.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;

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

/// `name` with ` (n)` inserted before its extension: `a.txt` becomes
/// `a (2).txt`. With `keep_extension = false` (directories) or when the only
/// dot leads the name (`.bashrc`), the suffix goes at the very end.
pub(crate) fn numbered(name: &str, n: u32, keep_extension: bool) -> String {
    let split = keep_extension
        .then(|| name.rfind('.'))
        .flatten()
        .filter(|&dot| dot > 0);
    match split {
        Some(dot) => format!("{} ({n}){}", &name[..dot], &name[dot..]),
        None => format!("{name} ({n})"),
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    use super::{fitting, numbered, NAME_MAX};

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
        assert_eq!(numbered("a.txt", 2, true), "a (2).txt");
        assert_eq!(numbered("a.tar.gz", 3, true), "a.tar (3).gz");
    }

    #[test]
    fn suffix_goes_last_for_dotfiles_and_directories() {
        assert_eq!(numbered(".bashrc", 2, true), ".bashrc (2)");
        assert_eq!(numbered("v1.2", 2, false), "v1.2 (2)");
        assert_eq!(numbered("plain", 2, true), "plain (2)");
    }
}
