// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! A slide's controls as a macro sees them: by name from the slide's own
//! module, as members of the slide and among its shapes, with the properties
//! MSForms gives a label, a text box and a command button.

use kernkraft_pptx::{ControlChange, ControlKind, ObjectOp, Op, SlideControl, SlideId};

use crate::host::{HostError, HostValue};

use super::{args, not_found, out_of_range, DeckHost, Desk, Ref};

/// PowerPoint names a slide's module `Slide` and its id less this.
const MODULE_ID_BASE: u32 = 255;

/// The slide whose module is called `module`, where the name is a slide's.
pub(crate) fn module_slide(module: &str) -> Option<SlideId> {
    let number: u32 = module
        .to_ascii_lowercase()
        .strip_prefix("slide")?
        .parse()
        .ok()?;
    number.checked_add(MODULE_ID_BASE).map(SlideId)
}

/// An `OLE_COLOR`, whose system colours read as negative.
fn colour(value: u32) -> HostValue {
    HostValue::Long(value as i32)
}

fn colour_given(value: &HostValue) -> Result<u32, HostError> {
    Ok(args::integer(value)? as u32)
}

impl<D: Desk> DeckHost<'_, D> {
    /// The control of `slide` called `name`, `None` where it has none.
    pub(super) fn control_named(
        &mut self,
        slide: SlideId,
        name: &str,
    ) -> Result<Option<HostValue>, HostError> {
        if !self.slide_ids()?.contains(&slide) {
            return Ok(None);
        }
        let found = self
            .read(|deck| deck.deck_mut().controls(slide))?
            .into_iter()
            .find(|c| c.name.eq_ignore_ascii_case(name));
        found
            .map(|c| self.object(Ref::Control(slide, c.shape, c.kind)))
            .transpose()
    }

    fn held(&mut self, slide: SlideId, shape: u32) -> Result<SlideControl, HostError> {
        self.read(|deck| deck.deck_mut().controls(slide))?
            .into_iter()
            .find(|c| c.shape == shape)
            .ok_or_else(|| not_found("Control"))
    }

    pub(super) fn control_member(
        &mut self,
        slide: SlideId,
        shape: u32,
        member: &str,
    ) -> Result<HostValue, HostError> {
        let control = self.held(slide, shape)?;
        let kind = control.kind;
        Ok(match (kind, member) {
            (_, "name") => HostValue::String(control.name),
            (ControlKind::Label | ControlKind::CommandButton, "caption") => {
                HostValue::String(control.caption)
            }
            (ControlKind::Label, "") => HostValue::String(control.caption),
            (ControlKind::TextBox, "text" | "value" | "") => HostValue::String(control.text),
            // A button is never held down between clicks.
            (ControlKind::CommandButton, "value" | "") => HostValue::Boolean(false),
            (_, "forecolor") => colour(control.fore_colour),
            (_, "backcolor") => colour(control.back_colour),
            // `Shapes("name").OLEFormat.Object` is the control itself.
            (_, "oleformat" | "object") => self.object(Ref::Control(slide, shape, kind))?,
            _ => return Err(HostError::no_member()),
        })
    }

    pub(super) fn set_control(
        &mut self,
        slide: SlideId,
        shape: u32,
        kind: ControlKind,
        member: &str,
        value: HostValue,
    ) -> Result<(), HostError> {
        let mut change = ControlChange::default();
        match (kind, member) {
            (ControlKind::Label | ControlKind::CommandButton, "caption")
            | (ControlKind::Label, "") => change.caption = Some(args::text(&value)?),
            (ControlKind::TextBox, "text" | "value" | "") => {
                change.text = Some(args::text(&value)?);
            }
            (_, "forecolor") => change.fore_colour = Some(colour_given(&value)?),
            (_, "backcolor") => change.back_colour = Some(colour_given(&value)?),
            (ControlKind::CommandButton, "value" | "") => {
                // Writing `True` clicks a button in PowerPoint, which a run
                // does not do from here.
                if args::truth(&value)? {
                    return Err(out_of_range("Value"));
                }
                return Ok(());
            }
            _ => return Err(HostError::no_member()),
        }
        self.apply(Op::Object {
            slide,
            op: ObjectOp::SetControl { shape, change },
        })?;
        Ok(())
    }
}
