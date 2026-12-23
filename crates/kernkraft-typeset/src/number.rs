// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The numbers of automatically numbered paragraphs, in every scheme of
//! `ST_TextAutonumberScheme` (ECMA-376-1 20.1.10.61). The letters of the
//! alphabets and what follows the last of them are those of
//! `ST_NumberFormat` (ECMA-376-1 17.18.59).

/// What a scheme counts in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Digits {
    Arabic,
    FullWidth,
    RomanLower,
    RomanUpper,
    LatinLower,
    LatinUpper,
    ArabicAlpha,
    ArabicAbjad,
    Hebrew,
    ThaiAlpha,
    Thai,
    HindiConsonants,
    HindiVowels,
    Hindi,
    /// 1 to 10 in circles, then plain figures.
    Circled,
    CircledBlack,
    /// Chinese counting below the limit, digit by digit from it.
    ChineseTo(u32),
}

/// What stands around the number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Around {
    Nothing,
    Period,
    FullWidthPeriod,
    Paren,
    Parens,
    Minus,
}

macro_rules! schemes {
    ($($name:literal => $variant:ident($digits:expr, $around:ident)),+ $(,)?) => {
        /// An automatic numbering scheme.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum NumberScheme {
            $($variant),+
        }

        impl NumberScheme {
            /// Every scheme.
            pub const ALL: &'static [NumberScheme] = &[$(NumberScheme::$variant),+];

            /// The scheme's name in `ST_TextAutonumberScheme`.
            pub fn name(self) -> &'static str {
                match self {
                    $(NumberScheme::$variant => $name),+
                }
            }

            /// The scheme `ST_TextAutonumberScheme` calls `name`.
            pub fn from_name(name: &str) -> Option<NumberScheme> {
                match name {
                    $($name => Some(NumberScheme::$variant),)+
                    _ => None,
                }
            }

            fn parts(self) -> (Digits, Around) {
                match self {
                    $(NumberScheme::$variant => ($digits, Around::$around)),+
                }
            }
        }
    };
}

/// Where simplified Chinese counting turns to digits (20.1.10.61, "TypeA
/// 1-99, TypeC 100-").
const SIMPLIFIED_LIMIT: u32 = 100;
/// The same for traditional Chinese ("TypeA 1-19, TypeC 20-").
const TRADITIONAL_LIMIT: u32 = 20;
/// Japanese and Korean numbers are written digit by digit from 1.
const DIGITAL: u32 = 0;

schemes! {
    "alphaLcParenBoth" => AlphaLcParenBoth(Digits::LatinLower, Parens),
    "alphaUcParenBoth" => AlphaUcParenBoth(Digits::LatinUpper, Parens),
    "alphaLcParenR" => AlphaLcParenR(Digits::LatinLower, Paren),
    "alphaUcParenR" => AlphaUcParenR(Digits::LatinUpper, Paren),
    "alphaLcPeriod" => AlphaLcPeriod(Digits::LatinLower, Period),
    "alphaUcPeriod" => AlphaUcPeriod(Digits::LatinUpper, Period),
    "arabicParenBoth" => ArabicParenBoth(Digits::Arabic, Parens),
    "arabicParenR" => ArabicParenR(Digits::Arabic, Paren),
    "arabicPeriod" => ArabicPeriod(Digits::Arabic, Period),
    "arabicPlain" => ArabicPlain(Digits::Arabic, Nothing),
    "romanLcParenBoth" => RomanLcParenBoth(Digits::RomanLower, Parens),
    "romanUcParenBoth" => RomanUcParenBoth(Digits::RomanUpper, Parens),
    "romanLcParenR" => RomanLcParenR(Digits::RomanLower, Paren),
    "romanUcParenR" => RomanUcParenR(Digits::RomanUpper, Paren),
    "romanLcPeriod" => RomanLcPeriod(Digits::RomanLower, Period),
    "romanUcPeriod" => RomanUcPeriod(Digits::RomanUpper, Period),
    "circleNumDbPlain" => CircleNumDbPlain(Digits::Circled, Nothing),
    "circleNumWdBlackPlain" => CircleNumWdBlackPlain(Digits::CircledBlack, Nothing),
    "circleNumWdWhitePlain" => CircleNumWdWhitePlain(Digits::Circled, Nothing),
    "arabicDbPeriod" => ArabicDbPeriod(Digits::FullWidth, FullWidthPeriod),
    "arabicDbPlain" => ArabicDbPlain(Digits::FullWidth, Nothing),
    "ea1ChsPeriod" => Ea1ChsPeriod(Digits::ChineseTo(SIMPLIFIED_LIMIT), Period),
    "ea1ChsPlain" => Ea1ChsPlain(Digits::ChineseTo(SIMPLIFIED_LIMIT), Nothing),
    "ea1ChtPeriod" => Ea1ChtPeriod(Digits::ChineseTo(TRADITIONAL_LIMIT), Period),
    "ea1ChtPlain" => Ea1ChtPlain(Digits::ChineseTo(TRADITIONAL_LIMIT), Nothing),
    "ea1JpnChsDbPeriod" => Ea1JpnChsDbPeriod(Digits::ChineseTo(DIGITAL), FullWidthPeriod),
    "ea1JpnKorPlain" => Ea1JpnKorPlain(Digits::ChineseTo(DIGITAL), Nothing),
    "ea1JpnKorPeriod" => Ea1JpnKorPeriod(Digits::ChineseTo(DIGITAL), Period),
    "arabic1Minus" => Arabic1Minus(Digits::ArabicAlpha, Minus),
    "arabic2Minus" => Arabic2Minus(Digits::ArabicAbjad, Minus),
    "hebrew2Minus" => Hebrew2Minus(Digits::Hebrew, Minus),
    "thaiAlphaPeriod" => ThaiAlphaPeriod(Digits::ThaiAlpha, Period),
    "thaiAlphaParenR" => ThaiAlphaParenR(Digits::ThaiAlpha, Paren),
    "thaiAlphaParenBoth" => ThaiAlphaParenBoth(Digits::ThaiAlpha, Parens),
    "thaiNumPeriod" => ThaiNumPeriod(Digits::Thai, Period),
    "thaiNumParenR" => ThaiNumParenR(Digits::Thai, Paren),
    "thaiNumParenBoth" => ThaiNumParenBoth(Digits::Thai, Parens),
    "hindiAlphaPeriod" => HindiAlphaPeriod(Digits::HindiVowels, Period),
    "hindiNumPeriod" => HindiNumPeriod(Digits::Hindi, Period),
    "hindiNumParenR" => HindiNumParenR(Digits::Hindi, Paren),
    "hindiAlpha1Period" => HindiAlpha1Period(Digits::HindiConsonants, Period),
}

