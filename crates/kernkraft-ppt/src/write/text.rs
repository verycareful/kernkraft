// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Text bodies and styles as DrawingML (MS-PPT sections 2.9.14 to 2.9.58;
//! ECMA-376 Part 1, 21.1.2).

use crate::document::Font;
use crate::style::{CharStyle, ParagraphStyle, Ruler, TextStyle, LEVELS};
use crate::text::{Field, TextBody};
use crate::write::look;
use crate::write::xml::{emu, escape, utf16};

/// A paragraph break and a line break within a paragraph.
const PARAGRAPH: u16 = 0x000D;
const LINE: u16 = 0x000B;

/// A master unit, 1/576 inch, is an eighth of a point, in the hundredths
/// `spcPts` counts.
const HUNDREDTHS_PER_MASTER_UNIT: f64 = 12.5;

/// The identifiers given to fields; PowerPoint writes one a kind.
const NUMBER_ID: &str = "{8D2C4B1A-3F6E-4A90-B7D5-1C9E0F2A6B73}";
const DATE_ID: &str = "{5B7A2F0E-6C1D-4E57-9C0A-2F6B1A9D3E41}";

/// The `ST_TextFieldType` date formats by the binary format's ids (MS-PPT
/// section 2.9.50, the American table, its indexes counted from
/// `datetime1`).
const DATE_FORMATS: [u8; 13] = [1, 2, 9, 3, 6, 10, 11, 12, 13, 13, 13, 11, 12];

/// The date field type of a `DateTimeMCAtom` format.
fn date_type(format: u8) -> String {
    let n = DATE_FORMATS.get(usize::from(format)).copied().unwrap_or(1);
    format!("datetime{n}")
}

/// What a field shows and stands for.
pub(crate) struct Fields {
    pub slide_number: u32,
    pub footer: String,
    /// The header of a notes page; a slide shows none.
    pub header: String,
    /// The date the headers and footers name: a format, or written text.
    pub today: Option<u8>,
    pub date: String,
}

/// A link over some of the characters, as its element.
pub(crate) struct TextLinkElement {
    pub begin: u32,
    pub end: u32,
    pub hover: bool,
    pub element: String,
}

/// What a body of text is written with.
pub(crate) struct Writing<'a> {
    pub fonts: &'a [Font],
    /// What the text inherits where it is written.
    pub inherited: &'a TextStyle,
    /// Whether what is inherited must be written out, since the place the
    /// text lands does not inherit it.
    pub flatten: bool,
    pub fields: &'a Fields,
    pub links: &'a [TextLinkElement],
}

fn typeface(fonts: &[Font], index: u16) -> Option<String> {
    let font = fonts.get(usize::from(index))?;
    if font.name.is_empty() {
        return None;
    }
    Some(format!(
        "typeface=\"{}\" pitchFamily=\"{}\" charset=\"{}\"",
        escape(&font.name),
        i8::from_le_bytes([font.pitch_and_family]),
        i8::from_le_bytes([font.charset]),
    ))
}

/// The `BCP 47` tag of a Windows language id (MS-LCID), for the languages
/// PowerPoint's text is mostly written in.
fn language_tag(id: u16) -> Option<&'static str> {
    Some(match id {
        0x0401 => "ar-SA",
        0x0404 => "zh-TW",
        0x0405 => "cs-CZ",
        0x0406 => "da-DK",
        0x0407 => "de-DE",
        0x0807 => "de-CH",
        0x0C07 => "de-AT",
        0x0408 => "el-GR",
        0x0409 => "en-US",
        0x0809 => "en-GB",
        0x0C09 => "en-AU",
        0x1009 => "en-CA",
        0x4009 => "en-IN",
        0x040A | 0x0C0A => "es-ES",
        0x080A => "es-MX",
        0x040B => "fi-FI",
        0x040C => "fr-FR",
        0x0C0C => "fr-CA",
        0x040D => "he-IL",
        0x040E => "hu-HU",
        0x0410 => "it-IT",
        0x0411 => "ja-JP",
        0x0412 => "ko-KR",
        0x0413 => "nl-NL",
        0x0414 => "nb-NO",
        0x0415 => "pl-PL",
        0x0416 => "pt-BR",
        0x0816 => "pt-PT",
        0x0418 => "ro-RO",
        0x0419 => "ru-RU",
        0x041D => "sv-SE",
        0x041E => "th-TH",
        0x041F => "tr-TR",
        0x0422 => "uk-UA",
        0x042A => "vi-VN",
        0x0439 => "hi-IN",
        0x0449 => "ta-IN",
        0x0804 => "zh-CN",
        _ => return None,
    })
}

