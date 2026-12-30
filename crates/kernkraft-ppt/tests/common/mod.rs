// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Presentations made record by record (MS-PPT, MS-ODRAW).

#![allow(dead_code, clippy::unwrap_used)]

use std::io::Write;
use std::path::PathBuf;

use kernkraft_fs::NoProgress;
use kernkraft_opc::cfb::{self, Item};
use kernkraft_opc::{Limits, Package, PartName, Target};
use kernkraft_ppt::{NotCarried, PptError};
use kernkraft_pptx::{Deck, DeckKind, EditSession, OpenOptions, SlideId};

/// An atom.
pub fn atom(version: u16, instance: u16, kind: u16, data: &[u8]) -> Vec<u8> {
    let mut out = ((instance << 4) | version).to_le_bytes().to_vec();
    out.extend(kind.to_le_bytes());
    out.extend(u32::try_from(data.len()).unwrap().to_le_bytes());
    out.extend(data);
    out
}

pub fn container(instance: u16, kind: u16, children: &[Vec<u8>]) -> Vec<u8> {
    atom(0xF, instance, kind, &children.concat())
}

pub fn words(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

pub fn shorts(values: &[i16]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

pub fn utf16(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

/// The persist id of the document, and of the main master of [`Made`].
pub const DOCUMENT: u32 = 1;
pub const MASTER: u32 = 2;
/// The persist id of an encrypted presentation's session.
const SESSION: u32 = 99;
/// The master id the slides follow.
pub const MASTER_ID: u32 = 0x8000_0000;

/// The presentation stream and its user edits, built in order.
#[derive(Default)]
pub struct Made {
    stream: Vec<u8>,
    pending: Vec<(u32, u32)>,
    last_edit: u32,
    pictures: Vec<u8>,
    pub token: Option<u32>,
}

impl Made {
    /// Appends a persist object to the current edit.
    pub fn add(&mut self, id: u32, record: Vec<u8>) {
        self.pending
            .push((id, u32::try_from(self.stream.len()).unwrap()));
        self.stream.extend(record);
    }

    /// The presentation stream's length.
    pub fn length(&self) -> usize {
        self.stream.len()
    }

    /// Changes one byte of the presentation stream.
    pub fn alter(&mut self, at: usize, value: u8) {
        self.stream[at] = value;
    }

    /// Cuts the presentation stream short.
    pub fn cut(&mut self, length: usize) {
        self.stream.truncate(length);
    }

    pub fn pictures(&mut self, data: Vec<u8>) {
        self.pictures = data;
    }

    /// Ends the one save of an encrypted presentation: `apply` encrypts each
    /// persist object with its id as the block, and the session object,
    /// which holds `description`, is named by the user edit.
    pub fn encrypt(&mut self, description: &[u8], apply: &dyn Fn(u32, &mut [u8])) {
        for &(id, offset) in &self.pending {
            let at = offset as usize;
            let length = u32::from_le_bytes(self.stream[at + 4..at + 8].try_into().unwrap());
            apply(id, &mut self.stream[at..at + 8 + length as usize]);
        }
        self.add(SESSION, atom(0xF, 0, 0x2F14, description));
        self.commit_naming(Some(SESSION));
        self.token = Some(0xF3D1_C4DF);
    }

    /// Ends a save: the directory of what it added, and its user edit.
    pub fn commit(&mut self) {
        self.commit_naming(None);
    }

    fn commit_naming(&mut self, session: Option<u32>) {
        let mut entries = Vec::new();
        for (id, offset) in self.pending.drain(..) {
            entries.extend(words(&[id | (1 << 20), offset]));
        }
        let directory = u32::try_from(self.stream.len()).unwrap();
        self.stream.extend(atom(0, 0, 0x1772, &entries));
        let edit = u32::try_from(self.stream.len()).unwrap();
        let mut data = words(&[0x100, 0x0300_0000, self.last_edit, directory, DOCUMENT, 100]);
        data.extend(shorts(&[1, 0]));
        if let Some(session) = session {
            data.extend(words(&[session]));
        }
        self.stream.extend(atom(0, 0, 0x0FF5, &data));
        self.last_edit = edit;
    }

    /// The file's bytes.
    pub fn bytes(&mut self) -> Vec<u8> {
        if !self.pending.is_empty() {
            self.commit();
        }
        let mut user = words(&[20, self.token.unwrap_or(0xE391_C05F), self.last_edit]);
        user.extend(shorts(&[0, 0x03F4, 0x0003, 0]));
        user.extend(words(&[8]));
        let mut items = vec![
            Item::Stream {
                name: "Current User".to_owned(),
                data: atom(0, 0, 0x0FF6, &user),
            },
            Item::Stream {
                name: "PowerPoint Document".to_owned(),
                data: self.stream.clone(),
            },
        ];
        if !self.pictures.is_empty() {
            items.push(Item::Stream {
                name: "Pictures".to_owned(),
                data: self.pictures.clone(),
            });
        }
        cfb::write(&items).unwrap()
    }
}

/// A 4:3 document of 10 by 7.5 inches (5760 by 4320 master units), with the
/// given fonts, records in the document and slides `(persist id, slide id)`.
pub struct Parts {
    pub fonts: Vec<&'static str>,
    pub environment: Vec<Vec<u8>>,
    pub extra: Vec<Vec<u8>>,
    pub drawing_group: Option<Vec<u8>>,
    pub slides: Vec<(u32, u32, Vec<Vec<u8>>)>,
    pub masters: Vec<(u32, u32)>,
    /// Notes pages as `(persist id, notes id)`.
    pub notes: Vec<(u32, u32)>,
    /// The persist id of the notes master, 0 for none.
    pub notes_master: u32,
}

impl Default for Parts {
    fn default() -> Parts {
        Parts {
            fonts: vec!["Arial", "Times New Roman"],
            environment: Vec::new(),
            extra: Vec::new(),
            drawing_group: None,
            slides: Vec::new(),
            masters: vec![(MASTER, MASTER_ID)],
            notes: Vec::new(),
            notes_master: 0,
        }
    }
}

fn persist_atom(persist: u32, id: u32) -> Vec<u8> {
    atom(0, 0, 0x03F3, &words(&[persist, 0, 0, id, 0]))
}

fn font(name: &str) -> Vec<u8> {
    let mut data = utf16(name);
    data.resize(64, 0);
    data.extend([0, 0, 4, 0x22]);
    atom(0, 0, 0x0FB7, &data)
}

pub fn document(parts: &Parts) -> Vec<u8> {
    let mut atom_data = words(&[5760, 4320, 4320, 5760, 1, 2, parts.notes_master, 0]);
    atom_data.extend(shorts(&[1, 0]));
    atom_data.extend([0, 0, 0, 1]);
    let fonts = container(
        0,
        0x07D5,
        &parts.fonts.iter().map(|f| font(f)).collect::<Vec<_>>(),
    );
    let mut environment = vec![fonts];
    environment.extend(parts.environment.iter().cloned());
    let mut children = vec![
        atom(1, 0, 0x03E9, &atom_data),
        container(0, 0x03F2, &environment),
    ];
    if let Some(group) = &parts.drawing_group {
        children.push(group.clone());
    }
    let masters: Vec<Vec<u8>> = parts
        .masters
        .iter()
        .map(|&(persist, id)| persist_atom(persist, id))
        .collect();
    children.push(container(1, 0x0FF0, &masters));
    let mut slides = Vec::new();
    for (persist, id, outline) in &parts.slides {
        slides.push(persist_atom(*persist, *id));
        slides.extend(outline.iter().cloned());
    }
    children.push(container(0, 0x0FF0, &slides));
    if !parts.notes.is_empty() {
        let notes: Vec<Vec<u8>> = parts
            .notes
            .iter()
            .map(|&(persist, id)| persist_atom(persist, id))
            .collect();
        children.push(container(2, 0x0FF0, &notes));
    }
    children.extend(parts.extra.iter().cloned());
    children.push(atom(0, 0, 0x03EA, &[]));
    container(0, 0x03E8, &children)
}

/// The colour scheme: background, text, shadow, title, fill, accent,
/// hyperlink, followed hyperlink, each as RGB.
pub const SCHEME: [u32; 8] = [
    0xFFFFFF, 0x000000, 0x808080, 0x102030, 0x00CC99, 0x3333CC, 0x0000FF, 0x800080,
];

pub fn scheme_atom(colours: [u32; 8]) -> Vec<u8> {
    let data: Vec<u8> = colours
        .iter()
        .flat_map(|&c| {
            let [_, r, g, b] = c.to_be_bytes();
            [r, g, b, 0]
        })
        .collect();
    atom(0, 1, 0x07F0, &data)
}

/// A SlideAtom: layout type, master, notes and flags.
pub fn slide_atom(layout: u32, master: u32, flags: u16) -> Vec<u8> {
    let mut data = words(&[layout]);
    data.extend([0; 8]);
    data.extend(words(&[master, 0]));
    data.extend(flags.to_le_bytes());
    data.extend([0, 0]);
    atom(2, 0, 0x03EF, &data)
}

/// A SlideAtom of a slide whose notes page is `notes`.
pub fn slide_atom_with_notes(layout: u32, master: u32, notes: u32) -> Vec<u8> {
    let mut data = words(&[layout]);
    data.extend([0; 8]);
    data.extend(words(&[master, notes]));
    data.extend(0x7_u16.to_le_bytes());
    data.extend([0, 0]);
    atom(2, 0, 0x03EF, &data)
}

/// A notes page of the slide `slide`, or the notes master where it is 0x80000000.
pub fn notes(slide: u32, shapes: &[Vec<u8>]) -> Vec<u8> {
    let mut data = words(&[slide]);
    data.extend([0x3, 0, 0, 0]);
    container(
        0,
        0x03F0,
        &[
            atom(1, 0, 0x03F1, &data),
            drawing(shapes, None),
            scheme_atom(SCHEME),
        ],
    )
}

/// A drawing of the given shapes and, where given, a background shape.
pub fn drawing(shapes: &[Vec<u8>], background: Option<Vec<u8>>) -> Vec<u8> {
    // The patriarch: the group every drawing holds its shapes in.
    let patriarch = shape(&ShapeSpec {
        kind: 0,
        id: 1024,
        flags: 0x5,
        group: Some([0, 0, 0, 0]),
        ..ShapeSpec::default()
    });
    let mut group = vec![patriarch];
    group.extend(shapes.iter().cloned());
    let mut children = vec![container(0, 0xF003, &group)];
    if let Some(background) = background {
        children.push(background);
    }
    container(0, 0x040C, &[container(0, 0xF002, &children)])
}

#[derive(Default)]
pub struct ShapeSpec {
    /// The `MSOSPT` shape type.
    pub kind: u16,
    pub id: u32,
    pub flags: u32,
    /// `[top, left, right, bottom]` in master units, a client anchor.
    pub anchor: Option<[i16; 4]>,
    /// `[left, top, right, bottom]` in the parent group's units.
    pub child_anchor: Option<[i32; 4]>,
    /// A group's own coordinates, `[left, top, right, bottom]`.
    pub group: Option<[i32; 4]>,
    /// `(property id, value)` and complex data.
    pub properties: Vec<(u16, u32)>,
    pub complex: Vec<(u16, Vec<u8>)>,
    /// Complex properties whose stated length leaves out the six bytes of
    /// their array's header.
    pub headerless: Vec<u16>,
    /// Properties of the tertiary option table.
    pub tertiary: Vec<(u16, u32)>,
    /// `(position, placement id, size)`.
    pub placeholder: Option<(i32, u8, u8)>,
    pub client_data: Vec<Vec<u8>>,
    pub textbox: Vec<Vec<u8>>,
}

pub fn shape(spec: &ShapeSpec) -> Vec<u8> {
    let mut children = Vec::new();
    if let Some(group) = spec.group {
        let data: Vec<u8> = group.iter().flat_map(|v| v.to_le_bytes()).collect();
        children.push(atom(1, 0, 0xF009, &data));
    }
    children.push(atom(2, spec.kind, 0xF00A, &words(&[spec.id, spec.flags])));
    let count = spec.properties.len() + spec.complex.len();
    if count > 0 {
        let mut data = Vec::new();
        for &(id, value) in &spec.properties {
            data.extend(id.to_le_bytes());
            data.extend(value.to_le_bytes());
        }
        for (id, complex) in &spec.complex {
            data.extend((id | 0x8000).to_le_bytes());
            let unstated = if spec.headerless.contains(id) { 6 } else { 0 };
            data.extend(
                u32::try_from(complex.len() - unstated)
                    .unwrap()
                    .to_le_bytes(),
            );
        }
        for (_, complex) in &spec.complex {
            data.extend(complex);
        }
        children.push(atom(3, u16::try_from(count).unwrap(), 0xF00B, &data));
    }
    if !spec.tertiary.is_empty() {
        let data: Vec<u8> = spec
            .tertiary
            .iter()
            .flat_map(|&(id, value)| {
                let mut entry = id.to_le_bytes().to_vec();
                entry.extend(value.to_le_bytes());
                entry
            })
            .collect();
        let count = u16::try_from(spec.tertiary.len()).unwrap();
        children.push(atom(3, count, 0xF122, &data));
    }
    if let Some(anchor) = spec.child_anchor {
        let data: Vec<u8> = anchor.iter().flat_map(|v| v.to_le_bytes()).collect();
        children.push(atom(0, 0, 0xF00F, &data));
    }
    if let Some(anchor) = spec.anchor {
        children.push(atom(0, 0, 0xF010, &shorts(&anchor)));
    }
    let mut data = Vec::new();
    if let Some((position, placement, size)) = spec.placeholder {
        let mut atom_data = position.to_le_bytes().to_vec();
        atom_data.extend([placement, size, 0, 0]);
        data.push(atom(0, 0, 0x0BC3, &atom_data));
    }
    data.extend(spec.client_data.iter().cloned());
    if !data.is_empty() {
        children.push(container(0, 0xF011, &data));
    }
    if !spec.textbox.is_empty() {
        children.push(container(0, 0xF00D, &spec.textbox));
    }
    container(0, 0xF004, &children)
}

pub fn text_header(kind: u32) -> Vec<u8> {
    atom(0, 0, 0x0F9F, &words(&[kind]))
}

pub fn text_chars(text: &str) -> Vec<u8> {
    atom(0, 0, 0x0FA0, &utf16(text))
}

/// A placeholder shape holding text of the given type.
pub fn placeholder(
    id: u32,
    place: (i32, u8),
    anchor: [i16; 4],
    text: Option<(u32, &str)>,
) -> Vec<u8> {
    shape(&ShapeSpec {
        kind: 1,
        id,
        flags: 0xA00,
        anchor: Some(anchor),
        placeholder: Some((place.0, place.1, 0)),
        textbox: text.map_or_else(Vec::new, |(kind, text)| {
            vec![text_header(kind), text_chars(text)]
        }),
        ..ShapeSpec::default()
    })
}

/// A slide following [`MASTER_ID`] with a title-only layout.
pub fn slide(shapes: &[Vec<u8>], extra: &[Vec<u8>]) -> Vec<u8> {
    let mut children = vec![slide_atom(7, MASTER_ID, 0x7)];
    children.extend(extra.iter().cloned());
    children.push(drawing(shapes, None));
    children.push(scheme_atom(SCHEME));
    container(0, 0x03EE, &children)
}

pub fn main_master(shapes: &[Vec<u8>], styles: &[Vec<u8>]) -> Vec<u8> {
    let mut children = vec![slide_atom(1, 0, 0)];
    children.extend(styles.iter().cloned());
    children.push(drawing(shapes, None));
    children.push(scheme_atom(SCHEME));
    container(0, 0x03F8, &children)
}

/// A textbox with text of its own.
pub fn textbox(id: u32, anchor: [i16; 4], text: &str) -> Vec<u8> {
    shape(&ShapeSpec {
        kind: 202,
        id,
        flags: 0xA00,
        anchor: Some(anchor),
        textbox: vec![text_header(4), text_chars(text)],
        ..ShapeSpec::default()
    })
}

/// A compressed OLE storage record (MS-PPT section 2.10.36).
pub fn storage(bytes: &[u8]) -> Vec<u8> {
    let mut data = words(&[u32::try_from(bytes.len()).unwrap()]);
    let mut pack = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    pack.write_all(bytes).unwrap();
    data.extend(pack.finish().unwrap());
    atom(0, 1, 0x1011, &data)
}

/// A document information list holding a VBAInfoContainer, which names the
/// macro project by its persist id.
pub fn macro_info(project: u32) -> Vec<u8> {
    let info = container(0, 0x03FF, &[atom(2, 0, 0x0400, &words(&[project, 1, 2]))]);
    container(0, 0x07D0, &[info])
}

/// A document of one master and the given slide containers.
pub fn presentation(slides: Vec<Vec<u8>>) -> Made {
    let mut parts = Parts::default();
    for (n, _) in (0u32..).zip(&slides) {
        parts.slides.push((3 + n, 256 + n, Vec::new()));
    }
    let mut made = Made::default();
    made.add(DOCUMENT, document(&parts));
    made.add(MASTER, main_master(&[], &[]));
    for (n, slide) in (0u32..).zip(slides) {
        made.add(3 + n, slide);
    }
    made
}

/// An `IMsoArray` of elements `size` bytes each, `stated` in its header.
pub fn array(stated: u16, size: usize, data: &[u8]) -> Vec<u8> {
    let count = u16::try_from(data.len() / size).unwrap();
    let mut out: Vec<u8> = [count, count, stated]
        .iter()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    out.extend(data);
    out
}

/// The XML of a part of the deck as it saves.
pub fn saved(deck: Deck, part: &str) -> String {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("saved.pptx");
    EditSession::new(deck)
        .save_as(&path, DeckKind::Pptx, false, &[])
        .unwrap();
    let package = Package::open(&path, &Limits::default(), &NoProgress).unwrap();
    let data = package.part(&PartName::new(part).unwrap()).unwrap();
    String::from_utf8(data.into_owned()).unwrap()
}

pub fn write(bytes: &[u8]) -> (tempfile::TempDir, PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("made.ppt");
    std::fs::write(&path, bytes).unwrap();
    (folder, path)
}

pub fn read(bytes: &[u8]) -> Result<(Deck, Vec<NotCarried>), PptError> {
    let (_folder, path) = write(bytes);
    kernkraft_ppt::read(&path, &OpenOptions::default(), &NoProgress)
}

/// The set text of every shape of a slide, a line each.
pub fn texts(deck: &mut Deck, slide: u32) -> Vec<String> {
    let drawn = deck.layers(SlideId(slide)).unwrap();
    drawn
        .texts
        .iter()
        .flat_map(|t| t.lines.iter().map(|l| l.text.clone()))
        .collect()
}

/// A `___PPT9` programmable tag holding `records`.
pub fn pp9(records: &[Vec<u8>]) -> Vec<u8> {
    programmable("___PPT9", records)
}

/// A `___PPT10` tag holding `records`.
pub fn pp10(records: &[Vec<u8>]) -> Vec<u8> {
    programmable("___PPT10", records)
}

/// The programmable tags holding one binary tag named `name`.
fn programmable(name: &str, records: &[Vec<u8>]) -> Vec<u8> {
    let tag = container(
        0,
        0x138A,
        &[
            atom(0, 0, 0x0FBA, &utf16(name)),
            atom(0, 0, 0x138B, &records.concat()),
        ],
    );
    container(0, 0x1388, &[tag])
}

/// A StyleTextProp9Atom whose items number their text, each from a scheme and
/// a first number, or do not.
pub fn numbering(items: &[Option<(u16, u16)>]) -> Vec<u8> {
    let mut data = Vec::new();
    for item in items {
        // The number flag and, where numbered, the scheme.
        let mask: u32 = if item.is_some() {
            0x0300_0000
        } else {
            0x0200_0000
        };
        data.extend(mask.to_le_bytes());
        match item {
            Some((scheme, start)) => {
                for v in [1, *scheme, *start] {
                    data.extend(v.to_le_bytes());
                }
            }
            None => data.extend(0_u16.to_le_bytes()),
        }
        // No character or language fields.
        data.extend(words(&[0, 0]));
    }
    atom(0, 0, 0x0FAC, &data)
}

/// A string atom of the given instance.
pub fn string(instance: u16, text: &str) -> Vec<u8> {
    atom(0, instance, 0x0FBA, &utf16(text))
}

/// The document's list of external objects, holding hyperlinks as
/// `(id, target, location)`.
pub fn hyperlinks(links: &[(u32, &str, &str)]) -> Vec<u8> {
    let mut children = vec![atom(0, 0, 0x040A, &words(&[100]))];
    for &(id, target, location) in links {
        let mut held = vec![atom(0, 0, 0x0FD3, &words(&[id]))];
        if !target.is_empty() {
            held.push(string(1, target));
        }
        if !location.is_empty() {
            held.push(string(3, location));
        }
        children.push(container(0, 0x0FD7, &held));
    }
    container(0, 0x0409, &children)
}

/// The document's sound collection, each sound as `(id, name, data)`.
pub fn sounds(sounds: &[(u32, &str, &[u8])]) -> Vec<u8> {
    let mut children = vec![atom(0, 0, 0x07E5, &words(&[10]))];
    for &(id, name, data) in sounds {
        children.push(container(
            0,
            0x07E6,
            &[
                string(0, name),
                string(1, ".WAV"),
                string(2, &id.to_string()),
                atom(0, 0, 0x07E7, data),
            ],
        ));
    }
    container(5, 0x07E4, &children)
}

/// What a click or, for `instance` 1, a hover does.
#[derive(Default)]
pub struct Interaction {
    pub instance: u16,
    pub sound: u32,
    pub link: u32,
    pub action: u8,
    pub jump: u8,
    pub link_to: u8,
    pub macro_name: &'static str,
}

pub fn interaction(spec: &Interaction) -> Vec<u8> {
    let mut data = words(&[spec.sound, spec.link]);
    data.extend([spec.action, 0, spec.jump, 0, spec.link_to, 0, 0, 0]);
    let mut children = vec![atom(0, 0, 0x0FF3, &data)];
    if !spec.macro_name.is_empty() {
        children.push(string(2, spec.macro_name));
    }
    container(spec.instance, 0x0FF2, &children)
}

/// The text range a textbox's preceding interaction covers.
pub fn text_range(instance: u16, begin: u32, end: u32) -> Vec<u8> {
    atom(0, instance, 0x0FDF, &words(&[begin, end]))
}

/// The XML of a part of the deck as it saves, and its relationships as
/// `(id, target)`.
pub fn saved_with_links(deck: Deck, part: &str) -> (String, Vec<(String, String)>, Vec<String>) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("saved.pptx");
    EditSession::new(deck)
        .save_as(&path, DeckKind::Pptx, false, &[])
        .unwrap();
    let package = Package::open(&path, &Limits::default(), &NoProgress).unwrap();
    let name = PartName::new(part).unwrap();
    let data = package.part(&name).unwrap().into_owned();
    let links = package
        .relationships(Some(&name))
        .unwrap()
        .into_iter()
        .map(|r| {
            let target = match r.target {
                Target::Part(part) => part.as_str().to_owned(),
                Target::External(address) | Target::Broken(address) => address,
            };
            (r.id, target)
        })
        .collect();
    let parts = package.parts().map(|p| p.as_str().to_owned()).collect();
    (String::from_utf8(data).unwrap(), links, parts)
}
