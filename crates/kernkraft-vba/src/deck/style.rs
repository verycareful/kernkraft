// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Fills, lines and colours. VBA's RGB numbers hold red in the low byte and
//! blue in the high one; the deck's colours are the other way round.

use kernkraft_pptx::{
    Cells, ColourChoice, FillDetails, LineDetails, NewFill, NewLine, ObjectOp, Op, Paint, TableOp,
};

use crate::host::{HostArg, HostError, HostValue};

use super::args::{self, single, tri};
use super::constants::{DASHES, THEME_COLOURS};
use super::{out_of_range, DeckHost, Desk, Layer, Painted, Place, Ref};

/// What a shape that has no colour of its own to tell answers, white.
const NO_COLOUR: u32 = 0x00FF_FFFF;
/// The accent PowerPoint fills a new shape with.
const DEFAULT_FILL: &str = "accent1";

/// VBA's colour number for `0xRRGGBB`, and back.
fn swapped(rgb: u32) -> u32 {
    let [_, r, g, b] = rgb.to_be_bytes();
    u32::from_be_bytes([0, b, g, r])
}

fn rgb_of(value: &HostValue) -> Result<u32, HostError> {
    let number = args::integer(value)?;
    u32::try_from(number)
        .ok()
        .filter(|&n| n <= 0x00FF_FFFF)
        .map(swapped)
        .ok_or_else(|| out_of_range(format!("colour {number}")))
}

/// The theme colour and transparency of a solid paint as they are written
/// again, or its plain colour.
fn choice(colour: &kernkraft_pptx::ColourDetails) -> (ColourChoice, f64) {
    let choice = match colour.theme {
        Some(theme) => ColourChoice::Theme(theme.to_owned()),
        None => ColourChoice::Rgb(colour.rgb),
    };
    (choice, colour.transparency)
}

/// The colour a paint shows first: its own, its first stop or its pattern's.
fn shown(paint: &Paint, layer: Layer) -> Option<&kernkraft_pptx::ColourDetails> {
    match (paint, layer) {
        (Paint::Solid { colour }, Layer::Fore) => Some(colour),
        (Paint::Gradient { stops, .. }, Layer::Fore) => stops.first().map(|s| &s.colour),
        (Paint::Gradient { stops, .. }, Layer::Back) => stops.last().map(|s| &s.colour),
        (Paint::Pattern { foreground, .. }, Layer::Fore) => Some(foreground),
        (Paint::Pattern { background, .. }, Layer::Back) => Some(background),
        _ => None,
    }
}

/// The fill `paint` becomes when the colour of `layer` is set to `colour`,
/// or `None` where the fill has no such colour. A gradient is not made anew:
/// see [`ObjectOp::SetGradientColour`].
fn recoloured(paint: &Paint, colour: ColourChoice, layer: Layer) -> Option<NewFill> {
    match paint {
        Paint::Gradient { .. } | Paint::Pattern { .. } => None,
        _ if layer == Layer::Fore => Some(NewFill::Solid {
            colour,
            transparency: match paint {
                Paint::Solid { colour } => colour.transparency,
                _ => 0.0,
            },
        }),
        _ => None,
    }
}