/// A run's properties as the element `name` (`rPr`, `defRPr` or
/// `endParaRPr`), with the elements of the `links` over it.
pub(crate) fn run_properties(
    style: &CharStyle,
    name: &str,
    language: Option<u16>,
    fonts: &[Font],
    links: &str,
) -> String {
    let mut attributes = String::new();
    if let Some(tag) = language.and_then(language_tag) {
        attributes += &format!(" lang=\"{tag}\"");
    }
    if let Some(size) = style.size {
        attributes += &format!(" sz=\"{}\"", i32::from(size) * 100);
    }
    let flag = |v: bool| if v { "1" } else { "0" };
    if let Some(bold) = style.bold {
        attributes += &format!(" b=\"{}\"", flag(bold));
    }
    if let Some(italic) = style.italic {
        attributes += &format!(" i=\"{}\"", flag(italic));
    }
    if let Some(underline) = style.underline {
        attributes += if underline {
            " u=\"sng\""
        } else {
            " u=\"none\""
        };
    }
    if let Some(position) = style.position {
        attributes += &format!(" baseline=\"{}\"", i32::from(position) * 1000);
    }
    let mut children = String::new();
    if let Some(colour) = style.colour {
        children += &look::solid(&look::text_colour(colour));
    }
    match style.shadow {
        Some(true) => {
            children += "<a:effectLst><a:outerShdw blurRad=\"38100\" dist=\"38100\" dir=\"2700000\" algn=\"tl\"><a:schemeClr val=\"bg2\"/></a:outerShdw></a:effectLst>";
        }
        Some(false) => children += "<a:effectLst/>",
        None => {}
    }
    for (element, index) in [
        ("latin", style.font),
        ("ea", style.east_asian_font),
        ("sym", style.symbol_font),
    ] {
        if let Some(face) = index.and_then(|i| typeface(fonts, i)) {
            children += &format!("<a:{element} {face}/>");
        }
    }
    children += links;
    if children.is_empty() {
        format!("<a:{name}{attributes}/>")
    } else {
        format!("<a:{name}{attributes}>{children}</a:{name}>")
    }
}

fn alignment(value: u16) -> &'static str {
    match value {
        1 => "ctr",
        2 => "r",
        3 => "just",
        4 => "dist",
        5 => "thaiDist",
        6 => "justLow",
        _ => "l",
    }
}

/// `spcPct` of a percentage, or `spcPts` of a distance in master units
/// negated (MS-PPT section 2.2.20).
fn spacing(value: i16) -> String {
    if value >= 0 {
        format!("<a:spcPct val=\"{}\"/>", i32::from(value) * 1000)
    } else {
        let points = (f64::from(value).abs() * HUNDREDTHS_PER_MASTER_UNIT).round();
        format!("<a:spcPts val=\"{points}\"/>")
    }
}

/// DrawingML's name of each `TextAutoNumberSchemeEnum` value, in order
/// (MS-PPT section 2.13.28).
const NUMBER_SCHEMES: [&str; 41] = [
    "alphaLcPeriod",
    "alphaUcPeriod",
    "arabicParenR",
    "arabicPeriod",
    "romanLcParenBoth",
    "romanLcParenR",
    "romanLcPeriod",
    "romanUcPeriod",
    "alphaLcParenBoth",
    "alphaLcParenR",
    "alphaUcParenBoth",
    "alphaUcParenR",
    "arabicParenBoth",
    "arabicPlain",
    "romanUcParenBoth",
    "romanUcParenR",
    "ea1ChsPlain",
    "ea1ChsPeriod",
    "circleNumDbPlain",
    "circleNumWdWhitePlain",
    "circleNumWdBlackPlain",
    "ea1ChtPlain",
    "ea1ChtPeriod",
    "arabic1Minus",
    "arabic2Minus",
    "hebrew2Minus",
    "ea1JpnKorPlain",
    "ea1JpnKorPeriod",
    "arabicDbPlain",
    "arabicDbPeriod",
    "thaiAlphaPeriod",
    "thaiAlphaParenR",
    "thaiAlphaParenBoth",
    "thaiNumPeriod",
    "thaiNumParenR",
    "thaiNumParenBoth",
    "hindiAlphaPeriod",
    "hindiNumPeriod",
    "ea1JpnChsDbPeriod",
    "hindiNumParenR",
    "hindiAlpha1Period",
];

