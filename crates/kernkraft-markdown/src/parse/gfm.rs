// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! GitHub Flavored Markdown's table rows (GFM 0.29, section 4.10).

/// A column's alignment, from its delimiter cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Align {
    None,
    Left,
    Center,
    Right,
}

/// A cell of a table row: its text, and the bytes it spans in the row
/// between its pipes, spaces included.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Cell {
    pub text: String,
    pub from: usize,
    pub to: usize,
}

/// The cells of a table row: split at the pipes that are not escaped, the
/// pipes at the row's ends dropped, each cell trimmed, and `\|` as `|`.
pub(crate) fn split_row(line: &str) -> Vec<Cell> {
    let lead = line.len() - line.trim_start_matches([' ', '\t']).len();
    let line = line.trim_matches([' ', '\t']);
    let bytes = line.as_bytes();
    let mut cells = Vec::new();
    let mut cell = String::new();
    let mut i = usize::from(bytes.first() == Some(&b'|'));
    let mut from = i;
    let mut last_was_pipe = i == 1;
    let mut push = |cell: &mut String, from: usize, to: usize| {
        cells.push(Cell {
            text: cell.trim_matches([' ', '\t']).to_owned(),
            from: lead + from,
            to: lead + to,
        });
        cell.clear();
    };
    while i < bytes.len() {
        match bytes[i] {
            b'\\' if bytes.get(i + 1) == Some(&b'|') => {
                cell.push('|');
                i += 2;
                last_was_pipe = false;
                continue;
            }
            b'|' => {
                push(&mut cell, from, i);
                last_was_pipe = true;
                i += 1;
                from = i;
                continue;
            }
            _ => {}
        }
        let ch_len = line[i..].chars().next().map_or(1, char::len_utf8);
        cell.push_str(&line[i..i + ch_len]);
        i += ch_len;
        last_was_pipe = false;
    }
    // A final pipe ends the last cell; text after the last pipe is a cell.
    if !last_was_pipe || from == usize::from(bytes.first() == Some(&b'|')) {
        push(&mut cell, from, bytes.len());
    }
    cells
}

/// The alignments of a delimiter row (`| :-- | :-: | --: |`): every cell
/// one or more `-` with an optional `:` at either end, and at least one
/// pipe in the row.
pub(crate) fn delimiter_row(line: &str) -> Option<Vec<Align>> {
    if !line.contains('|') {
        return None;
    }
    split_row(line)
        .iter()
        .map(|cell| {
            let cell = cell.text.as_str();
            let left = cell.starts_with(':');
            let right = cell.len() > 1 && cell.ends_with(':');
            let dashes = cell.trim_start_matches(':').trim_end_matches(':');
            if dashes.is_empty() || !dashes.bytes().all(|b| b == b'-') {
                return None;
            }
            Some(match (left, right) {
                (true, true) => Align::Center,
                (true, false) => Align::Left,
                (false, true) => Align::Right,
                (false, false) => Align::None,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{delimiter_row, split_row, Align};

    #[test]
    fn rows() {
        let texts = |line| -> Vec<String> { split_row(line).into_iter().map(|c| c.text).collect() };
        assert_eq!(texts("| a | b |"), ["a", "b"]);
        assert_eq!(texts("a | b"), ["a", "b"]);
        assert_eq!(texts("| f\\|oo  |"), ["f|oo"]);
        assert_eq!(texts("| a |  |"), ["a", ""]);
        assert_eq!(texts("bar"), ["bar"]);
    }

    #[test]
    fn delimiter_rows() {
        assert_eq!(
            delimiter_row(":-: | -----------:"),
            Some(vec![Align::Center, Align::Right])
        );
        assert_eq!(
            delimiter_row("| --- | :-- |"),
            Some(vec![Align::None, Align::Left])
        );
        assert_eq!(delimiter_row("---"), None);
        assert_eq!(delimiter_row("| -x- |"), None);
    }
}
