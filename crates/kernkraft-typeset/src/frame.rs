// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The box text stands in (`bodyPr`, ECMA-376-1 21.1.2.1.1) and how set
//! lines are arranged in it: insets, columns, anchoring, the direction of the
//! text and the box's turn.
//!
//! Lines are set in line space, where `x` runs along a line and `y` across
//! the lines; [`Transform`] takes a point of it to the box's own space, whose
//! origin is the box's top left corner.

use crate::line::{Line, TextLayout};
use crate::paragraph::Align;

/// The margins inside the box.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Insets {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
}

/// Where the text stands across its lines (`anchor`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Anchor {
    #[default]
    Top,
    Middle,
    Bottom,
}

/// `numCol`, `spcCol` and `rtlCol`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Columns {
    pub count: u16,
    pub spacing: f64,
    pub right_to_left: bool,
}

impl Default for Columns {
    fn default() -> Columns {
        Columns {
            count: 1,
            spacing: 0.0,
            right_to_left: false,
        }
    }
}

/// `vert` (`ST_TextVerticalType`, ECMA-376-1 20.1.10.83).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Direction {
    #[default]
    Horizontal,
    /// `vert`: lines turned a quarter clockwise, the next to the left.
    Vertical,
    /// `vert270`: turned a quarter anticlockwise, the next to the right.
    Vertical270,
    /// `eaVert`: as `vert`, with East Asian characters upright.
    EastAsianVertical,
    /// `mongolianVert`: as `eaVert`, with the next line to the right.
    MongolianVertical,
    /// `wordArtVert`: upright letters one above another, the next column to
    /// the right.
    Stacked,
    /// `wordArtVertRtl`: the next column to the left.
    StackedRightToLeft,
}

/// Which characters stand upright in a turned line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Upright {
    None,
    EastAsian,
    All,
}

impl Direction {
    pub(crate) fn upright(self) -> Upright {
        match self {
            Direction::Horizontal | Direction::Vertical | Direction::Vertical270 => Upright::None,
            Direction::EastAsianVertical | Direction::MongolianVertical => Upright::EastAsian,
            Direction::Stacked | Direction::StackedRightToLeft => Upright::All,
        }
    }

    pub(crate) fn turned(self) -> bool {
        self != Direction::Horizontal
    }

    /// Whether each line stands to the right of the one before it although
    /// the lines are turned clockwise.
    fn mirrored(self) -> bool {
        matches!(self, Direction::MongolianVertical | Direction::Stacked)
    }
}

/// What happens to text taller than its box (`vertOverflow`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Overflow {
    #[default]
    Show,
    Clip,
    /// Clipped, with an ellipsis after the last line that is shown.
    Ellipsis,
}

/// How text and box are fitted to each other (21.1.2.1.1 to 21.1.2.1.4).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Autofit {
    #[default]
    None,
    /// `normAutofit`: text at `font_scale` percent of its size, with
    /// `line_reduction` taken from each percentage line spacing.
    Shrink {
        font_scale: f64,
        line_reduction: f64,
    },
    /// `spAutoFit`: the box takes the height its text needs.
    Grow,
}

/// The box text is set in. Lengths are in points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    pub width: f64,
    pub height: f64,
    pub insets: Insets,
    pub anchor: Anchor,
    /// Centres the block of text along its lines (`anchorCtr`).
    pub anchor_centre: bool,
    pub columns: Columns,
    /// Whether lines end at the box's edge (`wrap="square"`).
    pub wrap: bool,
    pub direction: Direction,
    /// The turn of the text inside its box, clockwise in degrees (`rot`).
    pub rotation: f64,
    pub overflow: Overflow,
    pub autofit: Autofit,
}

impl Frame {
    /// A box of this size with no insets, its text wrapped from the top left.
    pub fn new(width: f64, height: f64) -> Frame {
        Frame {
            width,
            height,
            insets: Insets::default(),
            anchor: Anchor::Top,
            anchor_centre: false,
            columns: Columns::default(),
            wrap: true,
            direction: Direction::Horizontal,
            rotation: 0.0,
            overflow: Overflow::Show,
            autofit: Autofit::None,
        }
    }

    /// The room inside the insets along the lines and across them.
    pub(crate) fn room(&self) -> (f64, f64) {
        let width = self.width - self.insets.left - self.insets.right;
        let height = self.height - self.insets.top - self.insets.bottom;
        if self.direction.turned() {
            (height, width)
        } else {
            (width, height)
        }
    }

    pub(crate) fn column_count(&self) -> u16 {
        if self.wrap {
            self.columns.count.max(1)
        } else {
            1
        }
    }

    pub(crate) fn column_width(&self) -> f64 {
        let count = f64::from(self.column_count());
        (self.room().0 - (count - 1.0) * self.columns.spacing) / count
    }

    /// From line space to the box's space.
    fn transform(&self) -> Transform {
        let insets = self.insets;
        let width = self.width - insets.left - insets.right;
        let height = self.height - insets.top - insets.bottom;
        let placed = match self.direction {
            Direction::Horizontal => Transform {
                x0: insets.left,
                y0: insets.top,
                ..Transform::default()
            },
            Direction::Vertical270 => Transform {
                xx: 0.0,
                xy: 1.0,
                x0: insets.left,
                yx: -1.0,
                yy: 0.0,
                y0: insets.top + height,
            },
            _ => Transform {
                xx: 0.0,
                xy: -1.0,
                x0: insets.left + width,
                yx: 1.0,
                yy: 0.0,
                y0: insets.top,
            },
        };
        if self.rotation == 0.0 {
            placed
        } else {
            placed.turned(self.rotation, (self.width / 2.0, self.height / 2.0))
        }
    }
}

