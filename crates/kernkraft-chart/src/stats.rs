// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Trendlines (21.2.2.211) and error bars (21.2.2.55): least-squares fits
//! and the spread of a series.

use kernkraft_scene::{Path, Rgba};

use crate::canvas::{Canvas, BOTTOM};
use crate::format;
use crate::model::*;
use crate::ChartError;

/// The pieces a curved trendline is drawn in.
const PIECES: u32 = 64;
/// Half the width of an error bar's cap.
const CAP: f64 = 3.0;
/// The highest order of a polynomial trendline (`ST_Order`, 21.2.3.29).
const MOST_ORDER: u32 = 6;

fn mean(values: &[f64]) -> f64 {
    values.iter().sum::<f64>() / values.len().max(1) as f64
}

/// The sample standard deviation.
fn deviation(values: &[f64]) -> f64 {
    if values.len() < 2 {
        return 0.0;
    }
    let m = mean(values);
    let sum: f64 = values.iter().map(|v| (v - m) * (v - m)).sum();
    (sum / (values.len() - 1) as f64).sqrt()
}

/// What the error bars of a series take from all its values, worked out once
/// for the series: for each point it would take the square of their number.
#[derive(Debug, Clone, Copy)]
pub struct Spread {
    deviation: f64,
    count: usize,
}

impl Spread {
    pub fn of(values: &[Option<f64>]) -> Spread {
        let known: Vec<f64> = values.iter().copied().flatten().collect();
        Spread {
            deviation: deviation(&known),
            count: known.len(),
        }
    }
}

/// How far the bar of one point reaches below and above it.
pub fn error(bars: &ErrorBars, spread: Spread, index: usize, value: f64) -> (f64, f64) {
    let both = match &bars.amount {
        ErrorAmount::Fixed(v) => (*v, *v),
        ErrorAmount::Percent(p) => {
            let v = value.abs() * p / 100.0;
            (v, v)
        }
        ErrorAmount::Deviations(n) => {
            let v = spread.deviation * n;
            (v, v)
        }
        ErrorAmount::StandardError => {
            let v = spread.deviation / (spread.count.max(1) as f64).sqrt();
            (v, v)
        }
        ErrorAmount::Custom { plus, minus } => {
            let at = |list: &[Option<f64>]| list.get(index).copied().flatten().unwrap_or(0.0);
            (at(minus), at(plus))
        }
    };
    (
        if bars.minus { both.0 } else { 0.0 },
        if bars.plus { both.1 } else { 0.0 },
    )
}

/// Solves the normal equations of a polynomial fit by elimination.
fn polynomial(points: &[(f64, f64)], order: usize, fixed: Option<f64>) -> Option<Vec<f64>> {
    let first = usize::from(fixed.is_some());
    let n = order + 1 - first;
    let mut m = vec![vec![0.0; n + 1]; n];
    for &(x, y) in points {
        let y = y - fixed.unwrap_or(0.0);
        for (r, row) in m.iter_mut().enumerate() {
            for (c, cell) in row.iter_mut().take(n).enumerate() {
                // At most twice the highest order.
                *cell += x.powi((r + c + 2 * first) as i32);
            }
            row[n] += y * x.powi((r + first) as i32);
        }
    }
    for col in 0..n {
        let pivot = (col..n).max_by(|&a, &b| m[a][col].abs().total_cmp(&m[b][col].abs()))?;
        m.swap(col, pivot);
        if m[col][col].abs() < 1e-12 {
            return None;
        }
        for r in 0..n {
            if r != col {
                let factor = m[r][col] / m[col][col];
                let from = m[col].clone();
                for (cell, taken) in m[r].iter_mut().zip(from).skip(col) {
                    *cell -= factor * taken;
                }
            }
        }
    }
    let mut out: Vec<f64> = fixed.into_iter().collect();
    out.extend((0..n).map(|i| m[i][n] / m[i][i]));
    Some(out)
}