const ARABIC_PERIOD: u16 = 3;

/// The bullet elements of a paragraph.
fn bullet(p: &ParagraphStyle, fonts: &[Font]) -> String {
    if p.bullet == Some(false) {
        return "<a:buNone/>".to_owned();
    }
    let mut out = String::new();
    match (p.bullet_has_colour, p.bullet_colour) {
        (Some(false), _) => out += "<a:buClrTx/>",
        (_, Some(c)) => out += &format!("<a:buClr>{}</a:buClr>", look::text_colour(c)),
        _ => {}
    }
    match (p.bullet_has_size, p.bullet_size) {
        (Some(false), _) => out += "<a:buSzTx/>",
        (_, Some(size)) if size > 0 => {
            out += &format!("<a:buSzPct val=\"{}\"/>", i32::from(size) * 1000);
        }
        (_, Some(size)) => {
            out += &format!("<a:buSzPts val=\"{}\"/>", -i32::from(size) * 100);
        }
        _ => {}
    }
    match (
        p.bullet_has_font,
        p.bullet_font.and_then(|i| typeface(fonts, i)),
    ) {
        (Some(false), _) => out += "<a:buFontTx/>",
        (_, Some(face)) => out += &format!("<a:buFont {face}/>"),
        _ => {}
    }
    if p.bullet == Some(true) && p.numbered == Some(true) {
        let (scheme, start) = p.scheme.unwrap_or((ARABIC_PERIOD, 1));
        let kind = NUMBER_SCHEMES
            .get(usize::from(scheme))
            .unwrap_or(&NUMBER_SCHEMES[usize::from(ARABIC_PERIOD)]);
        let from = if start > 1 {
            format!(" startAt=\"{start}\"")
        } else {
            String::new()
        };
        out += &format!("<a:buAutoNum type=\"{kind}\"{from}/>");
    } else if p.bullet == Some(true) {
        let mark = utf16(&[p.bullet_char.unwrap_or(0x2022)]);
        out += &format!("<a:buChar char=\"{}\"/>", escape(&mark));
    }
    out
}

/// The attributes and children of a paragraph's properties: what `direct`
/// says, with places measured against `effective`.
pub(crate) fn paragraph_parts(
    direct: &ParagraphStyle,
    effective: &ParagraphStyle,
    fonts: &[Font],
) -> (String, String) {
    let mut attributes = String::new();
    let margin = effective.left_margin.unwrap_or(0);
    if direct.left_margin.is_some() {
        attributes += &format!(" marL=\"{}\"", emu(margin.max(0).into()));
    }
    // The binary format places the first line from the box's edge, DrawingML
    // from the margin.
    if direct.left_margin.is_some() || direct.indent.is_some() {
        if let Some(indent) = effective.indent {
            attributes += &format!(" indent=\"{}\"", emu(i32::from(indent) - i32::from(margin)));
        }
    }
    if let Some(align) = direct.align {
        attributes += &format!(" algn=\"{}\"", alignment(align));
    }
    if let Some(tab) = direct.tab_size {
        attributes += &format!(" defTabSz=\"{}\"", emu(tab.into()));
    }
    let flag = |v: bool| if v { "1" } else { "0" };
    if let Some(rtl) = direct.rtl {
        attributes += &format!(" rtl=\"{}\"", flag(rtl));
    }
    if let Some(breaks) = direct.east_asian_break {
        attributes += &format!(" eaLnBrk=\"{}\"", flag(breaks));
    }
    if let Some(align) = direct.font_align {
        let name = match align {
            1 => "t",
            2 => "ctr",
            3 => "b",
            _ => "base",
        };
        attributes += &format!(" fontAlgn=\"{name}\"");
    }
    if let Some(breaks) = direct.latin_break {
        attributes += &format!(" latinLnBrk=\"{}\"", flag(breaks));
    }
    if let Some(hanging) = direct.hanging_punctuation {
        attributes += &format!(" hangingPunct=\"{}\"", flag(hanging));
    }
    let mut children = String::new();
    for (element, value) in [
        ("lnSpc", direct.line_spacing),
        ("spcBef", direct.space_before),
        ("spcAft", direct.space_after),
    ] {
        if let Some(value) = value {
            children += &format!("<a:{element}>{}</a:{element}>", spacing(value));
        }
    }
    let bullets = direct.bullet.is_some()
        || direct.bullet_char.is_some()
        || direct.bullet_font.is_some()
        || direct.bullet_colour.is_some()
        || direct.bullet_size.is_some()
        || direct.numbered.is_some();
    if bullets {
        // A bullet turned on, or told to count or not, takes its mark, its
        // numbering and its face from what it inherits.
        let turned_on = direct.bullet == Some(true)
            || (direct.numbered.is_some() && effective.bullet == Some(true));
        let shown = if turned_on {
            direct.over(effective)
        } else {
            direct.clone()
        };
        children += &bullet(&shown, fonts);
    }
    if let Some(tabs) = &direct.tabs {
        let list: String = tabs
            .iter()
            .map(|&(position, kind)| {
                let align = match kind {
                    1 => "ctr",
                    2 => "r",
                    3 => "dec",
                    _ => "l",
                };
                format!("<a:tab pos=\"{}\" algn=\"{align}\"/>", emu(position.into()))
            })
            .collect();
        children += &format!("<a:tabLst>{list}</a:tabLst>");
    }
    (attributes, children)
}

