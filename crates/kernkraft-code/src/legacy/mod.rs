// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Colours for the languages that neither tree-sitter nor bat's syntax set covers, ported to
//! Rust from CodeMirror's legacy modes (`@codemirror/legacy-modes`, MIT, Marijn Haverbeke
//! and others), the same tokenisers Kern Desktop used before. Each mode reads one line at a
//! time through a [`Stream`] and keeps its state between lines; its style names are mapped
//! to [`Class`].

use fancy_regex::{Captures, Regex};

use crate::highlight::Class;
use crate::sublime::LONG_LINE;

mod apl;
mod asciiarmor;
mod asn1;
mod asterisk;
mod brainfuck;
mod cypher;
mod dtd;
mod dylan;
mod ebnf;
mod ecl;
mod eiffel;
mod esper;
mod factor;
mod fcl;
mod forth;
mod gas;
mod gherkin;
mod haxe;
mod idl;
mod js_lite;
mod liquid;
mod mathematica;
mod mirc;
mod modelica;
mod mscgen;
mod mumps;
mod ntriples;
mod oz;
mod pig;
mod powershell;
mod pug;
mod q;
mod rpm;
mod sas;
mod scala;
mod sieve;
mod simple;
mod smalltalk;
mod solr;
mod sparql;
mod spreadsheet;
mod squirrel;
mod tiddlywiki;
mod tiki;
mod ttcn;
mod ttcn_cfg;
mod turtle;
mod vb;
mod velocity;
mod wast;
mod webidl;
mod xquery;
mod yacas;
mod z80;

/// A regular expression written as in the JavaScript mode, compiled once. `stream` puts it
/// at the reading position (as CodeMirror's `stream.match` does); `plain` leaves it as is,
/// for `test` on a word. A pattern that does not compile matches nothing.
macro_rules! re {
    (stream $p:expr) => {{
        static R: ::std::sync::OnceLock<Option<::fancy_regex::Regex>> =
            ::std::sync::OnceLock::new();
        R.get_or_init(|| ::fancy_regex::Regex::new(&format!("^(?:{})", $p)).ok())
            .as_ref()
    }};
    (plain $p:expr) => {{
        static R: ::std::sync::OnceLock<Option<::fancy_regex::Regex>> =
            ::std::sync::OnceLock::new();
        R.get_or_init(|| ::fancy_regex::Regex::new(&$p).ok())
            .as_ref()
    }};
}
pub(crate) use re;

/// Whether `re` matches somewhere in `text`, as JavaScript's `RegExp.test`.
pub(crate) fn test(re: Option<&Regex>, text: &str) -> bool {
    re.is_some_and(|re| re.is_match(text).unwrap_or(false))
}

/// The table's language ids that a ported mode colours.
pub const LEGACY_LANGUAGES: &[&str] = &[
    "apl",
    "asn-1",
    "asterisk",
    "brainfuck",
    "cypher",
    "dtd",
    "dylan",
    "ebnf",
    "ecl",
    "eiffel",
    "esper",
    "factor",
    "fcl",
    "forth",
    "gas",
    "gherkin",
    "haxe",
    "hxml",
    "idl",
    "liquid",
    "mathematica",
    "mirc",
    "modelica",
    "mscgen",
    "msgenny",
    "mumps",
    "ntriples",
    "oz",
    "pgp",
    "pig",
    "powershell",
    "pug",
    "q",
    "rpm-changes",
    "rpm-spec",
    "sas",
    "scala",
    "sieve",
    "smalltalk",
    "solr",
    "sparql",
    "spreadsheet",
    "squirrel",
    "tiddlywiki",
    "tiki-wiki",
    "ttcn",
    "ttcn-cfg",
    "turtle",
    "vb-net",
    "vbscript",
    "velocity",
    "web-idl",
    "webassembly",
    "xquery",
    "xu",
    "yacas",
    "z80",
];

/// One line of text being read, as CodeMirror's `StringStream`. Positions are bytes.
pub(crate) struct Stream<'a> {
    pub(crate) string: &'a str,
    pub(crate) pos: usize,
    pub(crate) start: usize,
}

impl<'a> Stream<'a> {
    fn new(string: &'a str) -> Self {
        Self {
            string,
            pos: 0,
            start: 0,
        }
    }

    /// At the start of the line.
    pub(crate) fn sol(&self) -> bool {
        self.pos == 0
    }

    /// At the end of the line.
    pub(crate) fn eol(&self) -> bool {
        self.pos >= self.string.len()
    }