/// An affine map: `x' = xx x + xy y + x0`, `y' = yx x + yy y + y0`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transform {
    pub xx: f64,
    pub xy: f64,
    pub x0: f64,
    pub yx: f64,
    pub yy: f64,
    pub y0: f64,
}

impl Default for Transform {
    fn default() -> Transform {
        Transform {
            xx: 1.0,
            xy: 0.0,
            x0: 0.0,
            yx: 0.0,
            yy: 1.0,
            y0: 0.0,
        }
    }
}

impl Transform {
    pub fn apply(&self, (x, y): (f64, f64)) -> (f64, f64) {
        (
            self.xx * x + self.xy * y + self.x0,
            self.yx * x + self.yy * y + self.y0,
        )
    }

    /// The point [`Transform::apply`] takes to `point`. Every transform of a
    /// frame is a turn and a move, so its linear part undoes as its
    /// transpose.
    pub fn undo(&self, (x, y): (f64, f64)) -> (f64, f64) {
        let (x, y) = (x - self.x0, y - self.y0);
        (self.xx * x + self.yx * y, self.xy * x + self.yy * y)
    }

    /// This, then turned `degrees` clockwise about `centre`.
    fn turned(self, degrees: f64, centre: (f64, f64)) -> Transform {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let turn = |x: f64, y: f64| (cos * x - sin * y, sin * x + cos * y);
        let (xx, yx) = turn(self.xx, self.yx);
        let (xy, yy) = turn(self.xy, self.yy);
        let (x0, y0) = turn(self.x0 - centre.0, self.y0 - centre.1);
        Transform {
            xx,
            xy,
            x0: x0 + centre.0,
            yx,
            yy,
            y0: y0 + centre.1,
        }
    }
}

/// Moves line `index` of `set`, with its glyphs and picture.
fn shift(set: &mut TextLayout, index: usize, dx: f64, dy: f64) {
    let Some(line) = set.lines.get_mut(index) else {
        return;
    };
    line.rect.x += dx;
    line.rect.y += dy;
    line.baseline += dy;
    line.column = line.column.start + dx..line.column.end + dx;
    for cell in &mut line.cells {
        cell.x0 += dx;
        cell.x1 += dx;
    }
    for glyph in &mut set.glyphs[line.glyphs.clone()] {
        glyph.x += dx;
        glyph.y += dy;
        if let Some((x, y)) = &mut glyph.turn_about {
            *x += dx;
            *y += dy;
        }
    }
    for picture in set.pictures.iter_mut().filter(|p| p.line == index) {
        picture.rect.x += dx;
        picture.rect.y += dy;
    }
    for object in set.objects.iter_mut().filter(|o| o.line == index) {
        object.x += dx;
        object.y += dy;
    }
}

/// Arranges lines set one below another, in one column's width, in the
/// frame's columns and at its anchor. `aligns` is each paragraph's
/// alignment.
pub(crate) fn arrange(set: &mut TextLayout, frame: &Frame, aligns: &[Align]) {
    let (along, across) = frame.room();
    let count = frame.column_count();
    let width = if frame.wrap {
        frame.column_width()
    } else {
        set.width
    };
    let step = width + frame.columns.spacing;
    let mut column = 0;
    let mut top = 0.0;
    let mut height: f64 = 0.0;
    let mut held = 0;
    for index in 0..set.lines.len() {
        let rect = set.lines[index].rect;
        if held > 0 && column + 1 < count && rect.y + rect.height - top > across {
            column += 1;
            top = rect.y;
            held = 0;
        }
        held += 1;
        height = height.max(rect.y + rect.height - top);
        let place = if frame.columns.right_to_left {
            count - 1 - column
        } else {
            column
        };
        set.lines[index].column = 0.0..width;
        shift(set, index, f64::from(place) * step, -top);
    }
    // Text set without wrapping is as wide as its longest line, and hangs out
    // of the box on the side its alignment leaves.
    if !frame.wrap {
        for index in 0..set.lines.len() {
            let factor = match aligns.get(set.lines[index].paragraph) {
                Some(Align::Center) => 0.5,
                Some(Align::Right) => 1.0,
                _ => 0.0,
            };
            shift(set, index, factor * (along - width), 0.0);
        }
    }
    set.height = height;
    let down = match frame.anchor {
        Anchor::Top => 0.0,
        Anchor::Middle => (across - height) / 2.0,
        Anchor::Bottom => across - height,
    };
    let right = if frame.anchor_centre {
        let ends = |line: &Line| (line.rect.x, line.rect.x + line.rect.width);
        let (start, end) = set
            .lines
            .iter()
            .map(ends)
            .fold((f64::MAX, f64::MIN), |(a, b), (x, y)| (a.min(x), b.max(y)));
        (along - (end - start)) / 2.0 - start
    } else {
        0.0
    };
    for index in 0..set.lines.len() {
        let rect = set.lines[index].rect;
        let dy = if frame.direction.mirrored() {
            across - 2.0 * rect.y - rect.height - down
        } else {
            down
        };
        shift(set, index, right, dy);
    }
    set.to_box = frame.transform();
}