impl<D: Desk> DeckHost<'_, D> {
    fn fill_details(&mut self, place: Place) -> Result<FillDetails, HostError> {
        if place.cell.is_some() {
            return Err(out_of_range("reading a cell's fill"));
        }
        self.details(place.slide, place.shape)?
            .fill
            .ok_or_else(|| out_of_range("the fill of a shape without one"))
    }

    fn line_details(&mut self, place: Place) -> Result<LineDetails, HostError> {
        self.details(place.slide, place.shape)?
            .line
            .ok_or_else(|| out_of_range("the line of a shape without one"))
    }

    /// Gives the shape, or the cell, `fill`.
    fn paint_fill(&mut self, place: Place, fill: NewFill) -> Result<(), HostError> {
        let op = match place.cell {
            Some((row, column)) => ObjectOp::Table {
                shape: place.shape,
                op: TableOp::SetCellFill {
                    cells: Cells {
                        row,
                        column,
                        rows: 1,
                        columns: 1,
                    },
                    fill,
                },
            },
            None => ObjectOp::SetFill {
                shapes: vec![place.shape],
                fill,
            },
        };
        self.apply_to_fill(place, op)
    }

    fn apply_to_fill(&mut self, place: Place, op: ObjectOp) -> Result<(), HostError> {
        self.apply(Op::Object {
            slide: place.slide,
            op,
        })?;
        Ok(())
    }

    fn stroke(&mut self, place: Place, line: NewLine) -> Result<(), HostError> {
        self.apply(Op::Object {
            slide: place.slide,
            op: ObjectOp::SetLine {
                shapes: vec![place.shape],
                line,
            },
        })?;
        Ok(())
    }

    fn default_fill() -> NewFill {
        NewFill::Solid {
            colour: ColourChoice::Theme(DEFAULT_FILL.to_owned()),
            transparency: 0.0,
        }
    }

    pub(super) fn fill_member(
        &mut self,
        place: Place,
        member: &str,
        _args: &[HostArg],
    ) -> Result<HostValue, HostError> {
        Ok(match member {
            "forecolor" => self.object(Ref::Colour(Painted::Fill(place, Layer::Fore)))?,
            "backcolor" => self.object(Ref::Colour(Painted::Fill(place, Layer::Back)))?,
            "visible" => tri(self.fill_details(place)?.paint != Paint::None),
            "transparency" => {
                let fill = self.fill_details(place)?;
                single(shown(&fill.paint, Layer::Fore).map_or(0.0, |c| c.transparency))
            }
            "solid" => {
                let fill = if place.cell.is_some() {
                    Self::default_fill()
                } else {
                    let now = self.fill_details(place)?;
                    match shown(&now.paint, Layer::Fore) {
                        Some(colour) => {
                            let (colour, transparency) = choice(colour);
                            NewFill::Solid {
                                colour,
                                transparency,
                            }
                        }
                        None => Self::default_fill(),
                    }
                };
                self.paint_fill(place, fill)?;
                HostValue::Empty
            }
            _ => return Err(HostError::no_member()),
        })
    }

    pub(super) fn set_fill(
        &mut self,
        place: Place,
        member: &str,
        value: HostValue,
    ) -> Result<(), HostError> {
        match member {
            "visible" => {
                if !args::truth(&value)? {
                    return self.paint_fill(place, NewFill::None);
                }
                if self.fill_details(place)?.paint != Paint::None {
                    return Ok(());
                }
                self.paint_fill(place, NewFill::Inherited)?;
                if self.fill_details(place)?.paint == Paint::None {
                    self.paint_fill(place, Self::default_fill())?;
                }
                Ok(())
            }
            "transparency" => {
                let transparency = args::number(&value)?;
                let now = self.fill_details(place)?;
                let Paint::Solid { colour } = now.paint else {
                    return Err(out_of_range("transparency on a fill that is not solid"));
                };
                let (colour, _) = choice(&colour);
                self.paint_fill(
                    place,
                    NewFill::Solid {
                        colour,
                        transparency,
                    },
                )
            }
            "forecolor" => self.set_colour(Painted::Fill(place, Layer::Fore), "rgb", value),
            "backcolor" => self.set_colour(Painted::Fill(place, Layer::Back), "rgb", value),
            _ => Err(HostError::no_member()),
        }
    }

    pub(super) fn line_member(
        &mut self,
        place: Place,
        member: &str,
    ) -> Result<HostValue, HostError> {
        Ok(match member {
            "forecolor" => self.object(Ref::Colour(Painted::Line(place)))?,
            "visible" => tri(self.line_details(place)?.paint != Paint::None),
            "weight" => single(self.line_details(place)?.width),
            "transparency" => {
                let line = self.line_details(place)?;
                single(shown(&line.paint, Layer::Fore).map_or(0.0, |c| c.transparency))
            }
            "dashstyle" => {
                let line = self.line_details(place)?;
                HostValue::Long(
                    DASHES
                        .iter()
                        .find(|(_, _, dash)| *dash == line.dash)
                        .map(|(_, value, _)| *value)
                        .ok_or_else(|| out_of_range("a dash style VBA has no name for"))?,
                )
            }
            _ => return Err(HostError::no_member()),
        })
    }

    pub(super) fn set_line(
        &mut self,
        place: Place,
        member: &str,
        value: HostValue,
    ) -> Result<(), HostError> {
        let mut line = NewLine::default();
        match member {
            "forecolor" => return self.set_colour(Painted::Line(place), "rgb", value),
            "visible" => {
                if !args::truth(&value)? {
                    line.fill = Some(NewFill::None);
                } else if self.line_details(place)?.paint == Paint::None {
                    line.fill = Some(Self::default_fill());
                } else {
                    return Ok(());
                }
            }
            "weight" => line.width = Some(args::number(&value)?),
            "dashstyle" => {
                let wanted = args::integer(&value)?;
                let dash = DASHES
                    .iter()
                    .find(|(_, v, _)| *v == wanted)
                    .map(|(_, _, dash)| (*dash).to_owned())
                    .ok_or_else(|| out_of_range(wanted))?;
                line.dash = Some(dash);
            }
            "transparency" => {
                let transparency = args::number(&value)?;
                let now = self.line_details(place)?;
                let Paint::Solid { colour } = now.paint else {
                    return Err(out_of_range("transparency on a line that is not solid"));
                };
                let (colour, _) = choice(&colour);
                line.fill = Some(NewFill::Solid {
                    colour,
                    transparency,
                });
            }
            _ => return Err(HostError::no_member()),
        }
        self.stroke(place, line)
    }

    /// The colour as `0xRRGGBB` and its theme name, as it is painted.
    fn painted(&mut self, painted: Painted) -> Result<(u32, Option<&'static str>), HostError> {
        let colour = match painted {
            Painted::Text(place, span) => return self.text_colour_of(place, span),
            Painted::Fill(place, layer) => {
                let fill = self.fill_details(place)?;
                shown(&fill.paint, layer).map(|c| (c.rgb, c.theme))
            }
            Painted::Line(place) => {
                let line = self.line_details(place)?;
                shown(&line.paint, Layer::Fore).map(|c| (c.rgb, c.theme))
            }
        };
        Ok(colour.unwrap_or((NO_COLOUR, None)))
    }

    pub(super) fn colour_member(
        &mut self,
        painted: Painted,
        member: &str,
    ) -> Result<HostValue, HostError> {
        match member {
            "rgb" | "" => {
                let (rgb, _) = self.painted(painted)?;
                // At most 24 bits.
                Ok(HostValue::Long(swapped(rgb) as i32))
            }
            "objectthemecolor" => {
                let (_, theme) = self.painted(painted)?;
                Ok(Self::theme_index(theme))
            }
            _ => Err(HostError::no_member()),
        }
    }

    pub(super) fn set_colour(
        &mut self,
        painted: Painted,
        member: &str,
        value: HostValue,
    ) -> Result<(), HostError> {
        let colour = match member {
            "rgb" | "" => ColourChoice::Rgb(rgb_of(&value)?),
            "objectthemecolor" => {
                let wanted = args::integer(&value)?;
                let theme = THEME_COLOURS
                    .iter()
                    .find(|(_, index, _)| *index == wanted)
                    .map(|(_, _, theme)| (*theme).to_owned())
                    .ok_or_else(|| out_of_range(wanted))?;
                ColourChoice::Theme(theme)
            }
            _ => return Err(HostError::no_member()),
        };
        match painted {
            Painted::Text(place, span) => self.colour_text(place, span, colour),
            Painted::Line(place) => self.stroke(
                place,
                NewLine {
                    fill: Some(NewFill::Solid {
                        colour,
                        transparency: 0.0,
                    }),
                    ..NewLine::default()
                },
            ),
            Painted::Fill(place, layer) => {
                let fill = if place.cell.is_some() {
                    match layer {
                        Layer::Fore => Some(NewFill::Solid {
                            colour,
                            transparency: 0.0,
                        }),
                        Layer::Back => None,
                    }
                } else {
                    let now = self.fill_details(place)?;
                    // One end of a gradient is changed where it stands.
                    if matches!(now.paint, Paint::Gradient { .. }) {
                        return self.apply_to_fill(
                            place,
                            ObjectOp::SetGradientColour {
                                shapes: vec![place.shape],
                                last: layer == Layer::Back,
                                colour,
                            },
                        );
                    }
                    recoloured(&now.paint, colour, layer)
                };
                let fill = fill.ok_or_else(|| out_of_range("that colour of this fill"))?;
                self.paint_fill(place, fill)
            }
        }
    }
}