/// The levels of a list style, each written whole.
pub(crate) fn list_levels(style: &TextStyle, fonts: &[Font]) -> String {
    (1..=LEVELS)
        .zip(style)
        .map(|(n, level)| {
            // A level says its bullet outright, so that a list without one
            // is not given the master's.
            let mut said = level.paragraph.clone();
            said.bullet = Some(said.bullet == Some(true));
            let (attributes, children) = paragraph_parts(&said, &level.paragraph, fonts);
            let run = run_properties(&level.character, "defRPr", None, fonts, "");
            format!("<a:lvl{n}pPr{attributes}>{children}{run}</a:lvl{n}pPr>")
        })
        .collect()
}

/// A ruler's places for a level, as paragraph formatting.
fn ruled(ruler: &Ruler, level: usize) -> ParagraphStyle {
    ParagraphStyle {
        left_margin: ruler.left_margin.get(level).copied().flatten(),
        indent: ruler.indent.get(level).copied().flatten(),
        tab_size: ruler.tab_size,
        tabs: ruler.tabs.clone(),
        ..ParagraphStyle::default()
    }
}

/// Runs of `(count, value)` turned into the value at each character.
fn spread<T: Clone>(runs: &[(u32, T)], length: usize, default: T) -> Vec<T> {
    let mut out = Vec::with_capacity(length);
    for (count, value) in runs {
        let count = usize::try_from(*count).unwrap_or(usize::MAX);
        let room = length - out.len();
        out.extend(std::iter::repeat_n(value.clone(), count.min(room)));
    }
    out.resize(length, default);
    out
}

