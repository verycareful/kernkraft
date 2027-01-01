// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Changing what a control holds. Its stored form is written as a new part,
//! which the part naming its class is pointed at, so that undo finds the old
//! one; saving drops whichever nothing names.

use kernkraft_opc::Target;

use super::{Changed, Drafts, EditSession};
use crate::controls::{self, ControlChange, BINARY_TYPE};
use crate::{Deck, PptxError, SlideId};

impl EditSession {
    pub(super) fn set_control(
        &mut self,
        drafts: &mut Drafts,
        changed: &mut Changed,
        slide: SlideId,
        shape: u32,
        change: &ControlChange,
    ) -> Result<(), PptxError> {
        let page = self.drafted(drafts, slide)?.clone();
        let placed = self
            .deck
            .control_source()
            .controls(&page)
            .into_iter()
            .find(|c| c.picture.id == shape)
            .ok_or(PptxError::NoShape(shape))?;
        let Some(control) = placed.control else {
            return Err(PptxError::Unsupported(
                "changing a control that is shown by its picture".to_owned(),
            ));
        };
        if !drafts.parts.contains_key(&placed.part) {
            let before = self.deck.part(&placed.part)?;
            let draft = (*before).clone();
            drafts.parts.insert(placed.part.clone(), (before, draft));
        }
        let Some((_, held)) = drafts.parts.get_mut(&placed.part) else {
            return Err(PptxError::BadPosition);
        };
        let stored = held
            .target(&placed.relationship)
            .ok_or(PptxError::BadPosition)?
            .clone();
        let bytes = self.deck.package.part(&stored)?.into_owned();
        let limits = &self.deck.options.limits;
        let written = controls::changed(control.kind, bytes.clone(), change, limits)?;
        if written == bytes {
            return Ok(());
        }
        let name =
            self.deck
                .add_part_in("/ppt/activeX/", "activeX", &written, "bin", BINARY_TYPE)?;
        for relationship in &mut held.rels {
            if relationship.id == placed.relationship {
                relationship.target = Target::Part(name.clone());
            }
        }
        changed.layer(slide, Deck::layer_of(shape));
        Ok(())
    }
}
