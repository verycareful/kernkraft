// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Where dictionaries come from, and the reading of one: an affix file
//! (`.aff`) and a word list (`.dic`) of one name, as Hunspell has them
//! (hunspell(5)).

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use crate::charsets::UPPER_HALVES;
use crate::SpellError;

/// The largest affix file or word list that is read. It keeps a file that is
/// no dictionary from filling a phone's memory, and is many times the size of
/// the largest dictionaries, which are a few megabytes.
pub const MAX_DICTIONARY_BYTES: u64 = 64 * 1024 * 1024;

/// The encoding of an affix file with no `SET` line (hunspell(5)).
const DEFAULT_ENCODING: &str = "ISO8859-1";

macro_rules! bundled {
    ($name:literal) => {
        (
            $name,
            include_str!(concat!("../dictionaries/", $name, ".aff")),
            include_str!(concat!("../dictionaries/", $name, ".dic")),
        )
    };
}

/// The bundled dictionaries: name, affix file, word list.
const BUNDLED: [(&str, &str, &str); 2] = [bundled!("en_US"), bundled!("en_GB")];

/// A place dictionaries come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DictionarySource {
    /// The English dictionaries built into Kern, `en-US` and `en-GB`.
    Bundled,
    /// Every dictionary in a folder, such as `/usr/share/hunspell`.
    Folder(PathBuf),
    /// One dictionary, given as its `.dic` or `.aff` file; the other of the
    /// two stands beside it under the same name.
    File(PathBuf),
}

/// A language there is a dictionary for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Language {
    /// The tag, such as `en-GB`, from the dictionary's file name.
    pub tag: String,
    /// The word list; `None` for a bundled dictionary.
    pub path: Option<PathBuf>,
}

enum Origin {
    Bundled {
        affix: &'static str,
        words: &'static str,
    },
    Files {
        affix: PathBuf,
        words: PathBuf,
    },
}

pub(crate) struct Dictionary {
    name: String,
    origin: Origin,
    loaded: OnceLock<Result<Arc<spellbook::Dictionary>, SpellError>>,
}

impl Dictionary {
    fn new(name: String, origin: Origin) -> Dictionary {
        Dictionary {
            name,
            origin,
            loaded: OnceLock::new(),
        }
    }

    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    pub(crate) fn language(&self) -> Language {
        Language {
            tag: self.name.replace('_', "-"),
            path: match &self.origin {
                Origin::Bundled { .. } => None,
                Origin::Files { words, .. } => Some(words.clone()),
            },
        }
    }

    /// The dictionary, read the first time it is asked for.
    pub(crate) fn load(&self) -> Result<Arc<spellbook::Dictionary>, SpellError> {
        self.loaded
            .get_or_init(|| self.read().map(Arc::new))
            .clone()
    }

    fn read(&self) -> Result<spellbook::Dictionary, SpellError> {
        match &self.origin {
            Origin::Bundled { affix, words } => build(
                Path::new(&self.name),
                without_mark(affix),
                without_mark(words),
            ),
            Origin::Files { affix, words } => {
                let affix_bytes = read_limited(affix)?;
                let encoding = encoding_of(&affix_bytes);
                let affix_text = decode(affix, &affix_bytes, &encoding)?;
                let words_text = decode(words, &read_limited(words)?, &encoding)?;
                build(words, without_mark(&affix_text), without_mark(&words_text))
            }
        }
    }
}

fn build(path: &Path, affix: &str, words: &str) -> Result<spellbook::Dictionary, SpellError> {
    spellbook::Dictionary::new(affix, words).map_err(|error| SpellError::BadDictionary {
        path: path.to_owned(),
        reason: error.to_string(),
    })
}

/// `text` without a byte order mark.
fn without_mark(text: &str) -> &str {
    text.strip_prefix('\u{feff}').unwrap_or(text)
}

fn unreadable(path: &Path, reason: impl ToString) -> SpellError {
    SpellError::Unreadable {
        path: path.to_owned(),
        reason: reason.to_string(),
    }
}

/// The bytes of a regular file no larger than [`MAX_DICTIONARY_BYTES`].
fn read_limited(path: &Path) -> Result<Vec<u8>, SpellError> {
    let metadata = fs::metadata(path).map_err(|e| unreadable(path, e))?;
    if !metadata.is_file() {
        return Err(unreadable(path, "it is not a file"));
    }
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(|e| unreadable(path, e))?
        .take(MAX_DICTIONARY_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| unreadable(path, e))?;
    if bytes.len() as u64 > MAX_DICTIONARY_BYTES {
        return Err(SpellError::TooLarge {
            path: path.to_owned(),
        });
    }
    Ok(bytes)
}

