// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The linear form read into the model.

use crate::chars::{class, is_integral, Class};
use crate::model::{
    AccentNode, BorderBoxNode, DelimiterNode, FractionKind, MathRun, NaryNode, Node, PhantomNode,
    Position, RunStyle,
};

use super::{
    combining, ends_an_operand, is_arrow, normalized, operand, FUNCTIONS, MORE_FUNCTIONS, PAIRS,
    STRETCHY,
};

/// How deeply structures may nest, as the reader of OMML limits them.
const DEPTH: usize = 64;

/// The control words typed for symbols (UTN 28, appendix B), those of the
/// structures among them.
const WORDS: &[(&str, char)] = &[
    ("alpha", 'α'),
    ("beta", 'β'),
    ("gamma", 'γ'),
    ("delta", 'δ'),
    ("epsilon", 'ϵ'),
    ("varepsilon", 'ε'),
    ("zeta", 'ζ'),
    ("eta", 'η'),
    ("theta", 'θ'),
    ("vartheta", 'ϑ'),
    ("iota", 'ι'),
    ("kappa", 'κ'),
    ("lambda", 'λ'),
    ("mu", 'μ'),
    ("nu", 'ν'),
    ("xi", 'ξ'),
    ("pi", 'π'),
    ("varpi", 'ϖ'),
    ("rho", 'ρ'),
    ("varrho", 'ϱ'),
    ("sigma", 'σ'),
    ("varsigma", 'ς'),
    ("tau", 'τ'),
    ("upsilon", 'υ'),
    ("phi", 'ϕ'),
    ("varphi", 'φ'),
    ("chi", 'χ'),
    ("psi", 'ψ'),
    ("omega", 'ω'),
    ("Gamma", 'Γ'),
    ("Delta", 'Δ'),
    ("Theta", 'Θ'),
    ("Lambda", 'Λ'),
    ("Xi", 'Ξ'),
    ("Pi", 'Π'),
    ("Sigma", 'Σ'),
    ("Upsilon", 'Υ'),
    ("Phi", 'Φ'),
    ("Psi", 'Ψ'),
    ("Omega", 'Ω'),
    ("sum", '∑'),
    ("prod", '∏'),
    ("coprod", '∐'),
    ("int", '∫'),
    ("iint", '∬'),
    ("iiint", '∭'),
    ("oint", '∮'),
    ("bigcup", '⋃'),
    ("bigcap", '⋂'),
    ("bigvee", '⋁'),
    ("bigwedge", '⋀'),
    ("bigoplus", '⨁'),
    ("bigotimes", '⨂'),
    ("bigodot", '⨀'),
    ("sqrt", '√'),
    ("cbrt", '∛'),
    ("qdrt", '∜'),
    ("over", '/'),
    ("atop", '¦'),
    ("sdiv", '⁄'),
    ("ldiv", '∕'),
    ("below", '┬'),
    ("above", '┴'),
    ("funcapply", '\u{2061}'),
    ("naryand", '▒'),
    ("of", '▒'),
    ("open", '├'),
    ("close", '┤'),
    ("begin", '〖'),
    ("end", '〗'),
    ("overbar", '¯'),
    ("underbar", '▁'),
    ("overbrace", '⏞'),
    ("underbrace", '⏟'),
    ("rect", '▭'),
    ("box", '□'),
    ("phantom", '⟡'),
    ("smash", '⬍'),
    ("matrix", '■'),
    ("pmatrix", '⒨'),
    ("eqarray", '█'),
    ("infty", '∞'),
    ("partial", '∂'),
    ("nabla", '∇'),
    ("pm", '±'),
    ("mp", '∓'),
    ("times", '×'),
    ("div", '÷'),
    ("cdot", '⋅'),
    ("ast", '∗'),
    ("circ", '∘'),
    ("bullet", '∙'),
    ("oplus", '⊕'),
    ("otimes", '⊗'),
    ("cup", '∪'),
    ("cap", '∩'),
    ("vee", '∨'),
    ("wedge", '∧'),
    ("le", '≤'),
    ("leq", '≤'),
    ("ge", '≥'),
    ("geq", '≥'),
    ("ne", '≠'),
    ("neq", '≠'),
    ("equiv", '≡'),
    ("approx", '≈'),
    ("sim", '∼'),
    ("simeq", '≃'),
    ("cong", '≅'),
    ("propto", '∝'),
    ("ll", '≪'),
    ("gg", '≫'),
    ("subset", '⊂'),
    ("supset", '⊃'),
    ("subseteq", '⊆'),
    ("supseteq", '⊇'),
    ("in", '∈'),
    ("notin", '∉'),
    ("ni", '∋'),
    ("forall", '∀'),
    ("exists", '∃'),
    ("neg", '¬'),
    ("emptyset", '∅'),
    ("rightarrow", '→'),
    ("to", '→'),
    ("leftarrow", '←'),
    ("leftrightarrow", '↔'),
    ("Rightarrow", '⇒'),
    ("Leftarrow", '⇐'),
    ("Leftrightarrow", '⇔'),
    ("mapsto", '↦'),
    ("cdots", '⋯'),
    ("ldots", '…'),
    ("vdots", '⋮'),
    ("ddots", '⋱'),
    ("dagger", '†'),
    ("ddagger", '‡'),
    ("hbar", 'ℏ'),
    ("ell", 'ℓ'),
    ("Re", 'ℜ'),
    ("Im", 'ℑ'),
    ("aleph", 'ℵ'),
    ("prime", '′'),
    ("degree", '°'),
    ("angle", '∠'),
    ("perp", '⊥'),
    ("parallel", '∥'),
    ("langle", '⟨'),
    ("rangle", '⟩'),
    ("lceil", '⌈'),
    ("rceil", '⌉'),
    ("lfloor", '⌊'),
    ("rfloor", '⌋'),
    ("Vert", '‖'),
    ("mid", '∣'),
    ("vbar", '│'),
    ("hat", '\u{302}'),
    ("tilde", '\u{303}'),
    ("bar", '\u{305}'),
    ("vec", '\u{20d7}'),
    ("dot", '\u{307}'),
    ("ddot", '\u{308}'),
    ("check", '\u{30c}'),
    ("breve", '\u{306}'),
    ("acute", '\u{301}'),
    ("grave", '\u{300}'),
];

