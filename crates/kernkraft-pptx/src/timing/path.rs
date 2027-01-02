// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)
//! Motion paths (ECMA-376 Part 1, 19.5): `M`, `L`, `C`, `Z` and `E`, in
//! fractions of the slide from where the shape stands. A small letter is
//! relative to the last point. A shape moves along one at a steady speed.

/// Straight pieces each curve is cut into: enough that the cut path stays
/// within a pixel of the curve across a 4K screen.
const PIECES: u32 = 64;

/// The most numbers read from one path, so that a hostile file cannot make
/// an enormous one.
const MOST_NUMBERS: usize = 60_000;

/// The point of `path` a fraction `at` along its length, with lengths
/// measured on a slide of `slide` points.
pub fn point(path: &str, at: f64, slide: (f64, f64)) -> (f64, f64) {
    let lines = lines(path);
    let length =
        |a: (f64, f64), b: (f64, f64)| ((b.0 - a.0) * slide.0).hypot((b.1 - a.1) * slide.1);
    let total: f64 = lines.iter().map(|&(a, b)| length(a, b)).sum();
    let mut left = total * at.clamp(0.0, 1.0);
    for &(a, b) in &lines {
        let piece = length(a, b);
        if piece > 0.0 && left <= piece {
            let along = left / piece;
            return (a.0 + (b.0 - a.0) * along, a.1 + (b.1 - a.1) * along);
        }
        left -= piece;
    }
    lines.last().map_or((0.0, 0.0), |&(_, b)| b)
}

type Line = ((f64, f64), (f64, f64));

/// The path as the straight lines drawn; moves between them take no time.
fn lines(path: &str) -> Vec<Line> {
    let mut lines = Vec::new();
    let (mut at, mut start) = ((0.0, 0.0), (0.0, 0.0));
    let mut command = 'M';
    let mut numbers = Vec::new();
    let words = path
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter(|w| !w.is_empty())
        .take(MOST_NUMBERS);
    for word in words {
        let mut letters = word.chars();
        if let (Some(letter), None) = (letters.next(), letters.next()) {
            if letter.is_ascii_alphabetic() {
                command = letter;
                numbers.clear();
                if letter.eq_ignore_ascii_case(&'Z') {
                    lines.push((at, start));
                    at = start;
                }
                continue;
            }
        }
        let Some(number) = word.parse::<f64>().ok().filter(|n| n.is_finite()) else {
            continue;
        };
        numbers.push(number);
        let wanted = if command.eq_ignore_ascii_case(&'C') {
            6
        } else {
            2
        };
        if numbers.len() < wanted {
            continue;
        }
        let base = if command.is_ascii_lowercase() {
            at
        } else {
            (0.0, 0.0)
        };
        let points: Vec<(f64, f64)> = numbers
            .chunks(2)
            .map(|p| (base.0 + p[0], base.1 + p[1]))
            .collect();
        numbers.clear();
        match command.to_ascii_uppercase() {
            'M' => {
                at = points[0];
                start = at;
            }
            'L' => {
                lines.push((at, points[0]));
                at = points[0];
            }
            'C' => {
                let curve = [at, points[0], points[1], points[2]];
                for step in 1..=PIECES {
                    let next = bezier(curve, f64::from(step) / f64::from(PIECES));
                    lines.push((at, next));
                    at = next;
                }
            }
            _ => {}
        }
    }
    lines
}

fn bezier(p: [(f64, f64); 4], t: f64) -> (f64, f64) {
    let u = 1.0 - t;
    let weights = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
    p.iter().zip(weights).fold((0.0, 0.0), |sum, (point, w)| {
        (sum.0 + point.0 * w, sum.1 + point.1 * w)
    })
}

#[cfg(test)]
mod tests {
    use super::point;

    #[test]
    fn small_letters_move_from_the_last_point_and_z_closes() {
        let square = "M 0 0 l 0.1 0 l 0 0.1 l -0.1 0 z";
        let (x, y) = point(square, 0.625, (100.0, 100.0));
        assert!((x - 0.05).abs() < 1e-9 && (y - 0.1).abs() < 1e-9, "{x} {y}");
        assert_eq!(point(square, 1.0, (100.0, 100.0)), (0.0, 0.0));
    }

    #[test]
    fn a_curve_with_even_handles_is_a_line() {
        let (x, _) = point("M 0 0 C 0.1 0 0.2 0 0.3 0 E", 0.5, (100.0, 100.0));
        assert!((x - 0.15).abs() < 1e-3, "{x}");
    }
}
