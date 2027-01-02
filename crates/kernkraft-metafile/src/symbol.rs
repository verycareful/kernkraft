// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Adobe's Symbol encoding in Unicode, for pictures that use the Symbol font
//! where there is none.

/// The characters of the codes 0x20 to 0x7E.
const LOW: &str = " !∀#∃%&∋()∗+,−./0123456789:;<=>?≅ΑΒΧΔΕΦΓΗΙϑΚΛΜΝΟΠΘΡΣΤΥςΩΞΨΖ[∴]⊥_‾αβχδεφγηιϕκλμνοπθρστυϖωξψζ{|}∼";
/// The characters of the codes 0xA0 to 0xFE. 0xF0 has none.
const HIGH: &str = "€ϒ′≤⁄∞ƒ♣♦♥♠↔←↑→↓°±″≥×∝∂•÷≠≡≈…⏐⎯↵ℵℑℜ℘⊗⊕∅∩∪⊃⊇⊄⊂⊆∈∉∠∇®©™∏√⋅¬∧∨⇔⇐⇑⇒⇓◊⟨®©™∑⎛⎜⎝⎡⎢⎣⎧⎨⎩⎪\u{FFFD}⟩∫⌠⎮⌡⎞⎟⎠⎤⎥⎦⎫⎬⎭";

/// The Unicode character a Symbol font shows for `c`, a code of the font or
/// its place in the private use area. Any other character is itself.
pub(crate) fn unicode(c: char) -> char {
    let code = match u32::from(c) {
        private @ 0xF020..=0xF0FF => private - 0xF000,
        other => other,
    };
    let found = match code {
        0x20..=0x7E => LOW.chars().nth((code - 0x20) as usize),
        0xA0..=0xFE => HIGH.chars().nth((code - 0xA0) as usize),
        _ => None,
    };
    found.unwrap_or(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_code_has_its_character() {
        assert_eq!(LOW.chars().count(), 0x7F - 0x20);
        assert_eq!(HIGH.chars().count(), 0xFF - 0xA0);
        assert_eq!(unicode('q'), 'θ');
        assert_eq!(unicode('\u{F0E5}'), '∑');
        assert_eq!(unicode('\u{B8}'), '÷');
    }
}
