// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Reading fonts out of Embedded OpenType files (W3C submissions of EOT and
//! MicroType Express).

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use common::{eot, glyphs, mtx, tables};
use kernkraft_typeset::eot::decode;

/// A font that may be redistributed, with glyph programs, composite glyphs
/// and a `cvt` table.
const OWN: &[u8] = include_bytes!("../fonts/LiberationSans-Regular.ttf");

const COMPRESSED: u32 = 0x4;
const XORED: u32 = 0x1000_0000;

/// Tables a decompressed font must keep as they were, `head` but for its
/// checksum and its `loca` format.
fn assert_same_font(a: &[u8], b: &[u8]) {
    let (ta, tb) = (tables(a), tables(b));
    for (tag, data) in &ta {
        let name = String::from_utf8_lossy(tag).into_owned();
        match tag {
            b"glyf" | b"loca" => {}
            b"head" => {
                let other = &tb[tag];
                assert_eq!(data[..8], other[..8], "{name}");
                assert_eq!(data[12..50], other[12..50], "{name}");
            }
            _ => assert_eq!(Some(data), tb.get(tag), "{name}"),
        }
    }
    assert_eq!(glyphs(a), glyphs(b));
}

#[test]
fn plain_compressed_and_xored_eot_give_the_same_font() {
    let plain = decode(&eot(OWN, 0)).unwrap();
    assert_eq!(plain, OWN);
    assert_eq!(decode(&eot(OWN, XORED)).unwrap(), OWN);
    for run_lengths in [false, true] {
        let packed = mtx(OWN, run_lengths);
        let compressed = decode(&eot(&packed, COMPRESSED)).unwrap();
        assert_same_font(OWN, &compressed);
        let both = decode(&eot(&packed, COMPRESSED | XORED)).unwrap();
        assert_eq!(both, compressed);
    }
}

#[test]
fn a_cut_eot_never_panics() {
    for file in [
        eot(
            &mtx(include_bytes!("../fonts/Caladea-Regular.ttf"), true),
            COMPRESSED,
        ),
        eot(include_bytes!("../fonts/Caladea-Regular.ttf"), 0),
    ] {
        for end in (0..file.len()).step_by(97).chain(0..200) {
            assert!(decode(&file[..end.min(file.len())]).is_err() || end >= file.len());
        }
        // Every 101st byte changed: an error or another font, never a panic.
        for at in (0..file.len()).step_by(101) {
            let mut changed = file.clone();
            changed[at] ^= 0xA5;
            let _ = decode(&changed);
        }
    }
}

#[test]
fn a_root_string_or_a_wrong_checksum_is_refused() {
    let mut file = eot(OWN, 0);
    // RootStringCheckSum is 20 bytes before the font data (EOT 3.3).
    let at = file.len() - OWN.len() - 20;
    assert_eq!(file[at..at + 4], 0x5047_5342u32.to_le_bytes());
    file[at] ^= 1;
    assert!(decode(&file).is_err());
}

#[test]
fn a_block_that_claims_more_than_it_holds_is_refused() {
    // A block that claims 16 MiB of output from a few bytes runs out of
    // input; it must not panic or hang.
    let mut block = vec![0xFF; 16];
    block[0] = 0;
    let mut data = vec![3, 0x7F, 0xFF, 0xFF, 0, 0, 26, 0, 0, 27];
    data.extend(block);
    data.push(0);
    assert!(decode(&eot(&data, COMPRESSED)).is_err());
}

#[test]
fn a_font_size_beyond_the_limit_is_refused_before_it_is_allocated() {
    let mut file = eot(OWN, 0);
    // `FontDataSize`, the second field of the header.
    file[4..8].copy_from_slice(&(65u32 * 1024 * 1024).to_le_bytes());
    let refused = decode(&file).unwrap_err().to_string();
    assert!(refused.contains("larger than any font"), "{refused}");
}

#[test]
#[ignore = "needs the private reference decks in KERN_REFERENCE_DIR"]
fn every_embedded_font_of_the_reference_decks_opens() {
    let Some(dir) = std::env::var_os("KERN_REFERENCE_DIR") else {
        eprintln!("skipped: KERN_REFERENCE_DIR is not set");
        return;
    };
    let limits = kernkraft_opc::Limits::default();
    let mut fonts = 0;
    for deck in std::fs::read_dir(std::path::Path::new(&dir).join("decks")).unwrap() {
        let deck = deck.unwrap().path();
        let name = deck.file_name().unwrap().to_string_lossy().into_owned();
        let pptx = deck.join(format!("{name}.pptx"));
        if !pptx.is_file() {
            continue;
        }
        let package =
            kernkraft_opc::Package::from_bytes(std::fs::read(&pptx).unwrap(), &limits).unwrap();
        for part in package.parts().cloned().collect::<Vec<_>>() {
            let part_name = format!("{part:?}");
            if !part_name.contains(".fntdata") {
                continue;
            }
            let font = decode(&package.part(&part).unwrap())
                .unwrap_or_else(|e| panic!("{name} {part_name}: {e}"));
            let face = skrifa::FontRef::from_index(&font, 0).unwrap();
            let drawn = draw_every_glyph(&face);
            assert!(drawn > 0, "{name} {part_name}");
            fonts += 1;
        }
    }
    eprintln!("{fonts} embedded fonts open");
    assert!(fonts > 0, "no embedded font found");
}

/// Draws every glyph of `face`, unhinted and hinted, and counts those that
/// draw.
fn draw_every_glyph(face: &skrifa::FontRef<'_>) -> usize {
    use skrifa::instance::{LocationRef, Size};
    use skrifa::outline::{DrawSettings, OutlinePen};
    use skrifa::MetadataProvider;

    struct Count(usize);
    impl OutlinePen for Count {
        fn move_to(&mut self, _: f32, _: f32) {
            self.0 += 1;
        }
        fn line_to(&mut self, _: f32, _: f32) {}
        fn quad_to(&mut self, _: f32, _: f32, _: f32, _: f32) {}
        fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: f32) {}
        fn close(&mut self) {}
    }
    let outlines = face.outline_glyphs();
    let mut drawn = 0;
    for (id, glyph) in outlines.iter() {
        let mut pen = Count(0);
        glyph
            .draw(
                DrawSettings::unhinted(Size::unscaled(), LocationRef::default()),
                &mut pen,
            )
            .unwrap_or_else(|e| panic!("glyph {id:?}: {e}"));
        drawn += usize::from(pen.0 > 0);
    }
    drawn
}