/// The paragraphs of a text body.
pub(crate) fn paragraphs(body: &TextBody, writing: &Writing) -> String {
    // The runs cover the closing break too.
    let length = body.chars.len() + 1;
    let characters = spread(&body.characters, length, CharStyle::default());
    let languages = spread(&body.languages, length, None);
    let levels: Vec<(u32, (u16, ParagraphStyle))> = body
        .paragraphs
        .iter()
        .map(|r| (r.count, (r.level, r.style.clone())))
        .collect();
    let paragraph_styles = spread(&levels, length, (0, ParagraphStyle::default()));
    let numbering = spread(&body.numbering, length, ParagraphStyle::default());
    let spacing = |at: usize| {
        let kept = body.copy.as_ref().and_then(|c| c.spacing.get(at));
        kept.copied().unwrap_or(0)
    };
    let mut out = String::new();
    let mut start = 0;
    let mut number = 0;
    while start < length {
        let end = body.chars[start.min(body.chars.len())..]
            .iter()
            .position(|&c| c == PARAGRAPH)
            .map_or(body.chars.len(), |n| start + n);
        let (level, direct) = &paragraph_styles[start];
        let level = usize::from(*level).min(LEVELS - 1);
        let direct = match &body.ruler {
            Some(ruler) => direct.over(&ruled(ruler, level)),
            None => direct.clone(),
        };
        let direct = numbering[start].over(&direct);
        let inherited = &writing.inherited[level];
        let effective = direct.over(&inherited.paragraph);
        let written = if writing.flatten { &effective } else { &direct };
        let (mut attributes, children) = paragraph_parts(written, &effective, writing.fonts);
        // The copy's places stand over the records'.
        if let Some(&(margin, indent)) = body.copy.as_ref().and_then(|c| c.places.get(number)) {
            for (name, value) in [("marL", margin), ("indent", indent)] {
                if let Some(value) = value {
                    attributes = with_attribute(&attributes, name, value);
                }
            }
        }
        number += 1;
        let level_attribute = if level > 0 {
            format!(" lvl=\"{level}\"")
        } else {
            String::new()
        };
        out += &format!("<a:p><a:pPr{level_attribute}{attributes}>{children}</a:pPr>");
        let style_at = |at: usize| {
            if writing.flatten {
                characters[at].over(&inherited.character)
            } else {
                characters[at].clone()
            }
        };
        // The first field of each place.
        let fields: std::collections::HashMap<usize, Field> = body
            .fields
            .iter()
            .rev()
            .filter_map(|(p, f)| Some((usize::try_from(*p).ok()?, *f)))
            .collect();
        let field_at = |at: usize| fields.get(&at).copied();
        // The elements of the links over a character, a click's first.
        let links_at = |at: usize| {
            let mut over: Vec<&TextLinkElement> = writing
                .links
                .iter()
                .filter(|l| {
                    usize::try_from(l.begin).is_ok_and(|b| b <= at)
                        && usize::try_from(l.end).is_ok_and(|e| at < e)
                })
                .collect();
            over.sort_by_key(|l| l.hover);
            over.iter().map(|l| l.element.as_str()).collect::<String>()
        };
        let mut at = start;
        while at < end {
            let links = links_at(at);
            let run = |name: &str| {
                let properties =
                    run_properties(&style_at(at), name, languages[at], writing.fonts, &links);
                match spacing(at) {
                    0 => properties,
                    kept => properties.replacen(
                        &format!("<a:{name}"),
                        &format!("<a:{name} spc=\"{kept}\""),
                        1,
                    ),
                }
            };
            if let Some(field) = field_at(at) {
                out += &field_element(field, &run("rPr"), writing);
                at += 1;
                continue;
            }
            if body.chars[at] == LINE {
                out += &format!("<a:br>{}</a:br>", run("rPr"));
                at += 1;
                continue;
            }
            let mut next = at + 1;
            while next < end
                && body.chars[next] != LINE
                && field_at(next).is_none()
                && characters[next] == characters[at]
                && spacing(next) == spacing(at)
                && languages[next] == languages[at]
                && links_at(next) == links
            {
                next += 1;
            }
            out += &format!(
                "<a:r>{}<a:t>{}</a:t></a:r>",
                run("rPr"),
                escape(&utf16(&body.chars[at..next]))
            );
            at = next;
        }
        out += &run_properties(
            &style_at(end),
            "endParaRPr",
            languages[end],
            writing.fonts,
            "",
        );
        out += "</a:p>";
        start = end + 1;
    }
    out
}

/// `attributes` with `name` set to `value`, in place of what they said of it.
fn with_attribute(attributes: &str, name: &str, value: i64) -> String {
    let start = format!(" {name}=\"");
    let mut out = attributes.to_owned();
    if let Some(at) = out.find(&start) {
        let from = at + start.len();
        if let Some(end) = out[from..].find('"') {
            out.replace_range(at..=from + end, "");
        }
    }
    out + &format!("{start}{value}\"")
}

/// A field as its element, with the run properties `properties`.
fn field_element(field: Field, properties: &str, w: &Writing) -> String {
    let element = |id: &str, kind: &str, shown: &str| {
        format!(
            "<a:fld id=\"{id}\" type=\"{kind}\">{properties}<a:t>{}</a:t></a:fld>",
            escape(shown)
        )
    };
    let run = |text: &str| format!("<a:r>{properties}<a:t>{}</a:t></a:r>", escape(text));
    match field {
        Field::SlideNumber => element(NUMBER_ID, "slidenum", &w.fields.slide_number.to_string()),
        Field::DateTime(format) => element(DATE_ID, &date_type(format), ""),
        Field::GenericDate => match w.fields.today {
            Some(format) => element(DATE_ID, &date_type(format), ""),
            None => run(&w.fields.date),
        },
        Field::Footer => run(&w.fields.footer),
        // A header is shown on notes and handouts only.
        Field::Header if w.fields.header.is_empty() => String::new(),
        Field::Header => run(&w.fields.header),
    }
}
