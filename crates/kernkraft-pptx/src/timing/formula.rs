// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)
//! The formulas of animation values (ECMA-376 Part 1, 19.5): arithmetic over
//! the shape's place and size, and `$`, the value being animated. A name with
//! a hash, `#ppt_x`, is the shape as the slide lays it out; without one it is
//! the shape as earlier animations have left it.

/// What the names in a formula stand for.
#[derive(Debug, Clone, Copy)]
pub struct Values {
    /// The shape's centre and size, as fractions of the slide.
    pub place: [f64; 4],
    /// The same four as they stand when the behaviour begins.
    pub now: [f64; 4],
    /// What `$` stands for.
    pub value: f64,
}

/// Formulas come from the file: a depth a real one never nears keeps a
/// hostile one from using up the stack.
const DEEPEST: usize = 32;

struct Parser<'a> {
    rest: &'a str,
    values: Values,
    depth: usize,
}

/// The formula's value, or `None` where it is not one.
pub fn evaluate(text: &str, values: Values) -> Option<f64> {
    let mut parser = Parser {
        rest: text,
        values,
        depth: 0,
    };
    let found = parser.sum()?;
    (parser.peek().is_none() && found.is_finite()).then_some(found)
}

impl Parser<'_> {
    fn peek(&mut self) -> Option<char> {
        self.rest = self.rest.trim_start();
        self.rest.chars().next()
    }

    fn take(&mut self, wanted: char) -> bool {
        let found = self.peek() == Some(wanted);
        if found {
            self.rest = &self.rest[wanted.len_utf8()..];
        }
        found
    }

    fn word(&mut self, keep: impl Fn(char) -> bool) -> &str {
        let end = self.rest.find(|c| !keep(c)).unwrap_or(self.rest.len());
        let (word, rest) = self.rest.split_at(end);
        self.rest = rest;
        word
    }

    fn sum(&mut self) -> Option<f64> {
        self.depth += 1;
        if self.depth > DEEPEST {
            return None;
        }
        let mut total = self.product()?;
        loop {
            if self.take('+') {
                total += self.product()?;
            } else if self.take('-') {
                total -= self.product()?;
            } else {
                self.depth -= 1;
                return Some(total);
            }
        }
    }

    fn product(&mut self) -> Option<f64> {
        let mut total = self.power()?;
        loop {
            if self.take('*') {
                total *= self.power()?;
            } else if self.take('/') {
                total /= self.power()?;
            } else if self.take('%') {
                total %= self.power()?;
            } else {
                return Some(total);
            }
        }
    }

    fn power(&mut self) -> Option<f64> {
        let mut signs = 1.0;
        loop {
            if self.take('-') {
                signs = -signs;
            } else if !self.take('+') {
                break;
            }
        }
        let base = self.atom()?;
        if !self.take('^') {
            return Some(signs * base);
        }
        self.depth += 1;
        if self.depth > DEEPEST {
            return None;
        }
        let raised = self.power()?;
        self.depth -= 1;
        Some(signs * base.powf(raised))
    }

    fn atom(&mut self) -> Option<f64> {
        if self.take('(') {
            let inside = self.sum()?;
            return self.take(')').then_some(inside);
        }
        let first = self.peek()?;
        if first == '$' {
            self.rest = &self.rest[1..];
            return Some(self.values.value);
        }
        if first.is_ascii_digit() || first == '.' {
            return self.word(|c| c.is_ascii_digit() || c == '.').parse().ok();
        }
        let laid_out = self.take('#');
        let name = self
            .word(|c| c.is_ascii_alphanumeric() || c == '_')
            .to_owned();
        let [x, y, width, height] = if laid_out {
            self.values.place
        } else {
            self.values.now
        };
        match name.as_str() {
            "ppt_x" => Some(x),
            "ppt_y" => Some(y),
            "ppt_w" => Some(width),
            "ppt_h" => Some(height),
            "pi" => Some(std::f64::consts::PI),
            "e" => Some(std::f64::consts::E),
            _ => self.call(&name),
        }
    }

    fn call(&mut self, name: &str) -> Option<f64> {
        if !self.take('(') {
            return None;
        }
        let first = self.sum()?;
        let second = if self.take(',') {
            Some(self.sum()?)
        } else {
            None
        };
        if !self.take(')') {
            return None;
        }
        match (name, second) {
            ("min", Some(b)) => Some(first.min(b)),
            ("max", Some(b)) => Some(first.max(b)),
            (_, Some(_)) => None,
            ("sin", None) => Some(first.sin()),
            ("cos", None) => Some(first.cos()),
            ("tan", None) => Some(first.tan()),
            ("asin", None) => Some(first.asin()),
            ("acos", None) => Some(first.acos()),
            ("atan", None) => Some(first.atan()),
            ("sinh", None) => Some(first.sinh()),
            ("cosh", None) => Some(first.cosh()),
            ("tanh", None) => Some(first.tanh()),
            ("abs", None) => Some(first.abs()),
            ("sqrt", None) => Some(first.sqrt()),
            ("exp", None) => Some(first.exp()),
            ("ln", None) | ("log", None) => Some(first.ln()),
            ("floor", None) => Some(first.floor()),
            ("ceil", None) => Some(first.ceil()),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::{evaluate, Values};

    const VALUES: Values = Values {
        place: [0.5, 0.25, 0.2, 0.1],
        now: [0.5, 0.25, 0.2, 0.1],
        value: 0.2,
    };

    #[test]
    fn a_formula_reads_the_shape_and_the_value() {
        let close = |text: &str, expected: f64| {
            let found = evaluate(text, VALUES).expect(text);
            assert!((found - expected).abs() < 1e-9, "{text}: {found}");
        };
        close("1+#ppt_h/2", 1.05);
        close(
            "ppt_y-sin(pi*$)/3",
            0.25 - (std::f64::consts::PI * 0.2).sin() / 3.0,
        );
        close("#ppt_w*sin(2.5*pi*$)", 0.2);
        close("-ppt_x*2^2", -2.0);
        close("max(ppt_w, ppt_h)", 0.2);
    }

    #[test]
    fn a_hash_reads_the_shape_as_laid_out() {
        let moved = Values {
            now: [0.9, 0.25, 0.2, 0.1],
            ..VALUES
        };
        assert_eq!(evaluate("#ppt_x", moved), Some(0.5));
        assert_eq!(evaluate("ppt_x", moved), Some(0.9));
    }

    #[test]
    fn what_is_not_a_formula_has_no_value() {
        for text in [
            "visible",
            "1+",
            "(1",
            "1/0",
            &"(".repeat(10_000),
            &"2^".repeat(10_000),
        ] {
            assert_eq!(evaluate(text, VALUES), None);
        }
    }
}
