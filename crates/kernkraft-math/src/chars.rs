// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! What mathematics makes of characters: the letters of the Mathematical
//! Alphanumeric Symbols block (Unicode 16.0, 22.2) that a run's style asks
//! for, and the class a character is spaced as.

use crate::model::{RunStyle, Script, Weight};

/// The class of an atom, which sets the space around it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Class {
    Ordinary,
    Operator,
    Binary,
    Relation,
    Open,
    Close,
    Punctuation,
    /// A built structure, such as a fraction or bracketed group.
    Inner,
}

pub(crate) fn class(c: char) -> Class {
    match c {
        '='
        | '<'
        | '>'
        | ':'
        | '∶'
        | '∣'
        | '∝'
        | '∼'
        | '≃'
        | '≅'
        | '≈'
        | '≠'
        | '≡'
        | '≤'
        | '≥'
        | '≪'
        | '≫'
        | '≺'
        | '≻'
        | '⊂'
        | '⊃'
        | '⊆'
        | '⊇'
        | '∈'
        | '∉'
        | '∋'
        | '⊥'
        | '∥'
        | '≔'
        | '≜'
        | '≝'
        | '≐'
        | '⊢'
        | '⊨'
        | '≲'
        | '≳'
        | '⊑'
        | '⊒'
        | '≍'
        | '≈'..='≏' => Class::Relation,
        '←'..='⇿' | '⟵'..='⟿' => Class::Relation,
        '+' | '−' | '±' | '∓' | '×' | '÷' | '⋅' | '∗' | '∘' | '∙' | '∪' | '∩' | '∨' | '∧' | '⊕'
        | '⊖' | '⊗' | '⊘' | '⊙' | '⋆' | '∖' | '⊔' | '⊓' | '†' | '‡' | '⋄' => {
            Class::Binary
        }
        '(' | '[' | '{' | '⟨' | '⌈' | '⌊' | '⟦' => Class::Open,
        ')' | ']' | '}' | '⟩' | '⌉' | '⌋' | '⟧' | '!' => Class::Close,
        ',' | ';' => Class::Punctuation,
        '⋯' | '…' => Class::Inner,
        '∑' | '∏' | '∐' | '⋃' | '⋂' | '⋁' | '⋀' | '⨁' | '⨂' | '⨀' => {
            Class::Operator
        }
        _ if is_integral(c) => Class::Operator,
        _ => Class::Ordinary,
    }
}

pub(crate) fn is_integral(c: char) -> bool {
    matches!(c, '∫'..='∳' | '⨋'..='⨜')
}

/// The space between two classes, in eighteenths of an em, and whether it
/// stays in scripts (The TeXbook, chapter 18).
pub(crate) fn space(left: Class, right: Class) -> (f64, bool) {
    use Class::{Binary, Close, Inner, Open, Operator, Ordinary, Punctuation, Relation};
    const THIN: f64 = 3.0;
    const MEDIUM: f64 = 4.0;
    const THICK: f64 = 5.0;
    match (left, right) {
        (Ordinary | Operator | Close | Inner, Operator) => (THIN, true),
        (Operator, Ordinary) => (THIN, true),
        (Ordinary | Close | Inner, Binary) | (Binary, Ordinary | Operator | Open | Inner) => {
            (MEDIUM, false)
        }
        (Ordinary | Operator | Close | Inner, Relation)
        | (Relation, Ordinary | Operator | Open | Inner) => (THICK, false),
        (Ordinary | Operator | Close, Inner) | (Inner, Ordinary | Open | Punctuation | Inner) => {
            (THIN, false)
        }
        (Punctuation, Ordinary | Operator | Relation | Open | Close | Punctuation | Inner) => {
            (THIN, false)
        }
        (Open, _) | (_, Close) => (0.0, false),
        _ => (0.0, false),
    }
}

/// The character shown for one of a run's text: the mathematical letter its
/// style asks for, and the mathematical forms of the hyphen and asterisk.
pub(crate) fn shown(c: char, style: RunStyle) -> char {
    if style.normal {
        return c;
    }
    match c {
        '-' => return '−',
        '*' => return '∗',
        '\'' => return '′',
        _ => {}
    }
    let greek_lower = matches!(c, 'α'..='ω' | '∂' | 'ϵ' | 'ϑ' | 'ϰ' | 'ϕ' | 'ϱ' | 'ϖ');
    let weight = style.weight.unwrap_or(
        if (c.is_ascii_alphabetic() || greek_lower) && style.script == Script::Roman {
            Weight::Italic
        } else {
            Weight::Plain
        },
    );
    alphanumeric(c, style.script, weight).unwrap_or(c)
}

/// The Mathematical Alphanumeric Symbol for a Latin or Greek letter or a
/// digit, where Unicode has one.
fn alphanumeric(c: char, script: Script, weight: Weight) -> Option<char> {
    let bold = matches!(weight, Weight::Bold | Weight::BoldItalic);
    let italic = matches!(weight, Weight::Italic | Weight::BoldItalic);
    if c.is_ascii_alphabetic() {
        return latin(c, script, bold, italic);
    }
    if c.is_ascii_digit() {
        let start: u32 = match (script, bold) {
            (Script::DoubleStruck, _) => 0x1D7D8,
            (Script::SansSerif, false) => 0x1D7E2,
            (Script::SansSerif, true) => 0x1D7EC,
            (Script::Monospace, _) => 0x1D7F6,
            (_, true) => 0x1D7CE,
            (_, false) => return None,
        };
        return char::from_u32(start + (u32::from(c) - u32::from('0')));
    }
    greek(c, bold, italic)
}

