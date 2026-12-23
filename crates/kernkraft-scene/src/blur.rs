// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A blur whose work for a pixel does not grow with its radius: three box
//! averages in a row along each axis, which come close to a Gaussian.

/// Blurs a `width` wide picture in place, so that no pixel spreads further
/// than `reach` pixels. Beyond the picture's edges there is nothing.
pub(crate) fn blur(pixels: &mut [[f32; 4]], width: usize, reach: usize) {
    if reach == 0 || width == 0 || pixels.is_empty() {
        return;
    }
    let height = pixels.len() / width;
    // The reach is shared by the three boxes, so that together they spread
    // exactly that far.
    let radii = [reach.div_ceil(3), (reach + 1) / 3, reach / 3];
    let mut line = Vec::new();
    for radius in radii.into_iter().filter(|&r| r > 0) {
        for row in 0..height {
            average(pixels, row * width, 1, width, radius, &mut line);
        }
        for column in 0..width {
            average(pixels, column, width, height, radius, &mut line);
        }
    }
}

/// Replaces each of `count` pixels, `step` apart from `first`, by the mean of
/// those within `radius` of it, with a running sum.
fn average(
    pixels: &mut [[f32; 4]],
    first: usize,
    step: usize,
    count: usize,
    radius: usize,
    line: &mut Vec<[f32; 4]>,
) {
    line.clear();
    line.extend((0..count).map(|i| pixels[first + i * step]));
    // In f64, so that adding and taking away along a long line does not drift.
    let mut sum = [0.0f64; 4];
    let size = (2 * radius + 1) as f64;
    for value in line.iter().take(radius) {
        for (total, &v) in sum.iter_mut().zip(value) {
            *total += f64::from(v);
        }
    }
    for i in 0..count {
        if let Some(entering) = line.get(i + radius) {
            for (total, &v) in sum.iter_mut().zip(entering) {
                *total += f64::from(v);
            }
        }
        if i > radius {
            for (total, &v) in sum.iter_mut().zip(&line[i - radius - 1]) {
                *total -= f64::from(v);
            }
        }
        pixels[first + i * step] = sum.map(|total| (total / size).max(0.0) as f32);
    }
}
