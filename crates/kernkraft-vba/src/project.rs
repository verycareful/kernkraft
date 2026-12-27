// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Reading a VBA project (`vbaProject.bin`): a compound file holding the
//! project's records and each module's compressed source ([MS-OVBA] section
//! 2.3). It is only read; the file's bytes are never changed.

use std::collections::HashMap;

use kernkraft_opc::cfb::CompoundFile;
use kernkraft_opc::Limits;

use crate::compression;
use crate::error::VbaError;

/// The records of the `dir` stream that are read here (section 2.3.4.2).
mod record {
    pub const CODE_PAGE: u16 = 0x0003;
    pub const NAME: u16 = 0x0004;
    pub const PROJECT_VERSION: u16 = 0x0009;
    pub const REFERENCE_NAME: u16 = 0x0016;
    pub const MODULE_NAME: u16 = 0x0019;
    pub const MODULE_STREAM_NAME: u16 = 0x001A;
    pub const MODULE_PROCEDURAL: u16 = 0x0021;
    pub const MODULE_OTHER: u16 = 0x0022;
    pub const MODULE_END: u16 = 0x002B;
    pub const MODULE_OFFSET: u16 = 0x0031;
    pub const MODULE_NAME_UNICODE: u16 = 0x0047;
    /// The unicode form that follows the stream name.
    pub const STREAM_NAME_UNICODE: u16 = 0x0032;
    pub const TERMINATOR: u16 = 0x0010;
}

/// `PROJECTVERSION`'s data is this long whatever its size field says.
const VERSION_LENGTH: usize = 6;
/// Code pages of the source that can be read.
const UTF8: u16 = 65_001;
const WESTERN: u16 = 1252;
const ASCII: u16 = 20_127;

/// What a module is in its project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModuleKind {
    Standard,
    Class,
    /// A module that belongs to an object of the document, such as a slide.
    Document,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceModule {
    pub name: String,
    pub kind: ModuleKind,
    /// The source text, `Attribute` lines included.
    pub source: String,
}

/// A macro project's source.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Project {
    pub name: String,
    pub modules: Vec<SourceModule>,
    /// The names of the libraries it refers to. None of them is loaded.
    pub references: Vec<String>,
}

fn damaged(why: impl Into<String>) -> VbaError {
    VbaError::Project { why: why.into() }
}

fn western(byte: u8) -> char {
    // Windows-1252 differs from ISO 8859-1 only in this range.
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž',
        '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}',
        'ž', 'Ÿ',
    ];
    match byte {
        0x80..=0x9F => HIGH[usize::from(byte - 0x80)],
        _ => char::from(byte),
    }
}

/// Text in the project's code page. A code page that cannot be read is an
/// error unless the text is plain ASCII, which all of them share.
fn decode(bytes: &[u8], code_page: u16) -> Result<String, VbaError> {
    match code_page {
        UTF8 => String::from_utf8(bytes.to_vec())
            .map_err(|_| damaged("the source is not the UTF-8 its code page says")),
        WESTERN | ASCII => Ok(bytes.iter().map(|&b| western(b)).collect()),
        _ if bytes.is_ascii() => Ok(bytes.iter().map(|&b| char::from(b)).collect()),
        other => Err(damaged(format!(
            "its text is in code page {other}, which cannot be read yet"
        ))),
    }
}

struct Records<'a> {
    bytes: &'a [u8],
}

impl<'a> Records<'a> {
    /// The next record's id and data. Every record is an id, a length and
    /// that many bytes, but for `PROJECTVERSION`.
    fn next(&mut self) -> Result<(u16, &'a [u8]), VbaError> {
        let short = || damaged("the dir stream is cut short");
        let header = self.bytes.get(..6).ok_or_else(short)?;
        let id = u16::from_le_bytes([header[0], header[1]]);
        let mut length = u32::from_le_bytes([header[2], header[3], header[4], header[5]]) as usize;
        if id == record::PROJECT_VERSION {
            length = VERSION_LENGTH;
        }
        let end = 6usize.checked_add(length).ok_or_else(short)?;
        let data = self.bytes.get(6..end).ok_or_else(short)?;
        self.bytes = &self.bytes[end..];
        Ok((id, data))
    }
}

#[derive(Default)]
struct ModuleRecord {
    name: Vec<u8>,
    unicode_name: Option<String>,
    stream: Vec<u8>,
    stream_unicode: Option<String>,
    offset: Option<usize>,
    procedural: bool,
}

fn utf16(bytes: &[u8]) -> String {
    let (pairs, _) = bytes.as_chunks::<2>();
    String::from_utf16_lossy(
        &pairs
            .iter()
            .map(|&p| u16::from_le_bytes(p))
            .collect::<Vec<_>>(),
    )
}