/// The name an affix file's `SET` line gives its encoding.
fn encoding_of(affix: &[u8]) -> String {
    let affix = affix.strip_prefix(b"\xef\xbb\xbf").unwrap_or(affix);
    affix
        .split(|&b| b == b'\n')
        .find_map(|line| {
            let mut words = line
                .split(u8::is_ascii_whitespace)
                .filter(|w| !w.is_empty());
            (words.next()? == b"SET")
                .then(|| words.next())
                .flatten()
                .map(|name| String::from_utf8_lossy(name).into_owned())
        })
        .unwrap_or_else(|| DEFAULT_ENCODING.to_owned())
}

/// `bytes` of the file at `path` as text, from the encoding named.
fn decode(path: &Path, bytes: &[u8], name: &str) -> Result<String, SpellError> {
    let key: String = name
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if key == "utf8" {
        return String::from_utf8(bytes.to_vec()).map_err(|e| SpellError::BadDictionary {
            path: path.to_owned(),
            reason: e.to_string(),
        });
    }
    let (_, upper) = UPPER_HALVES
        .iter()
        .find(|(known, _)| *known == key)
        .ok_or_else(|| SpellError::Encoding {
            path: path.to_owned(),
            name: name.to_owned(),
        })?;
    Ok(bytes
        .iter()
        .map(|&byte| match byte.checked_sub(0x80) {
            None => char::from(byte),
            Some(at) => char::from_u32(u32::from(upper[usize::from(at)]))
                .unwrap_or(char::REPLACEMENT_CHARACTER),
        })
        .collect())
}

/// The name of the dictionary whose files are `path` with `.aff` and `.dic`.
fn files(path: &Path) -> Result<Dictionary, SpellError> {
    let affix = path.with_extension("aff");
    let words = path.with_extension("dic");
    for file in [&affix, &words] {
        let metadata = fs::metadata(file).map_err(|e| unreadable(file, e))?;
        if !metadata.is_file() {
            return Err(unreadable(file, "it is not a file"));
        }
    }
    let name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or_else(|| unreadable(path, "its name is not a language"))?;
    Ok(Dictionary::new(
        name.to_owned(),
        Origin::Files { affix, words },
    ))
}

/// The word lists of a folder that have an affix file beside them, by name.
fn folder(path: &Path) -> Result<Vec<PathBuf>, SpellError> {
    let mut found = Vec::new();
    for entry in fs::read_dir(path).map_err(|e| unreadable(path, e))? {
        let file = entry.map_err(|e| unreadable(path, e))?.path();
        // Hyphenation and thesaurus lists have no affix file.
        if file.extension().is_some_and(|x| x == "dic")
            && file.is_file()
            && file.with_extension("aff").is_file()
        {
            found.push(file);
        }
    }
    found.sort();
    Ok(found)
}

/// The dictionaries of `sources`, one for each name, the earlier source
/// winning; and what could not be listed.
pub(crate) fn list(sources: &[DictionarySource]) -> (Vec<Dictionary>, Vec<SpellError>) {
    let mut found: Vec<Dictionary> = Vec::new();
    let mut problems = Vec::new();
    let mut add = |dictionary: Dictionary| {
        if !found
            .iter()
            .any(|d| d.name.eq_ignore_ascii_case(&dictionary.name))
        {
            found.push(dictionary);
        }
    };
    for source in sources {
        match source {
            DictionarySource::Bundled => {
                for (name, affix, words) in BUNDLED {
                    add(Dictionary::new(
                        name.to_owned(),
                        Origin::Bundled { affix, words },
                    ));
                }
            }
            DictionarySource::Folder(path) => match folder(path) {
                Ok(lists) => {
                    for list in lists {
                        match files(&list) {
                            Ok(dictionary) => add(dictionary),
                            Err(problem) => problems.push(problem),
                        }
                    }
                }
                Err(problem) => problems.push(problem),
            },
            DictionarySource::File(path) => match files(path) {
                Ok(dictionary) => add(dictionary),
                Err(problem) => problems.push(problem),
            },
        }
    }
    (found, problems)
}