/// Why the typed text is no equation, and where.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{what}, at character {at}")]
pub struct LinearError {
    /// The place, counted in characters from 0.
    pub at: usize,
    pub what: &'static str,
}

/// One character of the input, and whether it was escaped, so that it only
/// stands for itself.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Token {
    c: char,
    literal: bool,
    /// Its place in the input.
    at: usize,
}

/// A character, or a stretch of quoted text.
#[derive(Debug, Clone, PartialEq)]
enum Item {
    Char(Token),
    Quoted(String, usize),
}

fn tokens(text: &str) -> Result<Vec<Item>, LinearError> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut at = 0;
    while at < chars.len() {
        let c = chars[at];
        if c == '"' {
            let start = at;
            let mut quoted = String::new();
            at += 1;
            loop {
                match chars.get(at) {
                    Some('"') => break,
                    Some('\\') if chars.get(at + 1).is_some() => {
                        quoted.push(chars[at + 1]);
                        at += 2;
                    }
                    Some(&c) => {
                        quoted.push(c);
                        at += 1;
                    }
                    None => {
                        return Err(LinearError {
                            at: start,
                            what: "the quoted text has no closing quote",
                        })
                    }
                }
            }
            out.push(Item::Quoted(quoted, start));
            at += 1;
            continue;
        }
        if c != '\\' {
            out.push(Item::Char(Token {
                c,
                literal: false,
                at,
            }));
            at += 1;
            continue;
        }
        let word: String = chars[at + 1..]
            .iter()
            .take_while(|c| c.is_ascii_alphabetic())
            .collect();
        if let Some(&(_, symbol)) = WORDS.iter().find(|(w, _)| *w == word) {
            out.push(Item::Char(Token {
                c: symbol,
                literal: false,
                at,
            }));
            at += 1 + word.len();
            // The space that ends a control word is part of it.
            if chars.get(at) == Some(&' ') {
                at += 1;
            }
            continue;
        }
        let Some(&next) = chars.get(at + 1) else {
            return Err(LinearError {
                at,
                what: "nothing follows the backslash",
            });
        };
        out.push(Item::Char(Token {
            c: next,
            literal: true,
            at,
        }));
        at += 2;
    }
    Ok(out)
}