/// A fitted curve: its values, its equation and how much of the data's
/// spread it explains.
pub struct Fit {
    curve: Box<dyn Fn(f64) -> f64>,
    pub equation: String,
    pub r_squared: f64,
}

impl Fit {
    pub fn at(&self, x: f64) -> f64 {
        (self.curve)(x)
    }
}

fn term(v: f64) -> String {
    format::general((v * 10_000.0).round() / 10_000.0)
}

fn signed(v: f64) -> String {
    if v < 0.0 {
        format!("- {}", term(-v))
    } else {
        format!("+ {}", term(v))
    }
}

pub fn fit(kind: TrendKind, points: &[(f64, f64)], intercept: Option<f64>) -> Option<Fit> {
    let usable: Vec<(f64, f64)> = points
        .iter()
        .copied()
        .filter(|&(x, y)| match kind {
            TrendKind::Exponential => y > 0.0,
            TrendKind::Logarithmic => x > 0.0,
            TrendKind::Power => x > 0.0 && y > 0.0,
            _ => true,
        })
        .collect();
    if usable.len() < 2 {
        return None;
    }
    // Each kind is a straight line or a polynomial in other variables.
    let (line, order): (Vec<(f64, f64)>, usize) = match kind {
        TrendKind::Exponential => (usable.iter().map(|&(x, y)| (x, y.ln())).collect(), 1),
        TrendKind::Logarithmic => (usable.iter().map(|&(x, y)| (x.ln(), y)).collect(), 1),
        TrendKind::Power => (usable.iter().map(|&(x, y)| (x.ln(), y.ln())).collect(), 1),
        TrendKind::Polynomial(n) => (usable.clone(), n.clamp(2, MOST_ORDER) as usize),
        _ => (usable.clone(), 1),
    };
    let fixed = match kind {
        TrendKind::Linear | TrendKind::Polynomial(_) => intercept,
        TrendKind::Exponential => intercept.filter(|&v| v > 0.0).map(f64::ln),
        _ => None,
    };
    let c = polynomial(&line, order.min(usable.len() - 1), fixed)?;
    let observed: Vec<f64> = line.iter().map(|p| p.1).collect();
    let m = mean(&observed);
    let total: f64 = observed.iter().map(|y| (y - m) * (y - m)).sum();
    let left: f64 = line
        .iter()
        .map(|&(x, y)| {
            let fitted = c.iter().rev().fold(0.0, |sum, &k| sum * x + k);
            (y - fitted) * (y - fitted)
        })
        .sum();
    let r_squared = if total > 0.0 { 1.0 - left / total } else { 1.0 };
    let (a, b) = (c[0], c.get(1).copied().unwrap_or(0.0));
    let (curve, equation): (Box<dyn Fn(f64) -> f64>, String) = match kind {
        TrendKind::Exponential => (
            Box::new(move |x| (a + b * x).exp()),
            format!("y = {}e^({}x)", term(a.exp()), term(b)),
        ),
        TrendKind::Logarithmic => (
            Box::new(move |x: f64| a + b * x.max(f64::MIN_POSITIVE).ln()),
            format!("y = {}ln(x) {}", term(b), signed(a)),
        ),
        TrendKind::Power => (
            Box::new(move |x: f64| a.exp() * x.max(0.0).powf(b)),
            format!("y = {}x^{}", term(a.exp()), term(b)),
        ),
        _ => {
            let mut equation = "y =".to_owned();
            for (power, &k) in c.iter().enumerate().rev() {
                let x = match power {
                    0 => String::new(),
                    1 => "x".to_owned(),
                    p => format!("x^{p}"),
                };
                if equation.len() == 3 {
                    equation.push_str(&format!(" {}{x}", term(k)));
                } else {
                    equation.push_str(&format!(" {}{x}", signed(k)));
                }
            }
            let c = c.clone();
            (
                Box::new(move |x| c.iter().rev().fold(0.0, |sum, &k| sum * x + k)),
                equation,
            )
        }
    };
    Some(Fit {
        curve,
        equation,
        r_squared,
    })
}

