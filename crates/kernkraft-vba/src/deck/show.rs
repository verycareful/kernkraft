// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The editing window and the running slide show.

use crate::host::{HostArg, HostError, HostValue};

use super::args::{self, long};
use super::{error, not_found, DeckHost, Desk, Navigate, Ref, ShowStand, FAILED};

impl<D: Desk> DeckHost<'_, D> {
    fn running(&mut self) -> Result<ShowStand, HostError> {
        self.desk
            .show()
            .ok_or_else(|| error(FAILED, "There is no slide show window"))
    }

    pub(super) fn show_window(&mut self) -> Result<HostValue, HostError> {
        self.running()?;
        self.object(Ref::ShowWindow)
    }

    pub(super) fn show_member(
        &mut self,
        what: Ref,
        member: &str,
        args: &[HostArg],
    ) -> Result<HostValue, HostError> {
        Ok(match (what, member) {
            (Ref::Window, "view") => self.object(Ref::WindowView)?,
            (Ref::WindowView, "slide") => {
                let slide = self
                    .desk
                    .window_slide()
                    .ok_or_else(|| error(FAILED, "The window shows no slide"))?;
                self.object(Ref::Slide(slide))?
            }
            (Ref::ShowWindows, "count") => long(usize::from(self.desk.show().is_some())),
            (Ref::ShowWindows, "item" | "") => {
                let at = args::index(&args::one(args, "index")?)?;
                if at != 1 {
                    return Err(not_found(at));
                }
                self.show_window()?
            }
            (Ref::ShowWindow, "view") => {
                self.running()?;
                self.object(Ref::ShowView)?
            }
            (Ref::ShowWindow, "presentation") => self.object(Ref::Presentation)?,
            (Ref::ShowView, "slide") => {
                let slide = self
                    .running()?
                    .slide
                    .ok_or_else(|| error(FAILED, "The show is past its last slide"))?;
                self.object(Ref::Slide(slide))?
            }
            (Ref::ShowView, "currentshowposition") => long(self.running()?.position),
            (Ref::ShowView, "gotoslide") => {
                let [index, _reset] = args::bind(args, ["index", "resetslide"])?;
                let slide = self.slide_at(&args::required(index)?)?;
                self.move_show(Navigate::To(slide))?
            }
            (Ref::ShowView, "next") => self.move_show(Navigate::Next)?,
            (Ref::ShowView, "previous") => self.move_show(Navigate::Previous)?,
            (Ref::ShowView, "first") => self.move_show(Navigate::First)?,
            (Ref::ShowView, "last") => self.move_show(Navigate::Last)?,
            (Ref::ShowView, "exit") => self.move_show(Navigate::Exit)?,
            _ => return Err(HostError::no_member()),
        })
    }

    fn move_show(&mut self, to: Navigate) -> Result<HostValue, HostError> {
        self.running()?;
        self.desk.navigate(to)?;
        Ok(HostValue::Empty)
    }
}