fn run(text: String, normal: bool) -> Node {
    Node::Run(MathRun {
        text,
        style: RunStyle {
            normal,
            ..RunStyle::default()
        },
        break_before: false,
        properties: 0,
    })
}

fn is_nary(c: char) -> bool {
    is_integral(c) || class(c) == Class::Operator
}

struct Parser {
    items: Vec<Item>,
    at: usize,
    end: usize,
    depth: usize,
    /// The list being read stands directly in `⟨`.
    in_angle: bool,
}

/// What ends the list being read.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Until {
    End,
    /// Any closing bracket or `┤`.
    Close,
    /// `〗`.
    Group,
    /// The bar, single or double, that closes an opened one.
    Bar(char),
    /// `&`, `@` or `)`: a cell of a grid.
    Cell,
}

impl Parser {
    fn peek(&self) -> Option<&Item> {
        self.items.get(self.at)
    }

    /// The next character where it is one with its meaning.
    fn mark(&self) -> Option<char> {
        match self.peek() {
            Some(Item::Char(t)) if !t.literal => Some(t.c),
            _ => None,
        }
    }

    fn eat(&mut self, c: char) -> bool {
        if self.mark() == Some(c) {
            self.at += 1;
            true
        } else {
            false
        }
    }

    fn here(&self) -> usize {
        match self.peek() {
            Some(Item::Char(t)) => t.at,
            Some(Item::Quoted(_, at)) => *at,
            None => self.end,
        }
    }

    fn fail<T>(&self, what: &'static str) -> Result<T, LinearError> {
        Err(LinearError {
            at: self.here(),
            what,
        })
    }

    fn ends(&self, until: Until) -> bool {
        let Some(mark) = self.mark() else {
            return self.peek().is_none();
        };
        let closer = PAIRS.iter().any(|&(o, c)| c == mark && o != c) || mark == '┤';
        match until {
            Until::End => false,
            Until::Close => closer,
            Until::Group => mark == '〗',
            // `|x⟩` is a ket: an angle bracket closes a bar too.
            Until::Bar(bar) => mark == bar || (bar == '|' && mark == '⟩'),
            Until::Cell => matches!(mark, '&' | '@' | ')'),
        }
    }

    fn list(&mut self, until: Until) -> Result<Vec<Node>, LinearError> {
        self.depth += 1;
        if self.depth > DEPTH {
            return self.fail("too many structures inside one another");
        }
        let mut nodes = Vec::new();
        while self.peek().is_some() && !self.ends(until) {
            if self.eat(' ') {
                continue;
            }
            let piece = self.fraction(until)?;
            nodes.extend(piece);
        }
        self.depth -= 1;
        Ok(normalized(&nodes))
    }

    /// An operand, and the fractions it is the numerator of.
    fn fraction(&mut self, until: Until) -> Result<Vec<Node>, LinearError> {
        let mut first = self.scripted(until)?;
        loop {
            let kind = match self.mark() {
                Some('/') => FractionKind::Bar,
                Some('⁄') => FractionKind::Skewed,
                Some('∕') => FractionKind::Linear,
                Some('¦') => FractionKind::Stack,
                _ => return Ok(first),
            };
            self.at += 1;
            let below = self.scripted(until)?;
            first = vec![Node::Fraction {
                kind,
                numerator: stripped(first),
                denominator: stripped(below),
                properties: 0,
            }];
            self.shallow(&first)?;
        }
    }

    /// Refused where `nodes` hold structures deeper than layout and the
    /// reader take. A chain of fractions, accents or scripts is read by a
    /// loop, and each link is a level more.
    fn shallow(&self, nodes: &[Node]) -> Result<(), LinearError> {
        if height(nodes) > DEPTH {
            return self.fail("too many structures inside one another");
        }
        Ok(())
    }