/// Where the alphabet of a script, weight and slant starts.
fn latin(c: char, script: Script, bold: bool, italic: bool) -> Option<char> {
    let start: u32 = match (script, bold, italic) {
        (Script::Roman, false, false) => return None,
        (Script::Roman, true, false) => 0x1D400,
        (Script::Roman, false, true) => 0x1D434,
        (Script::Roman, true, true) => 0x1D468,
        (Script::Script, false, _) => 0x1D49C,
        (Script::Script, true, _) => 0x1D4D0,
        (Script::Fraktur, false, _) => 0x1D504,
        (Script::Fraktur, true, _) => 0x1D56C,
        (Script::DoubleStruck, _, _) => 0x1D538,
        (Script::SansSerif, false, false) => 0x1D5A0,
        (Script::SansSerif, true, false) => 0x1D5D4,
        (Script::SansSerif, false, true) => 0x1D608,
        (Script::SansSerif, true, true) => 0x1D63C,
        (Script::Monospace, _, _) => 0x1D670,
    };
    // The letters that were encoded before the block, in the Letterlike
    // Symbols, leaving holes in it.
    let held = match (start, c) {
        (0x1D434, 'h') => Some('ℎ'),
        (0x1D49C, 'B') => Some('ℬ'),
        (0x1D49C, 'E') => Some('ℰ'),
        (0x1D49C, 'F') => Some('ℱ'),
        (0x1D49C, 'H') => Some('ℋ'),
        (0x1D49C, 'I') => Some('ℐ'),
        (0x1D49C, 'L') => Some('ℒ'),
        (0x1D49C, 'M') => Some('ℳ'),
        (0x1D49C, 'R') => Some('ℛ'),
        (0x1D49C, 'e') => Some('ℯ'),
        (0x1D49C, 'g') => Some('ℊ'),
        (0x1D49C, 'o') => Some('ℴ'),
        (0x1D504, 'C') => Some('ℭ'),
        (0x1D504, 'H') => Some('ℌ'),
        (0x1D504, 'I') => Some('ℑ'),
        (0x1D504, 'R') => Some('ℜ'),
        (0x1D504, 'Z') => Some('ℨ'),
        (0x1D538, 'C') => Some('ℂ'),
        (0x1D538, 'H') => Some('ℍ'),
        (0x1D538, 'N') => Some('ℕ'),
        (0x1D538, 'P') => Some('ℙ'),
        (0x1D538, 'Q') => Some('ℚ'),
        (0x1D538, 'R') => Some('ℝ'),
        (0x1D538, 'Z') => Some('ℤ'),
        _ => None,
    };
    if held.is_some() {
        return held;
    }
    let place = if c.is_ascii_uppercase() {
        u32::from(c) - u32::from('A')
    } else {
        26 + u32::from(c) - u32::from('a')
    };
    char::from_u32(start + place)
}

/// Greek letters have bold, italic and bold italic forms in the block.
fn greek(c: char, bold: bool, italic: bool) -> Option<char> {
    let start: u32 = match (bold, italic) {
        (false, false) => return None,
        (true, false) => 0x1D6A8,
        (false, true) => 0x1D6E2,
        (true, true) => 0x1D71C,
    };
    // The order of each Greek alphabet of the block.
    let place = match c {
        'ϴ' => 17,
        'Α'..='Ω' => u32::from(c) - u32::from('Α'),
        '∇' => 25,
        'α'..='ω' => 26 + u32::from(c) - u32::from('α'),
        '∂' => 51,
        'ϵ' => 52,
        'ϑ' => 53,
        'ϰ' => 54,
        'ϕ' => 55,
        'ϱ' => 56,
        'ϖ' => 57,
        _ => return None,
    };
    char::from_u32(start + place)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn styled(c: char, script: Script, weight: Option<Weight>) -> char {
        shown(
            c,
            RunStyle {
                script,
                weight,
                ..RunStyle::default()
            },
        )
    }

    #[test]
    fn letters_are_italic_and_digits_upright_unless_asked() {
        assert_eq!(styled('x', Script::Roman, None), '\u{1D465}');
        assert_eq!(styled('h', Script::Roman, None), 'ℎ');
        assert_eq!(styled('α', Script::Roman, None), '\u{1D6FC}');
        assert_eq!(styled('Γ', Script::Roman, None), 'Γ');
        assert_eq!(styled('2', Script::Roman, None), '2');
        assert_eq!(styled('x', Script::Roman, Some(Weight::Plain)), 'x');
        assert_eq!(styled('A', Script::Roman, Some(Weight::Bold)), '\u{1D400}');
        assert_eq!(styled('R', Script::DoubleStruck, None), 'ℝ');
        assert_eq!(styled('A', Script::DoubleStruck, None), '\u{1D538}');
        assert_eq!(styled('F', Script::Script, None), 'ℱ');
        assert_eq!(styled('-', Script::Roman, None), '−');
    }
}
