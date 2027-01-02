// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Which dictionary a language tag (BCP 47) asks for. Dictionaries are named
//! as their files are: `en_GB`, `sr_Latn_RS`, `de_DE_frami`.

/// Tags that say the text is in no language, or in none that can be named
/// (ISO 639-2 `zxx`, `und`, `mul`; `x-none` is what Office writes).
const NO_LANGUAGE: [&str; 5] = ["", "x-none", "zxx", "und", "mul"];

pub(crate) fn is_none(tag: &str) -> bool {
    NO_LANGUAGE
        .iter()
        .any(|none| tag.eq_ignore_ascii_case(none))
}

fn subtags(name: &str) -> Vec<String> {
    // A POSIX locale may carry an encoding or a modifier after the name.
    name.split(['.', '@'])
        .next()
        .unwrap_or_default()
        .split(['-', '_'])
        .map(str::to_ascii_lowercase)
        .collect()
}

/// The language, script and region of a name, without variants.
fn main_subtags(parts: &[String]) -> &[String] {
    // ISO 15924 scripts have four letters; regions two letters or three
    // digits (RFC 5646, 2.1).
    let mut end = 1;
    if parts.get(end).is_some_and(|p| p.len() == 4) {
        end += 1;
    }
    if parts
        .get(end)
        .is_some_and(|p| p.len() == 2 || (p.len() == 3 && p.bytes().all(|b| b.is_ascii_digit())))
    {
        end += 1;
    }
    &parts[..end.min(parts.len())]
}

/// The place in `names` of the dictionary for `tag`: the one of that name,
/// else the first whose language, script and region are the tag's. A tag
/// that names a language alone takes the first dictionary of the language.
pub(crate) fn choose<'a>(tag: &str, names: impl Iterator<Item = &'a str> + Clone) -> Option<usize> {
    let wanted = subtags(tag);
    let all = |name: &str| subtags(name);
    names
        .clone()
        .position(|name| all(name) == wanted)
        .or_else(|| {
            let core = main_subtags(&wanted);
            names.clone().position(|name| {
                let name = all(name);
                if core.len() == 1 {
                    name.first() == core.first()
                } else {
                    main_subtags(&name) == core
                }
            })
        })
}
