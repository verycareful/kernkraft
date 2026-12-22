// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Colours from the ports of CodeMirror's legacy modes: a sample per language, with the
//! classes Kern Desktop showed for the same text.

mod common;

use common::highlight;
use kernkraft_code::{Class, LEGACY_LANGUAGES};

fn classes(language: &str, source: &str) -> Vec<(String, Class)> {
    let units: Vec<u16> = source.encode_utf16().collect();
    highlight(language, source, 0, units.len())
        .into_iter()
        .map(|s| (String::from_utf16_lossy(&units[s.start..s.end]), s.class))
        .collect()
}

#[track_caller]
fn expect(language: &str, source: &str, want: &[(&str, Class)]) {
    let found = classes(language, source);
    for (text, class) in want {
        assert!(
            found.iter().any(|(t, c)| c == class && t == text),
            "{language}: {text:?} as {class:?} in {found:?}"
        );
    }
}

#[test]
fn brainfuck() {
    expect(
        "brainfuck",
        "+[->.<] add one\n",
        &[
            ("+", Class::Keyword),
            ("[", Class::Punctuation),
            (">", Class::Constant),
            ("add", Class::Comment),
        ],
    );
}

#[test]
fn pgp() {
    let source = "-----BEGIN PGP MESSAGE-----\nVersion: 1\n\nhQEMA+x=\n-----END PGP MESSAGE-----\n";
    expect(
        "pgp",
        source,
        &[
            ("-----BEGIN PGP MESSAGE-----", Class::Tag),
            ("Version:", Class::Constant),
            (" 1", Class::String),
            ("-----END PGP MESSAGE-----", Class::Tag),
        ],
    );
    expect(
        "pgp",
        "-----BEGIN A-----\n\nab\n-----END B-----\n",
        &[("-----END B-----", Class::Invalid)],
    );
}

#[test]
fn rpm() {
    expect(
        "rpm-spec",
        "# note\nName: kern\n%build\nmake %{?_smp_mflags} $RPM_BUILD_ROOT\n",
        &[
            ("# note", Class::Comment),
            ("Name:", Class::Heading),
            ("%build", Class::Constant),
            ("%{?_smp_mflags}", Class::Function),
            ("$RPM_BUILD_ROOT", Class::Function),
        ],
    );
    expect(
        "rpm-changes",
        "-------------------\nMon Jan  1 10:00:00 UTC 2026 - me@example.com\n",
        &[
            ("-------------------", Class::Tag),
            ("me@example.com", Class::String),
        ],
    );
}

#[test]
fn solr() {
    expect(
        "solr",
        "title:\"kern app\" AND year:2026\n",
        &[
            ("title", Class::Property),
            ("\"kern app\"", Class::String),
            ("AND", Class::Operator),
            ("2026", Class::Number),
        ],
    );
}

#[test]
fn spreadsheet() {
    expect(
        "spreadsheet",
        "=SUM(A1, \"x\")\n",
        &[
            ("SUM", Class::Keyword),
            ("\"x\"", Class::String),
            ("(", Class::Punctuation),
        ],
    );
}

#[test]
fn z80() {
    expect(
        "z80",
        "start:\n  ld a, 0ffh ; load\n  jp nz, start\n",
        &[
            ("ld", Class::Keyword),
            ("a", Class::Variable),
            ("0ffh", Class::Number),
            ("; load", Class::Comment),
            ("nz", Class::Variable),
        ],
    );
}

#[test]
fn apl() {
    expect(
        "apl",
        "x←⍳10 ⍝ note\n",
        &[
            ("←", Class::Operator),
            ("⍳", Class::Function),
            ("10", Class::Number),
            ("⍝ note", Class::Comment),
        ],
    );
}

#[test]
fn cypher() {
    expect(
        "cypher",
        "MATCH (n:Person) WHERE n.age > 3 RETURN count(n) // note\n",
        &[
            ("MATCH", Class::Keyword),
            ("n:Person", Class::Constant),
            ("count", Class::Function),
            ("// note", Class::Comment),
        ],
    );
}

#[test]
fn dtd() {
    expect(
        "dtd",
        "<!-- note -->\n<!ELEMENT note (to,from)>\n<!ATTLIST note id CDATA #REQUIRED>\n",
        &[
            ("<!-- note -->", Class::Comment),
            ("<!ELEMENT", Class::Keyword),
            ("note", Class::Tag),
            ("#REQUIRED", Class::Constant),
        ],
    );
}

