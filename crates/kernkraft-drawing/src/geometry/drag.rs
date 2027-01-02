// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Dragging an adjustment handle (ECMA-376 Part 1, 20.1.9.1 and 20.1.9.2).

use std::borrow::Cow;

use super::{
    adjustment_values, outline, Adjustments, Axis, Geometry, Guide, Handle, Outline, Size,
};
use crate::DrawingError;

/// How many times both values are sought in turn: the second can move the
/// limits of the first, and a polar handle's radius and angle meet in two.
const PASSES: usize = 4;
/// How many values are tried across a range before it is narrowed.
const SAMPLES: i64 = 64;
/// The doublings away from the present value that are tried as well, which
/// finds a short stretch that a very wide range's samples step over.
const DOUBLINGS: u32 = 31;
/// Distances in points that differ by less than this are the same place.
const SAME_PLACE: f64 = 1.0e-9;

/// The adjustments that change when the handle numbered `handle` is dragged to
/// `to`, in points from the box's top left corner: each value is the one within
/// the handle's limits that puts the handle nearest to `to`, and of equally
/// near values the one closest to the present value.
pub fn drag_handle(
    geometry: &Geometry,
    size: Size,
    adjust: &Adjustments,
    handle: usize,
    to: (f64, f64),
) -> Result<Vec<(String, i64)>, DrawingError> {
    let found = |set: &Adjustments| -> Result<Handle, DrawingError> {
        let Outline { mut handles, .. } = outline(geometry, size, set)?;
        if handle < handles.len() {
            Ok(handles.swap_remove(handle))
        } else {
            Err(DrawingError::NoHandle(handle))
        }
    };
    let start = adjustment_values(geometry, adjust)?;
    let mut values = start.clone();
    let mut set = adjust.clone();
    for _ in 0..PASSES {
        let mut moved = false;
        for second in [false, true] {
            let now = found(&set)?;
            let axis: Option<Axis> = if second { now.second } else { now.first };
            let Some(axis) = axis else {
                continue;
            };
            let Some(at) = values.iter().position(|(name, _)| *name == axis.adjustment) else {
                continue;
            };
            let present = values[at].1;
            let best = nearest(&axis, present, |value| {
                let mut tried = set.clone();
                tried.set(&axis.adjustment, value);
                let (x, y) = found(&tried)?.at;
                Ok((x - to.0).hypot(y - to.1))
            })?;
            if best != present {
                set.set(&axis.adjustment, best);
                values[at].1 = best;
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }
    // A handle that moves nothing still has to be there.
    found(&set)?;
    Ok(values
        .into_iter()
        .zip(start)
        .filter(|(new, old)| new != old)
        .map(|(new, _)| new)
        .collect())
}

/// The whole value within the ends of `axis` whose `distance` is least.
fn nearest(
    axis: &Axis,
    present: i64,
    distance: impl Fn(i64) -> Result<f64, DrawingError>,
) -> Result<i64, DrawingError> {
    // Ends worked out from guides can come in either order. The casts keep
    // within `i64`, far past the 32 bits an adjustment is written in.
    let low = axis.min.min(axis.max).ceil() as i64;
    let high = axis.min.max(axis.max).floor() as i64;
    if low >= high {
        return Ok(present);
    }
    let mut best = (present.clamp(low, high), f64::INFINITY);
    let consider = |value: i64, best: &mut (i64, f64)| -> Result<(), DrawingError> {
        let off = distance(value)?;
        let closer = off < best.1 - SAME_PLACE;
        let as_close = off <= best.1 + SAME_PLACE;
        if closer || (as_close && value.abs_diff(present) < best.0.abs_diff(present)) {
            *best = (value, off.min(best.1));
        }
        Ok(())
    };
    consider(best.0, &mut best)?;
    for doubling in 0..DOUBLINGS {
        for value in [present - (1 << doubling), present + (1 << doubling)] {
            if (low..=high).contains(&value) {
                consider(value, &mut best)?;
            }
        }
    }
    let (mut from, mut to) = (low, high);
    loop {
        let step = ((to - from) / SAMPLES).max(1);
        let mut value = from;
        while value < to {
            consider(value, &mut best)?;
            value += step;
        }
        consider(to, &mut best)?;
        if step == 1 {
            return Ok(best.0);
        }
        from = (best.0 - step).max(low);
        to = (best.0 + step).min(high);
    }
}

impl Adjustments {
    /// Sets the adjustment `name` to `value`.
    fn set(&mut self, name: &str, value: i64) {
        let formula = Cow::Owned(format!("val {value}"));
        match self.0.iter_mut().find(|a| a.name == name) {
            Some(one) => one.formula = formula,
            None => self.0.push(Guide {
                name: Cow::Owned(name.to_owned()),
                formula,
            }),
        }
    }
}