impl NumberScheme {
    /// What a paragraph numbered `number` shows, counting from 1.
    pub fn label(self, number: u32) -> String {
        let (digits, around) = self.parts();
        let number = number.max(1);
        let text = digits.write(number);
        match around {
            Around::Nothing => text,
            Around::Period => text + ".",
            Around::FullWidthPeriod => text + "\u{FF0E}",
            Around::Paren => text + ")",
            Around::Parens => format!("({text})"),
            Around::Minus => text + "-",
        }
    }
}

/// The Arabic alphabet in its usual order (17.18.59, `arabicAlpha`).
const ARABIC_ALPHA: &[(char, char)] = &[
    ('\u{623}', '\u{623}'),
    ('\u{628}', '\u{628}'),
    ('\u{62A}', '\u{63A}'),
    ('\u{641}', '\u{648}'),
    ('\u{64A}', '\u{64A}'),
];
/// The Arabic letters in abjad order (`arabicAbjad`).
const ARABIC_ABJAD: &str = "\u{623}\u{628}\u{62C}\u{62F}\u{647}\u{648}\u{632}\u{62D}\u{637}\u{64A}\u{643}\u{644}\u{645}\u{646}\u{633}\u{639}\u{641}\u{635}\u{642}\u{631}\u{634}\u{62A}\u{62B}\u{62E}\u{630}\u{636}\u{63A}\u{638}";
const HEBREW: &[(char, char)] = &[
    ('\u{5D0}', '\u{5D9}'),
    ('\u{5DB}', '\u{5DC}'),
    ('\u{5DE}', '\u{5DE}'),
    ('\u{5E0}', '\u{5E2}'),
    ('\u{5E4}', '\u{5E4}'),
    ('\u{5E6}', '\u{5EA}'),
];
const THAI: &[(char, char)] = &[
    ('\u{E01}', '\u{E02}'),
    ('\u{E04}', '\u{E04}'),
    ('\u{E07}', '\u{E23}'),
    ('\u{E25}', '\u{E25}'),
    ('\u{E27}', '\u{E2E}'),
];
/// The set `hindiVowels` lists, which holds the consonants.
const HINDI_CONSONANTS: &[(char, char)] = &[('\u{915}', '\u{939}')];
/// The set `hindiConsonants` lists: the vowels, then the first vowel with
/// anusvara and with visarga.
const HINDI_VOWELS: (char, char) = ('\u{905}', '\u{914}');
const HINDI_VOWEL_SIGNS: [&str; 2] = ["\u{905}\u{902}", "\u{905}\u{903}"];
const ROMAN: [(u32, &str); 13] = [
    (1000, "m"),
    (900, "cm"),
    (500, "d"),
    (400, "cd"),
    (100, "c"),
    (90, "xc"),
    (50, "l"),
    (40, "xl"),
    (10, "x"),
    (9, "ix"),
    (5, "v"),
    (4, "iv"),
    (1, "i"),
];
const CHINESE_DIGITS: [char; 10] = [
    '\u{3007}', '\u{4E00}', '\u{4E8C}', '\u{4E09}', '\u{56DB}', '\u{4E94}', '\u{516D}', '\u{4E03}',
    '\u{516B}', '\u{4E5D}',
];
const CHINESE_TEN: char = '\u{5341}';
/// The circled figures 1 to 10, white and black.
const CIRCLED_ONE: u32 = 0x2460;
const BLACK_CIRCLED_ONE: u32 = 0x2776;
const CIRCLED_LAST: u32 = 10;
const FULL_WIDTH_ZERO: u32 = 0xFF10;
const THAI_ZERO: u32 = 0x0E50;
const HINDI_ZERO: u32 = 0x0966;