#[test]
fn ebnf() {
    expect(
        "ebnf",
        "(* note *)\ndigit = \"0\" | \"1\" ;\n",
        &[
            ("(* note *)", Class::Comment),
            ("digit", Class::Function),
            ("|", Class::Operator),
        ],
    );
}

#[test]
fn eiffel() {
    expect(
        "eiffel",
        "-- note\nclass APPLICATION feature x: INTEGER = 0b101 end\n",
        &[
            ("-- note", Class::Comment),
            ("class", Class::Keyword),
            ("APPLICATION", Class::Tag),
            ("0b101", Class::Number),
        ],
    );
}

#[test]
fn gherkin() {
    let source =
        "@tag\nFeature: Kern\n  Scenario: Open a file\n    Given a file \"a.md\"\n    # note\n";
    expect(
        "gherkin",
        source,
        &[
            ("@tag", Class::Tag),
            ("Feature:", Class::Keyword),
            ("  Scenario:", Class::Keyword),
            ("    Given ", Class::Keyword),
            ("\"a.md\"", Class::String),
            ("    # note", Class::Comment),
        ],
    );
}

#[test]
fn mscgen() {
    expect(
        "mscgen",
        "msc {\n  a [label=\"A\"];\n  a => b; # note\n}\n",
        &[
            ("msc", Class::Keyword),
            ("label", Class::Attribute),
            ("\"A\"", Class::String),
            ("=>", Class::Keyword),
            ("# note", Class::Comment),
        ],
    );
    expect("msgenny", "a -> b : hi, alt;\n", &[("->", Class::Keyword)]);
    expect(
        "xu",
        "xu { watermark=\"x\"; }\n",
        &[("xu", Class::Keyword), ("watermark", Class::Keyword)],
    );
}

#[test]
fn mumps() {
    expect(
        "mumps",
        "START ; note\n  set x=\"hi\" write $length(x)\n",
        &[
            ("START", Class::Tag),
            ("; note", Class::Comment),
            ("set", Class::Keyword),
            ("\"hi\"", Class::String),
            ("$length", Class::Function),
        ],
    );
}

#[test]
fn ntriples() {
    expect(
        "ntriples",
        "<http://a> <http://b> \"hi\"@en .\n",
        &[
            ("<http://a>", Class::Variable),
            ("\"hi\"@en ", Class::String),
        ],
    );
}

#[test]
fn pig() {
    expect(
        "pig",
        "-- note\nA = LOAD 'data' AS (x:int);\n",
        &[
            ("-- note", Class::Comment),
            ("LOAD", Class::Keyword),
            ("'data'", Class::String),
            ("int", Class::Type),
        ],
    );
}

#[test]
fn q() {
    expect(
        "q",
        "/ note\nx:til 10\n",
        &[
            ("/ note", Class::Comment),
            ("til", Class::Keyword),
            ("10", Class::Number),
        ],
    );
}

#[test]
fn turtle() {
    expect(
        "turtle",
        "@prefix ex: <http://ex.org/> .\nex:a ex:b \"hi\" . # note\n",
        &[
            ("@prefix", Class::Attribute),
            ("<http://ex.org/>", Class::Constant),
            ("\"hi\"", Class::String),
            ("# note", Class::Comment),
        ],
    );
}

#[test]
fn smalltalk() {
    expect(
        "smalltalk",
        "\"note\" | a | a := 3 + 4. ^ #sym\n",
        &[
            ("\"note\"", Class::Comment),
            ("a", Class::Variable),
            ("3", Class::Number),
            ("#sym", Class::String),
        ],
    );
}

#[test]
fn fcl() {
    expect(
        "fcl",
        "FUNCTION_BLOCK tipper // note\n  RULE 1 : IF x IS cold THEN y IS low;\n",
        &[
            ("FUNCTION_BLOCK", Class::Keyword),
            ("// note", Class::Comment),
            ("1", Class::Number),
        ],
    );
}

#[test]
fn mathematica() {
    expect(
        "mathematica",
        "(* note *)\nf[x_] := Sin[x] + 1.5\n",
        &[
            ("(* note *)", Class::Comment),
            ("x_", Class::Variable),
            ("Sin", Class::Keyword),
            ("1.5", Class::Number),
        ],
    );
}

#[test]
fn forth() {
    expect(
        "forth",
        ": square ( n -- n ) DUP * ;\n\\ note\n10 square\n",
        &[
            ("( n -- n )", Class::Comment),
            ("DUP * ;", Class::Function),
            ("\\ note", Class::Comment),
            ("10 ", Class::Number),
            ("square", Class::Variable),
        ],
    );
}