/// The trendlines and error bars of one series whose points stand at
/// `points`. `place` puts an x value (or a point's number, from 1) and a
/// value on the page.
pub fn decorate(
    canvas: &mut Canvas<'_>,
    model: &Model,
    series: &Series,
    points: &[Option<(f64, f64)>],
    place: impl Fn(f64, f64) -> (f64, f64),
) -> Result<(), ChartError> {
    let colour = canvas.accent(series.index);
    let xs: Vec<f64> = if series.x_values.iter().any(Option::is_some) {
        series
            .x_values
            .iter()
            .map(|x| x.unwrap_or(f64::NAN))
            .collect()
    } else {
        (1..=series.values.len()).map(|i| i as f64).collect()
    };
    let (x_spread, spread) = (Spread::of(&series.x_values), Spread::of(&series.values));
    for bars in &series.error_bars {
        for (i, point) in points.iter().enumerate() {
            let (Some(at), Some(Some(value))) = (point, series.values.get(i)) else {
                continue;
            };
            let x = xs.get(i).copied().unwrap_or(0.0);
            let (from, to) = if bars.along_x {
                let (minus, plus) = error(bars, x_spread, i, x);
                (place(x - minus, *value), place(x + plus, *value))
            } else {
                let (minus, plus) = error(bars, spread, i, *value);
                (place(x, value - minus), place(x, value + plus))
            };
            // The place along the other axis is the point's own.
            let (from, to) = if bars.along_x {
                ((from.0, at.1), (to.0, at.1))
            } else {
                ((at.0, from.1), (at.0, to.1))
            };
            let black = Some((Rgba::opaque(89, 89, 89), 0.75));
            canvas.segment(from, to, &bars.format, black)?;
            if bars.cap {
                let across = if bars.along_x { (0.0, CAP) } else { (CAP, 0.0) };
                for end in [from, to] {
                    canvas.segment(
                        (end.0 - across.0, end.1 - across.1),
                        (end.0 + across.0, end.1 + across.1),
                        &bars.format,
                        black,
                    )?;
                }
            }
        }
    }
    for trend in &series.trendlines {
        let data: Vec<(f64, f64)> = xs
            .iter()
            .zip(&series.values)
            .filter_map(|(&x, y)| Some((x, (*y)?)).filter(|p| p.0.is_finite()))
            .collect();
        let mut path = Path::new();
        let mut end = None;
        let mut words = Vec::new();
        if let TrendKind::MovingAverage(period) = trend.kind {
            let period = (period as usize).max(2);
            for (i, window) in data.windows(period).enumerate() {
                let value = window.iter().map(|p| p.1).sum::<f64>() / period as f64;
                let at = place(window[period - 1].0, value);
                if i == 0 {
                    path.move_to(at);
                } else {
                    path.line_to(at);
                }
            }
        } else {
            let Some(fit) = fit(trend.kind, &data, trend.intercept) else {
                canvas.report("a trendline with too few points");
                continue;
            };
            let low = data.iter().map(|p| p.0).fold(f64::INFINITY, f64::min) - trend.backward;
            let high = data.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max) + trend.forward;
            for step in 0..=PIECES {
                let x = low + (high - low) * f64::from(step) / f64::from(PIECES);
                let at = place(x, fit.at(x));
                if step == 0 {
                    path.move_to(at);
                } else {
                    path.line_to(at);
                }
                end = Some(at);
            }
            if trend.show_equation {
                words.push(fit.equation.clone());
            }
            if trend.show_r_squared {
                words.push(format!("R\u{b2} = {}", term(fit.r_squared)));
            }
        }
        canvas.stroke(&path, &trend.format, Some((colour, 1.5)))?;
        if let Some(end) = end.filter(|_| !words.is_empty()) {
            let look = model.look.clone();
            canvas.write(&words.join("\n"), &look, (end.0, end.1 - 4.0), BOTTOM, 0.0)?;
        }
    }
    Ok(())
}