    /// The text from the reading position on.
    pub(crate) fn rest(&self) -> &'a str {
        &self.string[self.pos..]
    }

    pub(crate) fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    pub(crate) fn next(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.pos += c.len_utf8();
        Some(c)
    }

    /// Takes the next character if `f` accepts it.
    pub(crate) fn eat(&mut self, f: impl Fn(char) -> bool) -> Option<char> {
        let c = self.peek()?;
        if f(c) {
            self.pos += c.len_utf8();
            Some(c)
        } else {
            None
        }
    }

    /// Takes the next character if it is `want`.
    pub(crate) fn eat_char(&mut self, want: char) -> bool {
        self.eat(|c| c == want).is_some()
    }

    /// Takes characters while `f` accepts them; whether any were taken.
    pub(crate) fn eat_while(&mut self, f: impl Fn(char) -> bool) -> bool {
        let from = self.pos;
        while self.eat(&f).is_some() {}
        self.pos > from
    }

    /// Takes white space; whether any was taken.
    pub(crate) fn eat_space(&mut self) -> bool {
        self.eat_while(is_space)
    }

    pub(crate) fn skip_to_end(&mut self) {
        self.pos = self.string.len();
    }

    /// Moves to the next `ch` on the line, if there is one.
    pub(crate) fn skip_to(&mut self, ch: char) -> bool {
        match self.rest().find(ch) {
            Some(at) => {
                self.pos += at;
                true
            }
            None => false,
        }
    }

    /// Steps back `n` characters.
    pub(crate) fn backup(&mut self, n: usize) {
        for _ in 0..n {
            match self.string[..self.pos].chars().next_back() {
                Some(c) => self.pos -= c.len_utf8(),
                None => break,
            }
        }
    }

    /// Matches literal text at the reading position, taking it if `consume`.
    pub(crate) fn match_str(&mut self, want: &str, consume: bool, case_insensitive: bool) -> bool {
        let rest = self.rest();
        let Some(head) = rest.get(..want.len()) else {
            return false;
        };
        let fits = if case_insensitive {
            head.eq_ignore_ascii_case(want) || head.to_lowercase() == want.to_lowercase()
        } else {
            head == want
        };
        if fits && consume {
            self.pos += want.len();
        }
        fits
    }

    /// Matches a pattern made with `re!(stream …)` at the reading position, taking it.
    pub(crate) fn match_re(&mut self, re: Option<&Regex>) -> Option<Captures<'a>> {
        self.match_re_with(re, true)
    }

    /// Group 1 of the pattern at the reading position, taking nothing.
    pub(crate) fn match_re_peek(&mut self, re: Option<&Regex>) -> Option<String> {
        let caps = self.match_re_with(re, false)?;
        caps.get(1).map(|g| g.as_str().to_string())
    }

    /// Whether the pattern matches at the reading position, taking nothing.
    pub(crate) fn looking_at(&mut self, re: Option<&Regex>) -> bool {
        self.match_re_with(re, false).is_some()
    }

    fn match_re_with(&mut self, re: Option<&Regex>, consume: bool) -> Option<Captures<'a>> {
        let rest: &'a str = &self.string[self.pos..];
        let caps = re?.captures(rest).ok()??;
        let whole = caps.get(0)?;
        if whole.start() != 0 {
            return None;
        }
        if consume {
            self.pos += whole.end();
        }
        Some(caps)
    }

    /// The text of the token read so far.
    pub(crate) fn current(&self) -> &'a str {
        &self.string[self.start..self.pos]
    }

    /// The column where the token starts, with tabs of 4.
    pub(crate) fn column(&self) -> usize {
        count_column(&self.string[..self.start])
    }

    /// The width of the line's leading white space, with tabs of 4.
    pub(crate) fn indentation(&self) -> usize {
        let end = self
            .string
            .find(|c: char| c != ' ' && c != '\t')
            .unwrap_or(self.string.len());
        count_column(&self.string[..end])
    }
}

fn count_column(text: &str) -> usize {
    text.chars().fold(0, |col, c| {
        if c == '\t' {
            col + 4 - col % 4
        } else {
            col + 1
        }
    })
}

/// White space as JavaScript's `\s`.
pub(crate) fn is_space(c: char) -> bool {
    c.is_whitespace() || c == '\u{feff}'
}