    /// An operand with what stands on it: scripts, limits and accents.
    fn scripted(&mut self, until: Until) -> Result<Vec<Node>, LinearError> {
        let mut base = self.factor(until)?;
        loop {
            self.shallow(&base)?;
            if let Some(mark) = self.mark().filter(|&c| combining(c)) {
                self.at += 1;
                base = vec![Node::Accent(AccentNode {
                    accent: mark,
                    body: stripped(base),
                    properties: 0,
                })];
                continue;
            }
            match self.mark() {
                Some('_' | '^') => {
                    let (lower, upper) = self.limits()?;
                    base = vec![Node::Scripts {
                        base: opened(base),
                        lower,
                        upper,
                        before: false,
                        aligned: false,
                    }];
                }
                Some(mark @ ('┬' | '┴')) => {
                    self.at += 1;
                    let limit = self.operand_of(until)?;
                    base = vec![Node::Limit {
                        position: if mark == '┬' {
                            Position::Bottom
                        } else {
                            Position::Top
                        },
                        base: opened(base),
                        limit,
                    }];
                }
                Some('\u{2061}') => {
                    self.at += 1;
                    self.eat(' ');
                    let argument = self.body(until)?;
                    return Ok(vec![Node::Function {
                        name: opened(base),
                        argument,
                    }]);
                }
                // A function's name, then a space, is applied to what
                // follows, as Office builds it up.
                Some(' ') if names_function(&base) && self.operand_follows(until) => {
                    self.at += 1;
                    let argument = self.body(until)?;
                    return Ok(vec![Node::Function {
                        name: opened(base),
                        argument,
                    }]);
                }
                _ => return Ok(base),
            }
        }
    }

    /// Whether an operand starts after the character here.
    fn operand_follows(&self, until: Until) -> bool {
        let after = Parser {
            items: self.items.clone(),
            at: self.at + 1,
            end: self.end,
            depth: self.depth,
            in_angle: self.in_angle,
        };
        !after.ends(until)
            && after
                .mark()
                .is_some_and(|c| operand(c) || matches!(c, '(' | '〖' | '√'))
    }

    /// The scripts that follow `_` and `^`, in either order.
    #[allow(clippy::type_complexity)]
    fn limits(&mut self) -> Result<(Option<Vec<Node>>, Option<Vec<Node>>), LinearError> {
        let mut lower = None;
        let mut upper = None;
        loop {
            match self.mark() {
                Some('_') if lower.is_none() => {
                    self.at += 1;
                    lower = Some(self.script('_')?);
                }
                Some('^') if upper.is_none() => {
                    self.at += 1;
                    upper = Some(self.script('^')?);
                }
                _ => return Ok((lower, upper)),
            }
        }
    }

    /// One script: an operand, with its sign, and further scripts of the
    /// same kind on it (they associate to the right).
    fn script(&mut self, mark: char) -> Result<Vec<Node>, LinearError> {
        let mut out = self.signed()?;
        if self.mark() == Some(mark) {
            self.at += 1;
            self.depth += 1;
            if self.depth > DEPTH {
                return self.fail("too many structures inside one another");
            }
            let inner = self.script(mark);
            self.depth -= 1;
            let inner = inner?;
            let (lower, upper) = if mark == '_' {
                (Some(inner), None)
            } else {
                (None, Some(inner))
            };
            out = vec![Node::Scripts {
                base: out,
                lower,
                upper,
                before: false,
                aligned: false,
            }];
        }
        Ok(out)
    }

    fn signed(&mut self) -> Result<Vec<Node>, LinearError> {
        let sign = self.mark().filter(|c| matches!(c, '-' | '+' | '−' | '±'));
        if sign.is_some() {
            self.at += 1;
        }
        let out = self.operand_of(Until::End)?;
        Ok(match sign {
            Some(sign) => {
                let mut nodes = vec![run(sign.to_string(), false)];
                nodes.extend(out);
                normalized(&nodes)
            }
            None => out,
        })
    }

