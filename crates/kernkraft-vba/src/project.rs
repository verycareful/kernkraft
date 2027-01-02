// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Reading a VBA project (`vbaProject.bin`): a compound file holding the
//! project's records and each module's compressed source ([MS-OVBA] section
//! 2.3). It is only read; the file's bytes are never changed.

use std::borrow::Cow;
use std::collections::HashMap;

use encoding_rs::{
    Encoding, BIG5, EUC_KR, GBK, SHIFT_JIS, UTF_8, WINDOWS_1250, WINDOWS_1251, WINDOWS_1252,
    WINDOWS_1253, WINDOWS_1254, WINDOWS_1255, WINDOWS_1256, WINDOWS_1257, WINDOWS_1258,
    WINDOWS_874,
};
use kernkraft_opc::cfb::CompoundFile;
use kernkraft_opc::Limits;

use crate::compression;
use crate::error::VbaError;

/// The records of the `dir` stream that are read here (section 2.3.4.2).
mod record {
    pub const CODE_PAGE: u16 = 0x0003;
    pub const NAME: u16 = 0x0004;
    pub const CONSTANTS: u16 = 0x000C;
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
/// What a project is in until its `dir` stream says otherwise.
const WESTERN: u16 = 1252;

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
    /// The conditional compilation constants its properties set.
    pub constants: Vec<(String, i64)>,
}

/// The constants of `PROJECTCONSTANTS`, written as `A = 1 : B = -1`
/// (MS-OVBA 2.3.4.2.1.11). One whose value is no whole number is left out.
fn constants(text: &str) -> Vec<(String, i64)> {
    text.split(':')
        .filter_map(|one| {
            let (name, value) = one.split_once('=')?;
            Some((name.trim().to_owned(), value.trim().parse().ok()?))
        })
        .collect()
}

fn damaged(why: impl Into<String>) -> VbaError {
    VbaError::Project { why: why.into() }
}

/// How text in a code page is decoded: the Windows code pages, US-ASCII (as
/// Windows-1252, which contains it) and UTF-8 ([MS-UCODEREF] section 2.2.1).
fn encoding(code_page: u16) -> Option<&'static Encoding> {
    Some(match code_page {
        874 => WINDOWS_874,
        932 => SHIFT_JIS,
        936 => GBK,
        949 => EUC_KR,
        950 => BIG5,
        1250 => WINDOWS_1250,
        1251 => WINDOWS_1251,
        1252 | 20_127 => WINDOWS_1252,
        1253 => WINDOWS_1253,
        1254 => WINDOWS_1254,
        1255 => WINDOWS_1255,
        1256 => WINDOWS_1256,
        1257 => WINDOWS_1257,
        1258 => WINDOWS_1258,
        65_001 => UTF_8,
        _ => return None,
    })
}

/// Text in the project's code page. A code page that cannot be read is an
/// error unless the text is plain ASCII, which all of them share. So is a
/// byte the code page gives no character: nothing is replaced.
fn decode(bytes: &[u8], code_page: u16) -> Result<String, VbaError> {
    match encoding(code_page) {
        Some(encoding) => encoding
            .decode_without_bom_handling_and_without_replacement(bytes)
            .map(Cow::into_owned)
            .ok_or_else(|| damaged(format!("its text is not valid in code page {code_page}"))),
        None if bytes.is_ascii() => Ok(bytes.iter().map(|&b| char::from(b)).collect()),
        None => Err(damaged(format!(
            "its text is in code page {code_page}, which cannot be read yet"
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

/// The source of all modules together. A project is typed by hand, and this
/// is far past any that is.
const MOST_SOURCE: usize = 64 << 20;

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
        let mut set = Vec::new();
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
                record::CONSTANTS => set = data.to_vec(),
                record::REFERENCE_NAME => references.push(data.to_vec()),
                record::MODULE_NAME => {
                    // A record with no end record is a module all the same.
                    modules.extend(current.replace(ModuleRecord {
                        name: data.to_vec(),
                        ..ModuleRecord::default()
                    }));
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
        modules.extend(current.take());

        let kinds = kinds(&decode(&stream(&["PROJECT"])?, code_page)?);
        let mut read = Vec::with_capacity(modules.len());
        // Records that all name one stream would each unpack it again.
        let mut streams = std::collections::HashSet::new();
        let mut unpacked = 0usize;
        for module in modules {
            let name = match module.unicode_name {
                Some(name) if !name.is_empty() => name,
                _ => decode(&module.name, code_page)?,
            };
            let stream_name = match module.stream_unicode {
                Some(name) if !name.is_empty() => name,
                _ => decode(&module.stream, code_page)?,
            };
            if !streams.insert(stream_name.to_lowercase()) {
                return Err(damaged(format!(
                    "two modules name the stream {stream_name}"
                )));
            }
            let packed = stream(&["VBA", &stream_name])?;
            let packed = module
                .offset
                .and_then(|at| packed.get(at..))
                .ok_or_else(|| damaged(format!("the module {name} has no source")))?;
            let source = decode(&unpack(packed)?, code_page)?;
            unpacked = unpacked.saturating_add(source.len());
            if unpacked > MOST_SOURCE {
                return Err(damaged("its source is too large".to_owned()));
            }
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
            constants: constants(&decode(&set, code_page)?),
            name: decode(&project_name, code_page)?,
            modules: read,
            references: references
                .iter()
                .map(|r| decode(r, code_page))
                .collect::<Result<_, _>>()?,
        })
    }
}