/// A word character as JavaScript's `\w`.
pub(crate) fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// A CodeMirror mode: its state at the top of a file, a token reader and what a blank line
/// does to the state.
pub(crate) trait Mode {
    type State;
    fn start(&self) -> Self::State;
    /// Reads one token from `stream` and returns its style, or none for plain text.
    fn token(&self, stream: &mut Stream, state: &mut Self::State) -> Option<&'static str>;
    fn blank_line(&self, _state: &mut Self::State) {}
}

/// The class of a CodeMirror style name; for a name of several words, the first known one.
fn class_of(style: &str) -> Option<Class> {
    style.split(' ').find_map(|word| {
        let base = word.split('.').next().unwrap_or(word);
        Some(match word {
            "string.special" => Class::String,
            "variableName.standard" => Class::Function,
            w if w.starts_with("variableName.function") => Class::Function,
            "variableName.special" | "variableName.local" | "variableName.constant" => {
                Class::Variable
            }
            _ => match base {
                "comment" => Class::Comment,
                "string" | "string-2" | "quote" | "character" => Class::String,
                "keyword" | "controlKeyword" | "modifier" | "operatorKeyword" => Class::Keyword,
                "operator" => Class::Operator,
                "number" | "unit" | "temporal" => Class::Number,
                "atom" | "self" | "bool" | "null" => Class::Constant,
                "variable" | "variable-2" | "variableName" | "word" => Class::Variable,
                "variable-3" | "type" | "typeName" | "className" => Class::Type,
                "def" | "builtin" | "function" => Class::Function,
                "meta" | "qualifier" | "macroName" | "processingInstruction" | "annotation" => {
                    Class::Attribute
                }
                "attribute" | "attributeName" => Class::Attribute,
                "property" | "propertyName" | "prop" | "maybeprop" => Class::Property,
                "tag" | "tagName" | "block" => Class::Tag,
                "bracket" | "punctuation" | "angleBracket" | "parens" | "hr" => Class::Punctuation,
                "error" | "invalid" | "deleted" => Class::Invalid,
                "header" | "heading" => Class::Heading,
                "link" | "url" => Class::Link,
                "strong" => Class::Strong,
                "em" | "emphasis" => Class::Emphasis,
                "escape" => Class::Escape,
                "regexp" => Class::Regex,
                _ => return None,
            },
        })
    })
}

/// Runs `mode` over `text` up to byte `to`; spans as byte ranges with their class.
fn run<M: Mode>(mode: &M, text: &str, to: usize) -> Vec<(usize, usize, Class)> {
    let mut state = mode.start();
    let mut out: Vec<(usize, usize, Class)> = Vec::new();
    let mut line_start = 0;
    for raw in crate::sublime::lines(text) {
        if line_start >= to {
            break;
        }
        let here = line_start;
        line_start += raw.len();
        let line = raw.trim_end_matches('\n').trim_end_matches('\r');
        if line.len() > LONG_LINE {
            continue;
        }
        if line.is_empty() {
            mode.blank_line(&mut state);
            continue;
        }
        let mut stream = Stream::new(line);
        while !stream.eol() {
            stream.start = stream.pos;
            let style = mode.token(&mut stream, &mut state);
            // A mode that reads nothing would never finish; CodeMirror stops it the same way.
            if stream.pos <= stream.start {
                stream.pos = stream.start;
                stream.next();
                continue;
            }
            if let Some(class) = style.and_then(class_of) {
                emit(&mut out, here + stream.start, here + stream.pos, class);
            }
        }
    }
    out
}

fn emit(out: &mut Vec<(usize, usize, Class)>, start: usize, end: usize, class: Class) {
    if let Some(last) = out.last_mut() {
        if last.1 == start && last.2 == class {
            last.1 = end;
            return;
        }
    }
    out.push((start, end, class));
}