impl Digits {
    fn write(self, number: u32) -> String {
        match self {
            Digits::Arabic => number.to_string(),
            Digits::FullWidth => digits_from(number, FULL_WIDTH_ZERO),
            Digits::Thai => digits_from(number, THAI_ZERO),
            Digits::Hindi => digits_from(number, HINDI_ZERO),
            Digits::RomanLower => roman(number),
            Digits::RomanUpper => roman(number).to_ascii_uppercase(),
            Digits::LatinLower => repeated(&letters(&[('a', 'z')]), number),
            Digits::LatinUpper => repeated(&letters(&[('A', 'Z')]), number),
            Digits::ArabicAlpha => repeated(&letters(ARABIC_ALPHA), number),
            Digits::ArabicAbjad => repeated(
                &ARABIC_ABJAD.chars().map(String::from).collect::<Vec<_>>(),
                number,
            ),
            Digits::ThaiAlpha => repeated(&letters(THAI), number),
            Digits::HindiConsonants => repeated(&letters(HINDI_CONSONANTS), number),
            Digits::HindiVowels => {
                let mut set = letters(&[HINDI_VOWELS]);
                set.extend(HINDI_VOWEL_SIGNS.map(String::from));
                repeated(&set, number)
            }
            Digits::Hebrew => hebrew(number),
            Digits::Circled => circled(number, CIRCLED_ONE),
            Digits::CircledBlack => circled(number, BLACK_CIRCLED_ONE),
            Digits::ChineseTo(limit) => chinese(number, limit),
        }
    }
}

fn digits_from(number: u32, zero: u32) -> String {
    number
        .to_string()
        .chars()
        .filter_map(|d| char::from_u32(zero + d.to_digit(10)?))
        .collect()
}

fn letters(ranges: &[(char, char)]) -> Vec<String> {
    ranges
        .iter()
        .flat_map(|&(first, last)| first..=last)
        .map(String::from)
        .collect()
}

/// The set's letter for `number`, written once more for each time the set
/// has been gone through.
fn repeated(set: &[String], number: u32) -> String {
    let index = (number - 1) as usize;
    set[index % set.len()].repeat(index / set.len() + 1)
}

/// As [`repeated`], with the last letter and not the letter itself written
/// for each time through (17.18.59, `hebrew2`).
fn hebrew(number: u32) -> String {
    let set = letters(HEBREW);
    let index = (number - 1) as usize;
    let mut text = set[index % set.len()].clone();
    text.push_str(&set[set.len() - 1].repeat(index / set.len()));
    text
}

fn roman(mut number: u32) -> String {
    let mut text = String::new();
    for (value, letters) in ROMAN {
        while number >= value {
            text.push_str(letters);
            number -= value;
        }
    }
    text
}

fn circled(number: u32, one: u32) -> String {
    match char::from_u32(one + number - 1) {
        Some(c) if number <= CIRCLED_LAST => c.to_string(),
        _ => number.to_string(),
    }
}

/// Counting with the character for ten below `limit`, which is at most 100,
/// and digit by digit from it.
fn chinese(number: u32, limit: u32) -> String {
    if number >= limit {
        return number
            .to_string()
            .chars()
            .filter_map(|d| d.to_digit(10))
            .map(|d| CHINESE_DIGITS[d as usize])
            .collect();
    }
    let (tens, ones) = (number / 10, number % 10);
    let mut text = String::new();
    if tens > 1 {
        text.push(CHINESE_DIGITS[tens as usize]);
    }
    if tens > 0 {
        text.push(CHINESE_TEN);
    }
    if ones > 0 {
        text.push(CHINESE_DIGITS[ones as usize]);
    }
    text
}
