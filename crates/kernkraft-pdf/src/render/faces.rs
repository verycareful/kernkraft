// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The fonts read for drawing, kept between renders of a document: what a
//! font draws with (its program read and parsed, or the face standing in for
//! it) and the glyph outlines drawn from it. Every snapshot of one opened file
//! shares one store, bounded by the bytes of the programs it holds; an entry
//! is kept for one snapshot, one font object and one font list, since an edit
//! can change a font and another list can choose another substitute.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};

use crate::render::glyphs::Face;
use crate::syntax::ObjectId;

/// The most bytes of font programs the store holds for one opened file. A
/// quarter of the 256 MiB MuPDF holds for all of a document's resources
/// (`FZ_STORE_DEFAULT`, include/mupdf/fitz/store.h): the subset fonts of a
/// page are tens of kilobytes each, so this keeps the fonts of a long
/// document together with a few whole CJK faces of 10 to 20 MB.
pub(crate) const MAX_FONT_BYTES: usize = 64 << 20;

/// A snapshot ([`Document::serial`](crate::doc::Document)), its font object,
/// and the [`FontList::id`](kernkraft_font::FontList::id) of the list the
/// substitutes came from (`None` for no list).
pub(crate) type Key = (u64, ObjectId, Option<u64>);

/// Fonts by [`Key`]. A lookup or insert marks its entry as the most recently
/// used; an insert that takes the store over its bound drops the entries used
/// longest ago until it is under it again, never the one just inserted.
pub(crate) struct Faces {
    limit: usize,
    held: usize,
    entries: HashMap<Key, (Arc<Face>, u64)>,
    /// The keys by the tick of their last use, the oldest first.
    by_use: BTreeMap<u64, Key>,
    tick: u64,
    /// The face files read for substitutes, while any font holds them: two
    /// fonts that take one face share its bytes.
    files: HashMap<PathBuf, Weak<[u8]>>,
}

impl Faces {
    pub(crate) fn new(limit: usize) -> Self {
        Self {
            limit,
            held: 0,
            entries: HashMap::new(),
            by_use: BTreeMap::new(),
            tick: 0,
            files: HashMap::new(),
        }
    }

    pub(crate) fn get(&mut self, key: &Key) -> Option<Arc<Face>> {
        let tick = self.next_tick();
        let (face, used) = self.entries.get_mut(key)?;
        self.by_use.remove(used);
        *used = tick;
        self.by_use.insert(tick, *key);
        Some(face.clone())
    }

    /// Keeps `face` under `key`. When another reader put one there first,
    /// that one is kept and given back, so every reader draws with the same.
    pub(crate) fn insert(&mut self, key: Key, face: Arc<Face>) -> Arc<Face> {
        if let Some(kept) = self.get(&key) {
            return kept;
        }
        let tick = self.next_tick();
        self.held = self.held.saturating_add(face.bytes());
        self.entries.insert(key, (face.clone(), tick));
        self.by_use.insert(tick, key);
        while self.held > self.limit {
            let Some((&oldest_tick, &oldest)) = self.by_use.first_key_value() else {
                break;
            };
            if oldest == key {
                break;
            }
            self.by_use.remove(&oldest_tick);
            if let Some((dropped, _)) = self.entries.remove(&oldest) {
                self.held = self.held.saturating_sub(dropped.bytes());
            }
        }
        face
    }

    /// The bytes of the face file at `path` when a font still holds them.
    pub(crate) fn file(&mut self, path: &Path) -> Option<Arc<[u8]>> {
        let bytes = self.files.get(path)?.upgrade();
        if bytes.is_none() {
            self.files.remove(path);
        }
        bytes
    }

    pub(crate) fn keep_file(&mut self, path: &Path, bytes: &Arc<[u8]>) {
        self.files.retain(|_, held| held.strong_count() > 0);
        self.files.insert(path.to_path_buf(), Arc::downgrade(bytes));
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    #[cfg(test)]
    pub(crate) fn held(&self) -> usize {
        self.held
    }

    fn next_tick(&mut self) -> u64 {
        // A u64 counted up by one per use does not wrap in practice; were it
        // to, ordering would be lost and nothing else.
        self.tick = self.tick.wrapping_add(1);
        self.tick
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(number: u32) -> Key {
        (
            1,
            ObjectId {
                number,
                generation: 0,
            },
            None,
        )
    }

    fn face(bytes: usize) -> Arc<Face> {
        Arc::new(Face::holding(bytes))
    }

    #[test]
    fn an_insert_over_the_bound_drops_the_face_used_longest_ago() {
        let mut faces = Faces::new(300);
        faces.insert(key(1), face(100));
        faces.insert(key(2), face(100));
        faces.insert(key(3), face(100));
        assert!(faces.get(&key(1)).is_some());

        faces.insert(key(4), face(100));

        assert_eq!(faces.len(), 3);
        assert_eq!(faces.held(), 300);
        assert!(faces.get(&key(2)).is_none());
        for kept in [1, 3, 4] {
            assert!(faces.get(&key(kept)).is_some(), "{kept}");
        }
    }

    #[test]
    fn a_face_larger_than_the_bound_is_kept_alone() {
        let mut faces = Faces::new(300);
        faces.insert(key(1), face(100));

        faces.insert(key(2), face(400));

        assert_eq!(faces.len(), 1);
        assert_eq!(faces.held(), 400);
        assert!(faces.get(&key(2)).is_some());
    }

    #[test]
    fn a_second_insert_under_a_key_gives_back_the_face_kept_first() {
        let mut faces = Faces::new(300);
        let first = faces.insert(key(1), face(100));

        let second = faces.insert(key(1), face(100));

        assert!(Arc::ptr_eq(&first, &second));
        assert_eq!(faces.len(), 1);
        assert_eq!(faces.held(), 100);
    }

    #[test]
    fn the_same_font_in_another_snapshot_or_list_is_its_own_entry() {
        let mut faces = Faces::new(300);
        let (serial, id, list) = key(1);
        faces.insert((serial, id, list), face(10));

        assert!(faces.get(&(serial + 1, id, list)).is_none());
        assert!(faces.get(&(serial, id, Some(7))).is_none());
        assert!(faces.get(&(serial, id, list)).is_some());
    }

    #[test]
    fn a_face_file_is_shared_while_a_font_holds_it() {
        let mut faces = Faces::new(300);
        let path = Path::new("/fonts/serif.ttf");
        let bytes: Arc<[u8]> = vec![1_u8, 2, 3].into();
        faces.keep_file(path, &bytes);

        let shared = faces.file(path);
        assert!(shared.is_some_and(|shared| Arc::ptr_eq(&shared, &bytes)));

        drop(bytes);
        assert!(faces.file(path).is_none());
    }
}
