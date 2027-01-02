// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The application, the presentation and its slides.

use kernkraft_pptx::{Op, SlideId, SlideOp};

use crate::host::{HostArg, HostError, HostValue};

use super::args::{self, long, single, tri};
use super::constants::SLIDE_LAYOUTS;
use super::{not_found, out_of_range, DeckHost, Desk, Ref};

impl<D: Desk> DeckHost<'_, D> {
    pub(super) fn application_member(
        &mut self,
        what: Ref,
        member: &str,
        args: &[HostArg],
    ) -> Result<HostValue, HostError> {
        match (what, member) {
            (Ref::Application, "activepresentation") => self.object(Ref::Presentation),
            (Ref::Application, "activewindow") => self.object(Ref::Window),
            (Ref::Application, "presentations") => self.collection(Ref::Presentations, args),
            (Ref::Application, "slideshowwindows") => self.collection(Ref::ShowWindows, args),
            // A macro reaches only the deck it is in.
            (Ref::Presentations, "open" | "add" | "open2007") => {
                Err(HostError::Refused(member.to_owned()))
            }
            (Ref::Presentations, "count") => Ok(HostValue::Long(1)),
            (Ref::Presentations, "item" | "") => match args::one(args, "index")? {
                HostValue::String(name) if !name.eq_ignore_ascii_case(&self.desk.file_name()) => {
                    Err(not_found(name))
                }
                HostValue::String(_) => self.object(Ref::Presentation),
                other => match args::integer(&other)? {
                    1 => self.object(Ref::Presentation),
                    n => Err(not_found(n)),
                },
            },
            (Ref::Presentation, "slides") => self.collection(Ref::Slides, args),
            (Ref::Presentation, "name") => Ok(HostValue::String(self.desk.file_name())),
            (Ref::Presentation, "pagesetup") => self.object(Ref::PageSetup),
            (Ref::Presentation, "slideshowwindow") => self.show_window(),
            _ => Err(HostError::no_member()),
        }
    }

    pub(super) fn slide_ids(&mut self) -> Result<Vec<SlideId>, HostError> {
        self.read(|deck| Ok(deck.deck().slides().map(|s| s.id).collect()))
    }

    /// The slide's place in the deck, from 1.
    pub(super) fn slide_number(&mut self, slide: SlideId) -> Result<usize, HostError> {
        self.slide_ids()?
            .iter()
            .position(|&id| id == slide)
            .map(|at| at + 1)
            .ok_or_else(|| not_found(slide.0))
    }

    /// The slide numbered `number`, from 1.
    pub(super) fn slide_at(&mut self, number: &HostValue) -> Result<SlideId, HostError> {
        let number = args::integer(number)?;
        let ids = self.slide_ids()?;
        usize::try_from(number)
            .ok()
            .and_then(|n| n.checked_sub(1))
            .and_then(|at| ids.get(at))
            .copied()
            .ok_or_else(|| not_found(number))
    }

    fn slide_hidden(&mut self, slide: SlideId) -> Result<bool, HostError> {
        self.read(|deck| {
            Ok(deck
                .deck()
                .slides()
                .find(|s| s.id == slide)
                .map(|s| s.hidden))
        })?
        .ok_or_else(|| not_found(slide.0))
    }

    pub(super) fn slide_member(
        &mut self,
        what: Ref,
        member: &str,
        args: &[HostArg],
    ) -> Result<HostValue, HostError> {
        match (what, member) {
            (Ref::PageSetup, "slidewidth") => {
                Ok(single(self.read(|deck| Ok(deck.deck().size().0))?))
            }
            (Ref::PageSetup, "slideheight") => {
                Ok(single(self.read(|deck| Ok(deck.deck().size().1))?))
            }
            (Ref::Slides, "count") => Ok(long(self.slide_ids()?.len())),
            (Ref::Slides, "item" | "") => {
                let slide = self.slide_at(&args::one(args, "index")?)?;
                self.object(Ref::Slide(slide))
            }
            (Ref::Slides, "findbyslideid") => {
                let wanted = args::integer(&args::one(args, "slideid")?)?;
                let slide = self
                    .slide_ids()?
                    .into_iter()
                    .find(|id| i64::from(id.0) == i64::from(wanted))
                    .ok_or_else(|| not_found(wanted))?;
                self.object(Ref::Slide(slide))
            }
            (Ref::Slides, "add") => self.add_slide(args),
            (Ref::Slide(slide), "shapes") => self.collection(Ref::Shapes(slide), args),
            (Ref::Slide(slide), "slideindex" | "slidenumber") => {
                Ok(long(self.slide_number(slide)?))
            }
            (Ref::Slide(slide), "slideid") => {
                self.slide_number(slide)?;
                Ok(HostValue::Long(
                    i32::try_from(slide.0).map_err(|_| out_of_range(slide.0))?,
                ))
            }
            (Ref::Slide(slide), "slideshowtransition") => self.object(Ref::Transition(slide)),
            (Ref::Slide(slide), "delete") => {
                self.apply(Op::Slides(SlideOp::Delete {
                    slides: vec![slide],
                }))?;
                Ok(HostValue::Empty)
            }
            (Ref::Slide(slide), "duplicate") => {
                let after = self.slide_number(slide)?;
                self.apply(Op::Slides(SlideOp::Duplicate {
                    slides: vec![slide],
                }))?;
                // The copy stands after the slide it was made from.
                let copy = self.slide_at(&long(after + 1))?;
                self.object(Ref::Slide(copy))
            }
            (Ref::Slide(slide), "moveto") => {
                let to = args::index(&args::one(args, "topos")?)?;
                if to > self.slide_ids()?.len() {
                    return Err(out_of_range(to));
                }
                self.apply(Op::Slides(SlideOp::Move {
                    slides: vec![slide],
                    to: to - 1,
                }))?;
                Ok(HostValue::Empty)
            }
            (Ref::Transition(slide), "hidden") => Ok(tri(self.slide_hidden(slide)?)),
            // `Me.Label1` in a slide's module.
            (Ref::Slide(slide), name) => self
                .control_named(slide, name)?
                .ok_or_else(HostError::no_member),
            _ => Err(HostError::no_member()),
        }
    }

    fn add_slide(&mut self, args: &[HostArg]) -> Result<HostValue, HostError> {
        let [index, layout] = args::bind(args, ["index", "layout"])?;
        let index = args::index(&args::required(index)?)?;
        let layout = args::integer(&args::required(layout)?)?;
        let count = self.slide_ids()?.len();
        if index > count + 1 {
            return Err(out_of_range(index));
        }
        let kinds = SLIDE_LAYOUTS
            .iter()
            .find(|(_, value, _)| *value == layout)
            .map(|(_, _, kinds)| *kinds)
            .ok_or_else(|| out_of_range(layout))?;
        let layouts = self.read(|deck| deck.deck().layouts())?;
        let layout = kinds
            .iter()
            .find_map(|kind| layouts.iter().find(|l| l.kind == *kind))
            .ok_or_else(|| out_of_range(format!("layout {layout}, which this deck lacks,")))?
            .id
            .clone();
        self.apply(Op::Slides(SlideOp::Add {
            at: index - 1,
            layout,
        }))?;
        let slide = self.slide_at(&long(index))?;
        self.object(Ref::Slide(slide))
    }

    pub(super) fn set_transition(
        &mut self,
        slide: SlideId,
        member: &str,
        value: HostValue,
    ) -> Result<(), HostError> {
        match member {
            "hidden" => {
                let hidden = args::truth(&value)?;
                self.apply(Op::Slides(SlideOp::Hide {
                    slides: vec![slide],
                    hidden,
                }))?;
                Ok(())
            }
            _ => Err(HostError::no_member()),
        }
    }
}