#[test]
fn yacas() {
    expect(
        "yacas",
        "// note\nf(x) := x^2 + 1;\n",
        &[
            ("// note", Class::Comment),
            ("f", Class::Function),
            ("2", Class::Number),
        ],
    );
}

#[test]
fn sieve() {
    expect(
        "sieve",
        "require \"fileinto\"; # note\nif header :contains \"subject\" \"x\" { stop; }\n",
        &[
            ("require", Class::Keyword),
            ("\"fileinto\"", Class::String),
            ("# note", Class::Comment),
            (":contains", Class::Operator),
        ],
    );
}

#[test]
fn factor() {
    expect(
        "factor",
        "! note\nUSING: io ;\n: hello ( -- ) \"Hi\" print ;\n",
        &[
            ("! note", Class::Comment),
            ("USING:", Class::Keyword),
            ("io", Class::Tag),
            ("hello", Class::Function),
            ("\"Hi\"", Class::String),
        ],
    );
}

#[test]
fn webassembly() {
    expect(
        "webassembly",
        ";; note\n(module (func $add (param i32) local.get 0))\n",
        &[
            (";; note", Class::Comment),
            ("module", Class::Keyword),
            ("$add", Class::Variable),
            ("i32", Class::Constant),
            ("local.get", Class::Keyword),
        ],
    );
}

#[test]
fn asterisk() {
    expect(
        "asterisk",
        "[default] ; note\nexten => 100,1,Dial(SIP/a)\n",
        &[
            ("[default]", Class::Heading),
            ("; note", Class::Comment),
            ("exten", Class::Constant),
            ("=>", Class::Strong),
            ("100", Class::Tag),
            (",1", Class::Number),
            ("Dial", Class::Function),
        ],
    );
}

#[test]
fn sparql() {
    expect(
        "sparql",
        "PREFIX ex: <http://ex.org/>\nSELECT ?x WHERE { ?x ex:p \"hi\" } # note\n",
        &[
            ("PREFIX", Class::Keyword),
            ("<http://ex.org/>", Class::Constant),
            ("?x", Class::Variable),
            ("\"hi\"", Class::String),
            ("# note", Class::Comment),
        ],
    );
}

#[test]
fn asn1() {
    expect(
        "asn-1",
        "-- note\nKern DEFINITIONS ::= BEGIN\n  Id ::= INTEGER\nEND\n",
        &[
            ("-- note", Class::Comment),
            ("DEFINITIONS", Class::Keyword),
            ("INTEGER", Class::Keyword),
        ],
    );
}

#[test]
fn modelica() {
    expect(
        "modelica",
        "// note\nmodel Kern Real x = sin(1.5); end Kern;\n",
        &[
            ("// note", Class::Comment),
            ("model", Class::Keyword),
            ("Real", Class::Constant),
            ("sin", Class::Function),
            ("1.5", Class::Number),
        ],
    );
}

#[test]
fn mirc() {
    expect(
        "mirc",
        "; note\nalias hi { echo -a $nick %x }\n",
        &[
            ("; note", Class::Comment),
            ("alias", Class::Keyword),
            ("$nick", Class::Keyword),
            ("%x", Class::String),
        ],
    );
}

#[test]
fn ttcn_cfg() {
    expect(
        "ttcn-cfg",
        "[LOGGING]\n# note\nLogFile := \"a.log\"\n",
        &[
            ("[LOGGING]", Class::Number),
            ("# note", Class::Comment),
            ("LogFile", Class::Keyword),
            ("\"a.log\"", Class::String),
        ],
    );
}

#[test]
fn ecl() {
    expect(
        "ecl",
        "#option ('x', true);\n// note\nrec := RECORD string20 name; END;\n",
        &[
            ("#option ('x', true);", Class::Attribute),
            ("// note", Class::Comment),
            ("RECORD", Class::Keyword),
            ("string20", Class::Type),
        ],
    );
}

#[test]
fn web_idl() {
    expect(
        "web-idl",
        "// note\ninterface Kern { attribute DOMString name; };\n",
        &[
            ("// note", Class::Comment),
            ("interface", Class::Keyword),
            ("Kern", Class::Function),
            ("DOMString", Class::Type),
        ],
    );
}