    /// The argument of an operator, its parentheses taken off.
    fn operand_of(&mut self, until: Until) -> Result<Vec<Node>, LinearError> {
        if self.peek().is_none() || self.ends(until) && !matches!(self.mark(), Some('|' | '‖')) {
            return self.fail("something is missing here");
        }
        let factor = self.factor(until)?;
        Ok(stripped(factor))
    }

    /// What a function or n-ary operator works on: one operand with its
    /// scripts, its parentheses kept.
    fn body(&mut self, until: Until) -> Result<Vec<Node>, LinearError> {
        if self.peek().is_none() || self.ends(until) {
            return Ok(Vec::new());
        }
        let piece = self.scripted(until)?;
        Ok(opened(piece))
    }

    fn nary(&mut self, operator: char, until: Until) -> Result<Node, LinearError> {
        let mut under_over = !is_integral(operator);
        if let (Some(digit @ ('1' | '2')), Some(Item::Char(next))) =
            (self.mark(), self.items.get(self.at + 1))
        {
            if matches!(next.c, '_' | '^' | '▒') && !next.literal {
                under_over = digit == '1';
                self.at += 1;
            }
        }
        let (lower, upper) = self.limits()?;
        let spaced = self.eat(' ');
        let body = if self.eat('▒') || spaced {
            self.body(until)?
        } else {
            Vec::new()
        };
        Ok(Node::Nary(NaryNode {
            operator,
            under_over,
            grow: false,
            lower,
            upper,
            body,
            properties: 0,
        }))
    }

    fn delimiter(&mut self, open: Option<char>, until: Until) -> Result<Inside, LinearError> {
        let mut parts = Vec::new();
        let mut separator = None;
        loop {
            parts.push(normalized(&self.list_part(until)?));
            let close = match self.mark() {
                Some(c @ ('│' | '∣')) => {
                    self.at += 1;
                    separator = Some(if c == '∣' { '∣' } else { '|' });
                    continue;
                }
                // In `⟨a|b⟩` the bar parts the two.
                Some('|') if open == Some('⟨') && self.angle_closes() => {
                    self.at += 1;
                    separator = Some('|');
                    continue;
                }
                // `⟨a|` is a bra: the bar closes it.
                Some('|') if open == Some('⟨') => {
                    self.at += 1;
                    Some('|')
                }
                _ => self.close(open, until)?,
            };
            return Ok(Inside {
                parts,
                close,
                separator: separator.or(Some('|')),
            });
        }
    }

    /// A list that also stops at a separator.
    fn list_part(&mut self, until: Until) -> Result<Vec<Node>, LinearError> {
        let mut nodes = Vec::new();
        while self.peek().is_some() && !self.ends(until) {
            if matches!(self.mark(), Some('│' | '∣')) {
                break;
            }
            if self.mark() == Some('|') && until == Until::Close && self.in_angle {
                break;
            }
            if self.eat(' ') {
                continue;
            }
            nodes.extend(self.fraction(until)?);
        }
        Ok(nodes)
    }

    fn close(&mut self, open: Option<char>, until: Until) -> Result<Option<char>, LinearError> {
        if let Until::Bar(_) = until {
            return match self.mark() {
                Some(c) if self.ends(until) => {
                    self.at += 1;
                    Ok(Some(c))
                }
                _ => self.fail("a bar is not closed"),
            };
        }
        if self.eat('┤') {
            return Ok(self.named_bracket());
        }
        match self.mark() {
            Some(c) if self.ends(Until::Close) => {
                self.at += 1;
                Ok(Some(c))
            }
            _ if open.is_none() => Ok(None),
            _ => self.fail("a bracket is not closed"),
        }
    }

    /// The bracket named after `├` or `┤`: any one character, or a space
    /// for none.
    fn named_bracket(&mut self) -> Option<char> {
        let Some(Item::Char(next)) = self.peek().cloned() else {
            return None;
        };
        self.at += 1;
        (next.c != ' ').then_some(next.c)
    }

