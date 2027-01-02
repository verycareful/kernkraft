// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The state of a slide show: which slide, how far through its animations,
//! and where each key and click leads. The app draws and keeps the time; the
//! show says what to draw.

mod actions;

use crate::{Deck, Fired, Origin, PptxError, ShowState, SlideId, Timeline};

pub use actions::Refusal;
use actions::Return;
pub(crate) use actions::{action, text_links, Action};

/// A screen blanked by the presenter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Blank {
    Black,
    White,
}

/// How a show begins.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ShowStart {
    /// The slide to begin on, else the first shown.
    pub from: Option<SlideId>,
    /// The custom show to play, by its id.
    pub custom: Option<u32>,
    /// Whether a presenter view stands beside the show.
    pub presenter: bool,
}

/// What a key or click did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShowMove {
    /// Nothing changed.
    Stay,
    /// The slide's animations went a step on or back.
    Step,
    /// A clicked shape started or continued a sequence of its own.
    Fired,
    /// The show is on another slide. The slide's transition plays when
    /// `forward`; going back shows it as it ended.
    Slide {
        from: Option<SlideId>,
        to: SlideId,
        forward: bool,
    },
    /// The black screen after the last slide.
    End,
    /// The show is over.
    Exit,
    /// An address to open, if the user agrees.
    Url(String),
    /// A click on media, to play or pause it.
    Media(u32),
    /// The screen blanked, or shown again.
    Blank(Option<Blank>),
    /// A link the show does not follow.
    Refused(Refusal),
    /// A click on a control of the slide, which does not move the show: what
    /// runs for it is a macro the host looks up.
    Control(u32),
}

/// Where a jumped show goes back to.
struct Back {
    to: SlideId,
    /// The order it played in before.
    order: Vec<SlideId>,
    until: Until,
}

enum Until {
    /// The end of a custom show.
    End,
    /// Leaving the slide jumped to, or its section.
    Leaving(Vec<SlideId>),
}

/// A slide show under way.
pub struct Show {
    /// The slides it plays, in their order.
    order: Vec<SlideId>,
    /// `None` on the black screen after the last slide.
    current: Option<SlideId>,
    state: ShowState,
    timeline: Option<Timeline>,
    blank: Option<Blank>,
    viewed: Vec<SlideId>,
    back: Vec<Back>,
    endless: bool,
    kiosk: bool,
    timings: bool,
    presenter: bool,
}

/// How far into a slide an arrival stands.
#[derive(Clone, Copy, PartialEq)]
enum Arrive {
    Start,
    /// All its animations run, as when going back.
    End,
}

impl Show {
    /// A show of `deck`, and the move that puts its first slide up.
    pub fn start(deck: &mut Deck, start: ShowStart) -> Result<(Show, ShowMove), PptxError> {
        let properties = actions::properties(deck)?;
        let all: Vec<SlideId> = deck.slides().map(|s| s.id).collect();
        let order = match start.custom {
            Some(id) => actions::custom_show(deck, id).ok_or(PptxError::NoCustomShow(id))?,
            None => properties.shown.clone().unwrap_or(all),
        };
        let mut show = Show {
            order,
            current: None,
            state: ShowState::default(),
            timeline: None,
            blank: None,
            viewed: Vec::new(),
            back: Vec::new(),
            endless: properties.endless,
            kiosk: properties.kiosk,
            timings: properties.timings,
            presenter: start.presenter,
        };
        let first = match start.from {
            Some(id) => Some(id),
            None => show.first_from(deck, 0),
        };
        let done = match first {
            Some(id) => show.arrive(deck, id, Arrive::Start)?,
            None => ShowMove::End,
        };
        Ok((show, done))
    }

    /// The slide on screen, or none on the black screen at the end.
    pub fn slide(&self) -> Option<SlideId> {
        self.current
    }

    /// How far through the slide's animations the show is. The app sets the
    /// time each fired sequence has run.
    pub fn state(&self) -> &ShowState {
        &self.state
    }

    /// The animations of the slide on screen.
    pub fn timeline(&self) -> Option<&Timeline> {
        self.timeline.as_ref()
    }

    pub fn blanked(&self) -> Option<Blank> {
        self.blank
    }

    pub fn is_presenter(&self) -> bool {
        self.presenter
    }

    pub fn is_kiosk(&self) -> bool {
        self.kiosk
    }

    /// The slide `next` would arrive at once the animations are through, for
    /// a presenter view.
    pub fn following(&self, deck: &Deck) -> Option<SlideId> {
        let current = self.current?;
        match self.back.last() {
            Some(back) if self.leaves_return(deck, current) => Some(back.to),
            _ => self.after(deck, current),
        }
    }

    /// Milliseconds after which the slide moves on by itself, where the show
    /// uses its timings. The app then calls [`Show::next`].
    pub fn advance_after(&self, deck: &Deck) -> Result<Option<f64>, PptxError> {
        match self.current {
            Some(id) if self.timings => Ok(deck.transition(id)?.after),
            _ => Ok(None),
        }
    }

    fn hidden(deck: &Deck, id: SlideId) -> bool {
        deck.slides().any(|s| s.id == id && s.hidden)
    }