#[test]
fn velocity() {
    expect(
        "velocity",
        "## note\n#set($name = \"Kern\")\n$name.length()\n",
        &[
            ("## note", Class::Comment),
            ("#set", Class::Keyword),
            ("$name", Class::Function),
            ("\"Kern\"", Class::String),
        ],
    );
}

#[test]
fn oz() {
    expect(
        "oz",
        "% note\nfun {Square X} X*X end\n",
        &[
            ("% note", Class::Comment),
            ("fun", Class::Keyword),
            ("Square", Class::Function),
            ("end", Class::Keyword),
        ],
    );
}

#[test]
fn vb_net() {
    expect(
        "vb-net",
        "' note\nDim x As Integer = &HFF\nConsole.WriteLine(\"hi\")\n",
        &[
            ("' note", Class::Comment),
            ("Dim", Class::Keyword),
            ("Integer", Class::Keyword),
            ("&HFF", Class::Number),
            ("\"hi\"", Class::String),
            ("Console.WriteLine", Class::Variable),
        ],
    );
}

#[test]
fn vbscript() {
    expect(
        "vbscript",
        "' note\nDim x\nx = Len(\"hi\") + 1\n",
        &[
            ("' note", Class::Comment),
            ("Dim", Class::Keyword),
            ("Len", Class::Function),
            ("\"hi\"", Class::String),
            ("1", Class::Number),
        ],
    );
}

#[test]
fn dylan() {
    expect(
        "dylan",
        "// note\ndefine method double (x :: <integer>) 2 * x end;\n",
        &[
            ("// note", Class::Comment),
            ("define", Class::Function),
            ("method", Class::Function),
            ("<integer>", Class::Tag),
            ("2", Class::Number),
        ],
    );
}

#[test]
fn gas() {
    expect(
        "gas",
        "# note\n.text\nmain:\n  movl $1, %eax\n",
        &[
            ("# note", Class::Comment),
            (".text", Class::Function),
            ("main:", Class::Tag),
            ("eax", Class::Variable),
        ],
    );
}

#[test]
fn idl() {
    expect(
        "idl",
        "; note\npro kern, x\n  print, 'hi', 3.5\nend\n",
        &[
            ("; note", Class::Comment),
            ("pro", Class::Keyword),
            ("print", Class::Function),
            ("'hi'", Class::String),
            ("3.5", Class::Number),
        ],
    );
}

#[test]
fn sas() {
    expect(
        "sas",
        "* note;\ndata out;\n  set in;\nrun;\n",
        &[
            ("* note;", Class::Comment),
            ("data", Class::Function),
            ("out;", Class::Variable),
        ],
    );
}

#[test]
fn powershell() {
    expect(
        "powershell",
        "# note\nfunction Get-Kern { param($Name) Write-Host \"Hi $Name\" -ForegroundColor 3 }\n",
        &[
            ("# note", Class::Comment),
            ("function", Class::Keyword),
            ("param", Class::Keyword),
            ("$Name", Class::Variable),
            ("Write-Host", Class::Function),
            ("3", Class::Number),
        ],
    );
}

#[test]
fn ttcn() {
    expect(
        "ttcn",
        "// note\nmodule Kern { const integer x := 1; }\n",
        &[
            ("// note", Class::Comment),
            ("module", Class::Keyword),
            ("integer", Class::Type),
            ("1", Class::Number),
        ],
    );
}

#[test]
fn xquery() {
    expect(
        "xquery",
        "(: note :)\nfor $x in doc(\"a.xml\")//item return <li>{$x}</li>\n",
        &[
            ("(: note :)", Class::Comment),
            ("for", Class::Keyword),
            ("$x", Class::Variable),
            ("\"a.xml\"", Class::String),
            ("<li>", Class::Tag),
        ],
    );
}

#[test]
fn esper() {
    expect(
        "esper",
        "-- note\nselect avg(price) from Stock.win:time(30 sec)\n",
        &[
            ("-- note", Class::Comment),
            ("select", Class::Keyword),
            ("30", Class::Number),
        ],
    );
}

#[test]
fn squirrel() {
    expect(
        "squirrel",
        "// note\nlocal x = \"hi\";\nfunction add(a, b) { return a + b; }\n",
        &[
            ("// note", Class::Comment),
            ("local", Class::Keyword),
            ("x", Class::Function),
            ("\"hi\"", Class::String),
            ("add", Class::Function),
        ],
    );
}