    /// Whether a `⟩` comes at this level, which makes a bar before it one
    /// that parts the two sides of the angle brackets.
    fn angle_closes(&self) -> bool {
        let mut depth = 0usize;
        for item in self.items.iter().skip(self.at + 1) {
            let Item::Char(t) = item else {
                continue;
            };
            if t.literal {
                continue;
            }
            match t.c {
                '⟨' => depth += 1,
                '⟩' if depth == 0 => return true,
                '⟩' => depth -= 1,
                _ => {}
            }
        }
        false
    }

    fn factor(&mut self, until: Until) -> Result<Vec<Node>, LinearError> {
        self.depth += 1;
        if self.depth > DEPTH {
            return self.fail("too many structures inside one another");
        }
        let out = self.factor_within(until);
        self.depth -= 1;
        out
    }

    fn factor_within(&mut self, until: Until) -> Result<Vec<Node>, LinearError> {
        let Some(item) = self.peek().cloned() else {
            return self.fail("something is missing here");
        };
        let token = match item {
            Item::Quoted(text, _) => {
                self.at += 1;
                // Quotes around nothing hold a place and add nothing.
                return Ok(normalized(&[run(text, true)]));
            }
            Item::Char(token) => token,
        };
        self.at += 1;
        let c = token.c;
        if token.literal {
            return Ok(vec![run(c.to_string(), false)]);
        }
        if matches!(c, '┤' | '〗') || PAIRS.iter().any(|&(o, end)| end == c && o != c) {
            return Err(LinearError {
                at: token.at,
                what: "a bracket closes that was not opened",
            });
        }
        if operand(c) {
            return Ok(self.word(c));
        }
        if is_nary(c) {
            return Ok(vec![self.nary(c, until)?]);
        }
        let node = match c {
            '(' | '[' | '{' | '⟨' | '⌈' | '⌊' | '⟦' => {
                if c == '(' && matches!(self.mark(), Some('_' | '^')) {
                    return self.before();
                }
                let outer = std::mem::replace(&mut self.in_angle, c == '⟨');
                let inside = self.delimiter(Some(c), Until::Close);
                self.in_angle = outer;
                bracketed(Some(c), inside?)
            }
            '|' | '‖' => {
                let outer = std::mem::replace(&mut self.in_angle, false);
                let inside = self.delimiter(Some(c), Until::Bar(c));
                self.in_angle = outer;
                bracketed(Some(c), inside?)
            }
            '├' => {
                let open = self.named_bracket();
                let inside = self.delimiter(open, Until::Close)?;
                bracketed(open, inside)
            }
            '〖' => {
                let inside = self.list(Until::Group)?;
                if !self.eat('〗') {
                    return self.fail("〖 has no 〗");
                }
                return Ok(vec![Node::Resized {
                    steps: 0,
                    body: inside,
                }]);
            }
            '√' | '∛' | '∜' => self.radical(c, until)?,
            '¯' | '▁' => Node::Bar {
                position: if c == '¯' {
                    Position::Top
                } else {
                    Position::Bottom
                },
                body: self.operand_of(until)?,
                properties: 0,
            },
            '▭' => Node::BorderBox(BorderBoxNode {
                top: true,
                bottom: true,
                left: true,
                right: true,
                body: self.operand_of(until)?,
                ..BorderBoxNode::default()
            }),
            '□' => Node::Boxed {
                operator: false,
                body: self.operand_of(until)?,
            },
            '⟡' | '⬍' => Node::Phantom(PhantomNode {
                show: c == '⬍',
                zero_width: false,
                zero_ascent: false,
                zero_descent: false,
                body: self.operand_of(until)?,
            }),
            '■' | '⒨' => {
                let rows = self.grid()?;
                let matrix = Node::Matrix {
                    rows,
                    columns: Vec::new(),
                    properties: 0,
                };
                if c == '⒨' {
                    let inside = Inside {
                        parts: vec![vec![matrix]],
                        close: Some(')'),
                        separator: Some('|'),
                    };
                    bracketed(Some('('), inside)
                } else {
                    matrix
                }
            }
            '█' => {
                let rows = self.grid()?;
                // The marks that line rows up stay in the rows' text.
                let rows = rows
                    .into_iter()
                    .map(|cells| {
                        let mut row = Vec::new();
                        for (index, cell) in cells.into_iter().enumerate() {
                            if index > 0 {
                                row.push(run("&".to_owned(), false));
                            }
                            row.extend(cell);
                        }
                        normalized(&row)
                    })
                    .collect();
                Node::EquationArray {
                    rows,
                    properties: 0,
                }
            }
            _ if STRETCHY.iter().any(|&(s, _)| s == c) && self.takes_operand(c) => {
                let over = STRETCHY.iter().any(|&(s, over)| s == c && over);
                Node::GroupCharacter {
                    character: c,
                    position: if over {
                        Position::Top
                    } else {
                        Position::Bottom
                    },
                    body: self.operand_of(until)?,
                    properties: 0,
                }
            }
            _ => run(c.to_string(), false),
        };
        Ok(vec![node])
    }