    /// The first slide shown at or after `index` in the order.
    fn first_from(&self, deck: &Deck, index: usize) -> Option<SlideId> {
        self.order
            .iter()
            .skip(index)
            .copied()
            .find(|&id| !Self::hidden(deck, id))
    }

    /// Where `current` stands: in the order played, else in the deck's own,
    /// as after a jump outside a custom show.
    fn place(&self, deck: &Deck, current: SlideId) -> (Vec<SlideId>, usize) {
        match self.order.iter().position(|&id| id == current) {
            Some(at) => (self.order.clone(), at),
            None => {
                let all: Vec<SlideId> = deck.slides().map(|s| s.id).collect();
                let at = all
                    .iter()
                    .position(|&id| id == current)
                    .unwrap_or(all.len());
                (all, at)
            }
        }
    }

    fn after(&self, deck: &Deck, current: SlideId) -> Option<SlideId> {
        let (order, at) = self.place(deck, current);
        order
            .into_iter()
            .skip(at + 1)
            .find(|&id| !Self::hidden(deck, id))
            .or_else(|| self.endless.then(|| self.first_from(deck, 0)).flatten())
    }

    fn before(&self, deck: &Deck, current: SlideId) -> Option<SlideId> {
        let (order, at) = self.place(deck, current);
        order
            .into_iter()
            .take(at)
            .rev()
            .find(|&id| !Self::hidden(deck, id))
    }

    /// Whether moving on from `current` goes back to where the show jumped
    /// from.
    fn leaves_return(&self, deck: &Deck, current: SlideId) -> bool {
        match self.back.last().map(|b| &b.until) {
            Some(Until::End) => {
                let (order, at) = self.place(deck, current);
                order.iter().skip(at + 1).all(|&id| Self::hidden(deck, id))
            }
            Some(Until::Leaving(slides)) => self
                .after(deck, current)
                .is_none_or(|next| !slides.contains(&next)),
            None => false,
        }
    }

    fn arrive(&mut self, deck: &mut Deck, id: SlideId, at: Arrive) -> Result<ShowMove, PptxError> {
        let timeline = deck.timeline(id)?;
        let from = self.current;
        if let Some(from) = from.filter(|&f| f != id) {
            self.viewed.push(from);
        }
        self.state = ShowState {
            step: match at {
                Arrive::Start => 0,
                Arrive::End => timeline.clicks(),
            },
            fired: Vec::new(),
        };
        self.timeline = Some(timeline);
        self.current = Some(id);
        Ok(ShowMove::Slide {
            from,
            to: id,
            forward: at == Arrive::Start,
        })
    }

    fn end(&mut self) -> ShowMove {
        if let Some(from) = self.current.take() {
            self.viewed.push(from);
        }
        self.state = ShowState::default();
        self.timeline = None;
        self.back.clear();
        ShowMove::End
    }

    /// Whether the key or click only brought the screen back.
    fn unblank(&mut self) -> bool {
        self.blank.take().is_some()
    }

    /// Blanks the screen, or shows it again where it is already so blanked.
    pub fn blank(&mut self, to: Blank) -> ShowMove {
        self.blank = (self.blank != Some(to)).then_some(to);
        ShowMove::Blank(self.blank)
    }

    /// The next animation, else the next slide, else the end.
    pub fn next(&mut self, deck: &mut Deck) -> Result<ShowMove, PptxError> {
        if self.unblank() {
            return Ok(ShowMove::Blank(None));
        }
        let Some(current) = self.current else {
            return Ok(ShowMove::Exit);
        };
        if self
            .timeline
            .as_ref()
            .is_some_and(|t| self.state.step < t.clicks())
        {
            self.state.step += 1;
            return Ok(ShowMove::Step);
        }
        self.leave(deck, current)
    }

    /// Moves off `current`, whatever of its animations is left.
    fn leave(&mut self, deck: &mut Deck, current: SlideId) -> Result<ShowMove, PptxError> {
        if self.leaves_return(deck, current) {
            if let Some(back) = self.back.pop() {
                self.order = back.order;
                return self.arrive(deck, back.to, Arrive::End);
            }
        }
        match self.after(deck, current) {
            Some(id) => self.arrive(deck, id, Arrive::Start),
            None => Ok(self.end()),
        }
    }

    /// The animation before, else the slide before as it ended.
    pub fn previous(&mut self, deck: &mut Deck) -> Result<ShowMove, PptxError> {
        if self.unblank() {
            return Ok(ShowMove::Blank(None));
        }
        let Some(current) = self.current else {
            let last = self
                .order
                .iter()
                .rev()
                .copied()
                .find(|&id| !Self::hidden(deck, id));
            return match last {
                Some(id) => self.arrive(deck, id, Arrive::End),
                None => Ok(ShowMove::Stay),
            };
        };
        if self.state.step > 0 {
            self.state.step -= 1;
            self.state.fired.clear();
            return Ok(ShowMove::Step);
        }
        match self.before(deck, current) {
            Some(id) => self.arrive(deck, id, Arrive::End),
            None => Ok(ShowMove::Stay),
        }
    }

