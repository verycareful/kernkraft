// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Byte offsets as UTF-16 code units, the unit an editor in JavaScript
//! (Kern Desktop's CodeMirror) or Kotlin (Kern Android) counts positions
//! in. One place for both apps, so their marks land on the same
//! characters.

/// `bytes`, offsets into `text`, as UTF-16 code units, in the same order.
/// An offset counts the characters that start before it: one inside a
/// character counts that character whole, one past the end counts the
/// whole text. Kern Desktop's conversion always did this. One pass over the text, however many offsets.
#[must_use]
pub fn utf16_offsets(text: &str, bytes: &[usize]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..bytes.len()).collect();
    order.sort_by_key(|&i| bytes[i]);
    let mut out = vec![0; bytes.len()];
    let mut chars = text.char_indices().peekable();
    let mut units = 0usize;
    for i in order {
        let at = bytes[i];
        while let Some(&(start, c)) = chars.peek() {
            if start >= at {
                break;
            }
            units += c.len_utf16();
            chars.next();
        }
        out[i] = units;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::utf16_offsets;

    #[test]
    fn surrogate_pairs_count_two_and_bytes_do_not_count() {
        // a = 1 byte, the emoji 4 bytes and 2 units, é 2 bytes and 1 unit.
        let text = "a\u{1F604}\u{e9}}";
        assert_eq!(utf16_offsets(text, &[0, 1, 5, 7, 8]), [0, 1, 3, 4, 5]);
    }

    #[test]
    fn any_order_inside_a_char_and_past_the_end() {
        let text = "x\u{1F604}y";
        // 3 is inside the emoji, which starts before it: x and the emoji
        // count, 1 + 2 units.
        assert_eq!(utf16_offsets(text, &[99, 3, 0, 6, 3]), [4, 3, 0, 4, 3]);
        assert_eq!(utf16_offsets("", &[0, 5]), [0, 0]);
        assert!(utf16_offsets("abc", &[]).is_empty());
    }
}