    /// Whether a stretched character is followed by what it stretches over.
    /// An arrow that follows an operand is an operator instead.
    fn takes_operand(&self, sign: char) -> bool {
        if !is_arrow(sign) {
            return self.peek().is_some() && self.mark() != Some(' ');
        }
        let before = self.items[..self.at - 1]
            .iter()
            .rev()
            .find_map(|item| match item {
                Item::Char(t) if t.c == ' ' && !t.literal => None,
                Item::Char(t) => Some(ends_an_operand(t.c)),
                Item::Quoted(..) => Some(true),
            });
        before != Some(true) && matches!(self.mark(), Some('(' | '〖'))
    }

    /// A run of letters and digits, with the points and commas of numbers,
    /// or a function's name and what it is applied to.
    fn word(&mut self, first: char) -> Vec<Node> {
        let mut text = first.to_string();
        loop {
            match self.peek() {
                Some(Item::Char(t)) if !t.literal && operand(t.c) => {
                    text.push(t.c);
                    self.at += 1;
                }
                Some(Item::Char(t))
                    if matches!(t.c, '.' | ',')
                        && text.chars().last().is_some_and(|c| c.is_ascii_digit())
                        && matches!(self.items.get(self.at + 1),
                            Some(Item::Char(n)) if n.c.is_ascii_digit()) =>
                {
                    text.push(t.c);
                    self.at += 1;
                }
                _ => break,
            }
        }
        vec![run(text, false)]
    }

    /// Scripts before their base: `(_c^b)a`, its `(` read.
    fn before(&mut self) -> Result<Vec<Node>, LinearError> {
        let (lower, upper) = self.limits()?;
        if !self.eat(')') {
            return self.fail("the scripts before a base are not closed");
        }
        let base = self.factor(Until::End)?;
        Ok(vec![Node::Scripts {
            base: opened(base),
            lower,
            upper,
            before: true,
            aligned: false,
        }])
    }

    fn radical(&mut self, sign: char, until: Until) -> Result<Node, LinearError> {
        let fixed = match sign {
            '∛' => Some("3"),
            '∜' => Some("4"),
            _ => None,
        };
        // `√(n&x)` is the root of degree n.
        if fixed.is_none() && self.mark() == Some('(') && self.has_degree() {
            self.at += 1;
            let degree = self.list(Until::Cell)?;
            self.eat('&');
            let body = self.list(Until::Cell)?;
            if !self.eat(')') {
                return self.fail("a root's bracket is not closed");
            }
            return Ok(Node::Radical {
                degree: Some(degree),
                body,
                properties: 0,
            });
        }
        Ok(Node::Radical {
            degree: fixed.map(|d| vec![run(d.to_owned(), false)]),
            body: self.operand_of(until)?,
            properties: 0,
        })
    }

    /// Whether the bracket that starts here has a `&` at its own level.
    fn has_degree(&self) -> bool {
        let mut depth = 0usize;
        for item in &self.items[self.at..] {
            let Item::Char(t) = item else {
                continue;
            };
            if t.literal {
                continue;
            }
            match t.c {
                '(' => depth += 1,
                ')' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return false;
                    }
                }
                '&' if depth == 1 => return true,
                _ => {}
            }
        }
        false
    }

    /// `(a&b@c&d)` after a matrix or array mark.
    fn grid(&mut self) -> Result<Vec<Vec<Vec<Node>>>, LinearError> {
        if !self.eat('(') {
            return self.fail("a bracket is expected after a matrix");
        }
        let mut rows = vec![Vec::new()];
        loop {
            let cell = self.list(Until::Cell)?;
            if let Some(row) = rows.last_mut() {
                row.push(cell);
            }
            if self.eat('&') {
                continue;
            }
            if self.eat('@') {
                rows.push(Vec::new());
                continue;
            }
            if self.eat(')') {
                return Ok(rows);
            }
            return self.fail("a matrix is not closed");
        }
    }
}