/// Spans for language id `id` up to byte `to`, or none when no ported mode colours it.
pub(crate) fn spans(id: &str, text: &str, to: usize) -> Option<Vec<(usize, usize, Class)>> {
    Some(match id {
        "brainfuck" => run(&brainfuck::Brainfuck, text, to),
        "pgp" => run(&asciiarmor::AsciiArmor, text, to),
        "rpm-changes" => run(&rpm::Changes, text, to),
        "rpm-spec" => run(&rpm::Spec, text, to),
        "solr" => run(&solr::Solr, text, to),
        "spreadsheet" => run(&spreadsheet::Spreadsheet, text, to),
        "z80" => run(&z80::Z80, text, to),
        "apl" => run(&apl::Apl, text, to),
        "cypher" => run(&cypher::Cypher, text, to),
        "dtd" => run(&dtd::Dtd, text, to),
        "ebnf" => run(&ebnf::Ebnf, text, to),
        "eiffel" => run(&eiffel::Eiffel, text, to),
        "gherkin" => run(&gherkin::Gherkin, text, to),
        "mumps" => run(&mumps::Mumps, text, to),
        "ntriples" => run(&ntriples::NTriples, text, to),
        "pig" => run(&pig::Pig, text, to),
        "q" => run(&q::Q, text, to),
        "turtle" => run(&turtle::Turtle, text, to),
        "mscgen" => run(&mscgen::mscgen(), text, to),
        "msgenny" => run(&mscgen::msgenny(), text, to),
        "xu" => run(&mscgen::xu(), text, to),
        "smalltalk" => run(&smalltalk::Smalltalk, text, to),
        "fcl" => run(&fcl::Fcl, text, to),
        "mathematica" => run(&mathematica::Mathematica, text, to),
        "forth" => run(&forth::Forth, text, to),
        "yacas" => run(&yacas::Yacas, text, to),
        "sieve" => run(&sieve::Sieve, text, to),
        "factor" => run(&factor::FACTOR, text, to),
        "webassembly" => run(&wast::WAST, text, to),
        "asterisk" => run(&asterisk::Asterisk, text, to),
        "sparql" => run(&sparql::Sparql, text, to),
        "asn-1" => run(&asn1::Asn1, text, to),
        "modelica" => run(&modelica::Modelica, text, to),
        "mirc" => run(&mirc::Mirc, text, to),
        "ttcn-cfg" => run(&ttcn_cfg::TtcnCfg, text, to),
        "ecl" => run(&ecl::Ecl, text, to),
        "web-idl" => run(&webidl::WebIdl, text, to),
        "velocity" => run(&velocity::Velocity, text, to),
        "oz" => run(&oz::Oz, text, to),
        "vb-net" => run(&vb::VbNet, text, to),
        "vbscript" => run(&vb::VbScript, text, to),
        "dylan" => run(&dylan::Dylan, text, to),
        "gas" => run(&gas::Gas, text, to),
        "idl" => run(&idl::Idl, text, to),
        "sas" => run(&sas::Sas, text, to),
        "powershell" => run(&powershell::PowerShell, text, to),
        "ttcn" => run(&ttcn::Ttcn, text, to),
        "xquery" => run(&xquery::XQuery, text, to),
        "esper" => run(&esper::Esper, text, to),
        "squirrel" => run(&squirrel::Squirrel, text, to),
        "haxe" => run(&haxe::Haxe, text, to),
        "hxml" => run(&haxe::Hxml, text, to),
        "tiddlywiki" => run(&tiddlywiki::TiddlyWiki, text, to),
        "tiki-wiki" => run(&tiki::Tiki, text, to),
        "pug" => run(&pug::Pug, text, to),
        "liquid" => run(&liquid::Liquid, text, to),
        "scala" => run(&scala::Scala, text, to),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stream_reads_like_codemirror() {
        let mut s = Stream::new("  ab12 'x'");
        assert!(s.sol());
        assert!(s.eat_space());
        s.start = s.pos;
        assert!(s.eat_while(|c| c.is_ascii_alphabetic()));
        assert_eq!(s.current(), "ab");
        assert_eq!(s.column(), 2);
        assert!(s.match_re(re!(stream r"\d+")).is_some());
        assert!(!s.looking_at(re!(stream r"\d")));
        s.backup(1);
        assert_eq!(s.peek(), Some('2'));
        assert!(s.match_str("2 '", true, false));
        assert!(s.skip_to('\''));
        assert_eq!(s.rest(), "'");
        assert_eq!(s.indentation(), 2);
    }

    #[test]
    fn every_language_is_in_the_table_and_runs() {
        for id in LEGACY_LANGUAGES {
            assert!(crate::language_by_id(id).is_some(), "{id}");
            assert!(
                spans(id, "x = 1 # 'y' \"z\" [a] (b)\n\n\tend\n", 100).is_some(),
                "{id}"
            );
        }
    }

    #[test]
    fn styles_map_to_classes() {
        assert_eq!(class_of("variable-2"), Some(Class::Variable));
        assert_eq!(class_of("string.special"), Some(Class::String));
        assert_eq!(class_of("strong header"), Some(Class::Strong));
        assert_eq!(class_of("nonsense"), None);
    }
}