#[test]
fn scala() {
    expect(
        "scala",
        "/* a /* nested */ note */\nobject Kern { val n: Int = 0x1F; @inline def s = \"\"\"hi\"\"\" }\n",
        &[
            ("/* a /* nested */ note */", Class::Comment),
            ("object", Class::Keyword),
            ("Kern", Class::Function),
            ("val", Class::Keyword),
            ("n", Class::Function),
            ("Int", Class::Type),
            ("0x1F", Class::Number),
            ("@inline", Class::Attribute),
            ("def", Class::Keyword),
            ("s", Class::Function),
            ("\"\"\"hi\"\"\"", Class::String),
        ],
    );
}

/// bat's Scala syntax never returned on these lines; the port must.
#[test]
fn scala_annotation_after_a_type_ascription_returns() {
    for line in ["a: b @+", ":a@~", ":a@!", "val x = a: b @~"] {
        let spans = highlight("scala", line, 0, line.len());
        assert!(spans.iter().all(|s| s.end <= line.len()), "{line}");
    }
}

#[test]
fn haxe() {
    expect(
        "haxe",
        "// note\nclass Kern { static function main() { trace(\"hi\" + 0x1F); } }\n",
        &[
            ("// note", Class::Comment),
            ("class", Class::Keyword),
            ("Kern", Class::Type),
            ("static", Class::Attribute),
            ("\"hi\"", Class::String),
            ("0x1F", Class::Number),
        ],
    );
    expect(
        "hxml",
        "# note\n-main Kern\n--no-traces\n-D x\n",
        &[
            ("# note", Class::Comment),
            ("-main", Class::Variable),
            ("--no", Class::Keyword),
        ],
    );
}

#[test]
fn tiddlywiki() {
    expect(
        "tiddlywiki",
        "!Title\n''bold'' and //em// <<tag x>>\n{{{\ncode\n}}}\n",
        &[
            ("!Title", Class::Heading),
            ("''bold''", Class::Strong),
            ("//em//", Class::Emphasis),
            ("<<", Class::Attribute),
            ("tag", Class::Keyword),
            ("{{{", Class::Comment),
        ],
    );
}

#[test]
fn tiki_wiki() {
    expect(
        "tiki-wiki",
        "!Title\n__bold__ ((Page)) [http://a]\n",
        &[
            ("!Title", Class::Heading),
            ("__bold__", Class::Strong),
            ("((Page))", Class::Link),
            ("[http://a]", Class::Link),
        ],
    );
}

#[test]
fn pug() {
    expect(
        "pug",
        "//- note\ndoctype html\nhtml(lang=\"en\")\n  if user\n    p.greet Hi #{user.name}\n",
        &[
            ("//- note", Class::Comment),
            ("doctype html", Class::Attribute),
            ("html", Class::Tag),
            ("lang", Class::Attribute),
            ("\"en\"", Class::String),
            ("if", Class::Keyword),
            (".greet", Class::Type),
        ],
    );
}

#[test]
fn liquid() {
    let source = "<p class=\"x\">{{ page.title | upcase }}</p>\n{% if user %}Hi{% endif %}\n{% comment %} note {% endcomment %}\n";
    expect(
        "liquid",
        source,
        &[
            ("<p", Class::Tag),
            ("class", Class::Attribute),
            ("{{", Class::Punctuation),
            ("page", Class::Variable),
            ("title", Class::Property),
            ("upcase", Class::Function),
            ("if", Class::Keyword),
            ("endif", Class::Keyword),
        ],
    );
    let found = classes("liquid", source);
    assert!(
        found
            .iter()
            .any(|(t, c)| *c == Class::Comment && t.contains("note")),
        "{found:?}"
    );
}

#[test]
fn every_mode_survives_odd_input() {
    let odd = "\u{feff}é😀\t\"unterminated\n[[[[ ((( '\\\n\r\n\n%{ $ \\\\ ]]]]\n";
    for id in LEGACY_LANGUAGES {
        let units = odd.encode_utf16().count();
        for s in highlight(id, odd, 0, units) {
            assert!(s.start < s.end && s.end <= units, "{id}: {s:?}");
        }
    }
}

#[test]
fn simple_mode_tokens_from_several_groups_land_on_their_text() {
    // Factor's definition rule gives `:` and the word after it tokens of their own.
    let text = ": square ( x -- y ) dup * ;\n";
    let spans = highlight("factor", text, 0, text.len());
    for s in &spans {
        assert!(s.end <= text.len() && s.start < s.end, "{s:?}");
    }
    assert!(
        spans.windows(2).all(|w| w[0].end <= w[1].start),
        "{spans:?}"
    );
}