/// What stands between two brackets, and the one that closes them.
struct Inside {
    parts: Vec<Vec<Node>>,
    close: Option<char>,
    separator: Option<char>,
}

fn bracketed(open: Option<char>, inside: Inside) -> Node {
    Node::Delimiter(DelimiterNode {
        open,
        close: inside.close,
        separator: inside.separator,
        grow: true,
        match_content: false,
        parts: inside.parts,
        properties: 0,
    })
}

/// A factor used as a base: invisible brackets are opened.
fn opened(nodes: Vec<Node>) -> Vec<Node> {
    match &nodes[..] {
        [Node::Resized { steps: 0, body }] => body.clone(),
        _ => nodes,
    }
}

/// A factor used as an argument: its parentheses are taken off (UTN 28,
/// 2.1).
fn stripped(nodes: Vec<Node>) -> Vec<Node> {
    match &nodes[..] {
        [Node::Delimiter(d)]
            if d.open == Some('(') && d.close == Some(')') && d.parts.len() == 1 =>
        {
            d.parts[0].clone()
        }
        _ => opened(nodes),
    }
}

/// Whether `nodes` are a function's name, with or without scripts and limits.
fn names_function(nodes: &[Node]) -> bool {
    match nodes {
        [Node::Run(r)] => FUNCTIONS
            .iter()
            .chain(&MORE_FUNCTIONS)
            .any(|&f| f == r.text),
        [Node::Scripts { base, .. } | Node::Limit { base, .. }] => names_function(base),
        _ => false,
    }
}

/// How many structures stand one inside another in `nodes`. It recurses once
/// for each, so it is asked after every level a loop adds.
fn height(nodes: &[Node]) -> usize {
    nodes.iter().map(levels).max().unwrap_or(0)
}

fn levels(node: &Node) -> usize {
    let some = |list: &Option<Vec<Node>>| list.as_deref().map_or(0, height);
    1 + match node {
        Node::Run(_) => 0,
        Node::Fraction {
            numerator,
            denominator,
            ..
        } => height(numerator).max(height(denominator)),
        Node::Scripts {
            base, lower, upper, ..
        } => height(base).max(some(lower)).max(some(upper)),
        Node::Radical { degree, body, .. } => some(degree).max(height(body)),
        Node::Nary(n) => some(&n.lower).max(some(&n.upper)).max(height(&n.body)),
        Node::Delimiter(d) => d.parts.iter().map(|p| height(p)).max().unwrap_or(0),
        Node::Function { name, argument } => height(name).max(height(argument)),
        Node::Accent(a) => height(&a.body),
        Node::Bar { body, .. }
        | Node::GroupCharacter { body, .. }
        | Node::Boxed { body, .. }
        | Node::Resized { body, .. } => height(body),
        Node::Limit { base, limit, .. } => height(base).max(height(limit)),
        Node::BorderBox(b) => height(&b.body),
        Node::Phantom(p) => height(&p.body),
        Node::Matrix { rows, .. } => rows.iter().flatten().map(|c| height(c)).max().unwrap_or(0),
        Node::EquationArray { rows, .. } => rows.iter().map(|r| height(r)).max().unwrap_or(0),
    }
}

/// The equation the typed `text` says.
pub fn from_linear(text: &str) -> Result<Vec<Node>, LinearError> {
    let mut parser = Parser {
        items: tokens(text)?,
        at: 0,
        end: text.chars().count(),
        depth: 0,
        in_angle: false,
    };
    // Nothing ends this list but the end of the text.
    parser.list(Until::End)
}