    /// Shows the slide `id`, hidden or not.
    pub fn go_to(&mut self, deck: &mut Deck, id: SlideId) -> Result<ShowMove, PptxError> {
        deck.position(id)?;
        self.blank = None;
        // A jump by hand leaves whatever was to be returned to.
        self.back.clear();
        self.arrive(deck, id, Arrive::Start)
    }

    fn jump(
        &mut self,
        deck: &mut Deck,
        order: Option<Vec<SlideId>>,
        to: Option<SlideId>,
        until: Option<Until>,
    ) -> Result<ShowMove, PptxError> {
        let Some(to) = to else {
            return Ok(ShowMove::Refused(Refusal::Unknown));
        };
        if let (Some(until), Some(current)) = (until, self.current) {
            self.back.push(Back {
                to: current,
                order: self.order.clone(),
                until,
            });
        }
        if let Some(order) = order {
            self.order = order;
        }
        self.arrive(deck, to, Arrive::Start)
    }

    /// A click on the shape `shape` of the slide, or of its layout or master,
    /// at the point `at` of the slide in points. A click on no action moves
    /// the show on.
    pub fn click(
        &mut self,
        deck: &mut Deck,
        origin: Origin,
        shape: u32,
        at: Option<(f64, f64)>,
    ) -> Result<ShowMove, PptxError> {
        if self.unblank() {
            return Ok(ShowMove::Blank(None));
        }
        let Some(current) = self.current else {
            return Ok(ShowMove::Exit);
        };
        if origin == Origin::Slide && deck.controls(current)?.iter().any(|c| c.shape == shape) {
            return Ok(ShowMove::Control(shape));
        }
        if let Some(action) = actions::action(deck, current, origin, shape, at)? {
            return self.act(deck, shape, action);
        }
        if origin == Origin::Slide {
            if let Some(timeline) = &self.timeline {
                let trigger = timeline.triggers().iter().position(|&(s, _)| s == shape);
                if let Some(sequence) = trigger {
                    return Ok(self.fire(sequence));
                }
            }
        }
        self.click_through(deck)
    }

    /// A click on no shape.
    pub fn click_through(&mut self, deck: &mut Deck) -> Result<ShowMove, PptxError> {
        if self.unblank() {
            return Ok(ShowMove::Blank(None));
        }
        let Some(current) = self.current else {
            return Ok(ShowMove::Exit);
        };
        let pending = self
            .timeline
            .as_ref()
            .is_some_and(|t| self.state.step < t.clicks());
        // A kiosk moves by its buttons and timings alone, and a slide may
        // refuse a click as the way off it.
        if self.kiosk || (!pending && !deck.transition(current)?.on_click) {
            return Ok(ShowMove::Stay);
        }
        self.next(deck)
    }

    fn fire(&mut self, sequence: usize) -> ShowMove {
        match self.state.fired.iter_mut().find(|f| f.sequence == sequence) {
            Some(fired) => {
                fired.clicks += 1;
                fired.ms = 0.0;
            }
            None => self.state.fired.push(Fired {
                sequence,
                clicks: 1,
                ms: 0.0,
            }),
        }
        ShowMove::Fired
    }

    fn act(&mut self, deck: &mut Deck, shape: u32, action: Action) -> Result<ShowMove, PptxError> {
        let Some(current) = self.current else {
            return Ok(ShowMove::Stay);
        };
        match action {
            Action::Next => self.leave(deck, current),
            Action::Previous => match self.before(deck, current) {
                Some(id) => self.arrive(deck, id, Arrive::Start),
                None => Ok(ShowMove::Stay),
            },
            Action::First => {
                let first = self.first_from(deck, 0);
                self.jump(deck, None, first, None)
            }
            Action::Last => {
                let last = self
                    .order
                    .iter()
                    .rev()
                    .copied()
                    .find(|&id| !Self::hidden(deck, id));
                self.jump(deck, None, last, None)
            }
            Action::LastViewed => match self.viewed.last().copied() {
                Some(id) => self.jump(deck, None, Some(id), None),
                None => Ok(ShowMove::Stay),
            },
            Action::End => Ok(self.end()),
            Action::Slide(id) => self.jump(deck, None, Some(id), None),
            Action::CustomShow { id, returns } => {
                let order = actions::custom_show(deck, id);
                let first = order
                    .as_ref()
                    .and_then(|o| o.iter().copied().find(|&s| !Self::hidden(deck, s)));
                let until = returns.then_some(Until::End);
                self.jump(deck, order, first, until)
            }
            Action::Zoom { slide, returns } => {
                let until = match returns {
                    Return::Never => None,
                    Return::AfterSlide => Some(Until::Leaving(vec![slide])),
                    Return::AfterSection(slides) => Some(Until::Leaving(slides)),
                };
                self.jump(deck, None, Some(slide), until)
            }
            Action::Url(url) => Ok(ShowMove::Url(url)),
            Action::Media => Ok(ShowMove::Media(shape)),
            Action::Refused(why) => Ok(ShowMove::Refused(why)),
        }
    }
}