/// The kinds the `PROJECT` stream gives each module (section 2.3.1), by
/// lowercase name.
fn kinds(text: &str) -> HashMap<String, ModuleKind> {
    let mut kinds = HashMap::new();
    for line in text.lines() {
        // The modules' properties end at the first section.
        if line.starts_with('[') {
            break;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let kind = match key {
            "Module" => ModuleKind::Standard,
            "Class" | "BaseClass" => ModuleKind::Class,
            "Document" => ModuleKind::Document,
            _ => continue,
        };
        // A document module's name is followed by its type library version.
        let name = value.split('/').next().unwrap_or(value);
        kinds.insert(name.to_lowercase(), kind);
    }
    kinds
}

impl Project {
    /// Reads the bytes of a `vbaProject.bin`. `limits.max_total` bounds the
    /// file and each stream unpacked.
    pub fn read(bytes: Vec<u8>, limits: &Limits) -> Result<Self, VbaError> {
        let file = CompoundFile::read(bytes, limits).map_err(|e| damaged(e.to_string()))?;
        let stream = |path: &[&str]| -> Result<Vec<u8>, VbaError> {
            file.stream(path)
                .map_err(|e| damaged(e.to_string()))?
                .ok_or_else(|| damaged(format!("it has no {} stream", path.join("/"))))
        };
        let most = usize::try_from(limits.max_total).unwrap_or(usize::MAX);
        let unpack =
            |packed: &[u8]| compression::decompress(packed, most).map_err(|e| damaged(e.why()));

        let dir = unpack(&stream(&["VBA", "dir"])?)?;
        let mut records = Records { bytes: &dir };
        let mut code_page = WESTERN;
        let mut project_name = Vec::new();
        let mut references = Vec::new();
        let mut modules = Vec::new();
        let mut current: Option<ModuleRecord> = None;
        loop {
            let (id, data) = records.next()?;
            match id {
                record::TERMINATOR => break,
                record::CODE_PAGE => {
                    let &[low, high] = data else {
                        return Err(damaged("its code page record is wrong"));
                    };
                    code_page = u16::from_le_bytes([low, high]);
                }
                record::NAME => project_name = data.to_vec(),
                record::REFERENCE_NAME => references.push(data.to_vec()),
                record::MODULE_NAME => {
                    current = Some(ModuleRecord {
                        name: data.to_vec(),
                        ..ModuleRecord::default()
                    });
                }
                _ => {
                    let Some(module) = current.as_mut() else {
                        continue;
                    };
                    match id {
                        record::MODULE_NAME_UNICODE => module.unicode_name = Some(utf16(data)),
                        record::MODULE_STREAM_NAME => module.stream = data.to_vec(),
                        record::STREAM_NAME_UNICODE => module.stream_unicode = Some(utf16(data)),
                        record::MODULE_PROCEDURAL => module.procedural = true,
                        record::MODULE_OTHER => module.procedural = false,
                        record::MODULE_OFFSET => {
                            let &[a, b, c, d] = data else {
                                return Err(damaged("a module's offset record is wrong"));
                            };
                            module.offset = Some(u32::from_le_bytes([a, b, c, d]) as usize);
                        }
                        record::MODULE_END => modules.extend(current.take()),
                        _ => {}
                    }
                }
            }
        }

        let kinds = kinds(&decode(&stream(&["PROJECT"])?, code_page)?);
        let mut read = Vec::with_capacity(modules.len());
        for module in modules {
            let name = match module.unicode_name {
                Some(name) if !name.is_empty() => name,
                _ => decode(&module.name, code_page)?,
            };
            let stream_name = match module.stream_unicode {
                Some(name) if !name.is_empty() => name,
                _ => decode(&module.stream, code_page)?,
            };
            let packed = stream(&["VBA", &stream_name])?;
            let packed = module
                .offset
                .and_then(|at| packed.get(at..))
                .ok_or_else(|| damaged(format!("the module {name} has no source")))?;
            let source = decode(&unpack(packed)?, code_page)?;
            let kind = kinds.get(&name.to_lowercase()).copied().unwrap_or({
                if module.procedural {
                    ModuleKind::Standard
                } else {
                    ModuleKind::Class
                }
            });
            read.push(SourceModule { name, kind, source });
        }
        Ok(Self {
            name: decode(&project_name, code_page)?,
            modules: read,
            references: references
                .iter()
                .map(|r| decode(r, code_page))
                .collect::<Result<_, _>>()?,
        })
    }
}
