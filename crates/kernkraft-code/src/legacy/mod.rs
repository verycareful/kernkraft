// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Colours for the languages that neither tree-sitter nor bat's syntax set covers, ported to
//! Rust from CodeMirror's legacy modes (`@codemirror/legacy-modes`, MIT, Marijn Haverbeke
//! and others), the same tokenisers Kern Desktop used before. Each mode reads one line at a
//! time through a [`Stream`] and keeps its state between lines; its style names are mapped
//! to [`Class`].

use fancy_regex::{Captures, Regex};

use crate::highlight::{push_piece, Class, Piece};
use crate::lines::{LineColours, LineReader, Lines};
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
pub(crate) trait Mode: Send {
    type State: Clone + Send;
    fn start(&self) -> Self::State;
    /// Reads one token from `stream` and returns its style, or none for plain text.
    fn token(&self, stream: &mut Stream, state: &mut Self::State) -> Option<&'static str>;
    fn blank_line(&self, _state: &mut Self::State) {}
}

/// A mode kept in a static.
impl<M: Mode + Sync> Mode for &'static M {
    type State = M::State;

    fn start(&self) -> M::State {
        (**self).start()
    }

    fn token(&self, stream: &mut Stream, state: &mut M::State) -> Option<&'static str> {
        (**self).token(stream, state)
    }

    fn blank_line(&self, state: &mut M::State) {
        (**self).blank_line(state);
    }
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

/// Reads lines with a mode.
struct Reader<M: Mode>(M);

impl<M: Mode> LineReader for Reader<M> {
    type State = M::State;

    fn start(&self) -> M::State {
        self.0.start()
    }

    fn read(&mut self, state: &mut M::State, raw: &str, out: &mut Vec<Piece>) -> bool {
        let line = raw.trim_end_matches('\n').trim_end_matches('\r');
        if line.len() > LONG_LINE {
            return true;
        }
        if line.is_empty() {
            self.0.blank_line(state);
            return true;
        }
        let mut stream = Stream::new(line);
        while !stream.eol() {
            stream.start = stream.pos;
            let style = self.0.token(&mut stream, state);
            // A mode that reads nothing would never finish; CodeMirror stops it the same way.
            if stream.pos <= stream.start {
                stream.pos = stream.start;
                stream.next();
                continue;
            }
            if let Some(class) = style.and_then(class_of) {
                push_piece(out, stream.start, stream.pos, class);
            }
        }
        true
    }
}

/// The colours of a text read with `mode`.
fn lines<M: Mode + 'static>(mode: M) -> Box<dyn LineColours> {
    Box::new(Lines::new(Reader(mode)))
}

/// The colours of a text in language id `id`, or none when no ported mode colours it.
pub(crate) fn colours(id: &str) -> Option<Box<dyn LineColours>> {
    Some(match id {
        "brainfuck" => lines(brainfuck::Brainfuck),
        "pgp" => lines(asciiarmor::AsciiArmor),
        "rpm-changes" => lines(rpm::Changes),
        "rpm-spec" => lines(rpm::Spec),
        "solr" => lines(solr::Solr),
        "spreadsheet" => lines(spreadsheet::Spreadsheet),
        "z80" => lines(z80::Z80),
        "apl" => lines(apl::Apl),
        "cypher" => lines(cypher::Cypher),
        "dtd" => lines(dtd::Dtd),
        "ebnf" => lines(ebnf::Ebnf),
        "eiffel" => lines(eiffel::Eiffel),
        "gherkin" => lines(gherkin::Gherkin),
        "mumps" => lines(mumps::Mumps),
        "ntriples" => lines(ntriples::NTriples),
        "pig" => lines(pig::Pig),
        "q" => lines(q::Q),
        "turtle" => lines(turtle::Turtle),
        "mscgen" => lines(mscgen::mscgen()),
        "msgenny" => lines(mscgen::msgenny()),
        "xu" => lines(mscgen::xu()),
        "smalltalk" => lines(smalltalk::Smalltalk),
        "fcl" => lines(fcl::Fcl),
        "mathematica" => lines(mathematica::Mathematica),
        "forth" => lines(forth::Forth),
        "yacas" => lines(yacas::Yacas),
        "sieve" => lines(sieve::Sieve),
        "factor" => lines(&factor::FACTOR),
        "webassembly" => lines(&wast::WAST),
        "asterisk" => lines(asterisk::Asterisk),
        "sparql" => lines(sparql::Sparql),
        "asn-1" => lines(asn1::Asn1),
        "modelica" => lines(modelica::Modelica),
        "mirc" => lines(mirc::Mirc),
        "ttcn-cfg" => lines(ttcn_cfg::TtcnCfg),
        "ecl" => lines(ecl::Ecl),
        "web-idl" => lines(webidl::WebIdl),
        "velocity" => lines(velocity::Velocity),
        "oz" => lines(oz::Oz),
        "vb-net" => lines(vb::VbNet),
        "vbscript" => lines(vb::VbScript),
        "dylan" => lines(dylan::Dylan),
        "gas" => lines(gas::Gas),
        "idl" => lines(idl::Idl),
        "sas" => lines(sas::Sas),
        "powershell" => lines(powershell::PowerShell),
        "ttcn" => lines(ttcn::Ttcn),
        "xquery" => lines(xquery::XQuery),
        "esper" => lines(esper::Esper),
        "squirrel" => lines(squirrel::Squirrel),
        "haxe" => lines(haxe::Haxe),
        "hxml" => lines(haxe::Hxml),
        "tiddlywiki" => lines(tiddlywiki::TiddlyWiki),
        "tiki-wiki" => lines(tiki::Tiki),
        "pug" => lines(pug::Pug),
        "liquid" => lines(liquid::Liquid),
        "scala" => lines(scala::Scala),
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
            let Some(mut colours) = colours(id) else {
                panic!("{id} has no mode");
            };
            colours.pieces("x = 1 # 'y' \"z\" [a] (b)\n\n\tend\n", 0, 100);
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
