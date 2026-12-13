// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! The structure tree of a page whose forms an edit copies: ISO
//! 32000-1:2008, 14.7.4.2 (Table 324: marked-content references), 14.7.2
//! (Table 323: `Pg`) and 14.7.4.4 (`StructParents`).
//!
//! A marked-content reference names a sequence in a form XObject by the
//! form object (`Stm`) and the `MCID`. An edit writes the text of a form
//! into a copy of it and of every form on the way to it, so each reference
//! of the edited page to one of those forms is pointed at its copy. The
//! references of other pages keep the form, which those pages still
//! invoke. A copy keeps the form's `StructParents`, so the parent tree maps
//! its sequences to the same elements.
//!
//! A reference names the form, not the invocation of it: when the edited
//! page invokes a form more than once, its references cannot be told apart
//! by invocation, and the edit is refused. So is one whose reference names
//! no page, which cannot be told apart from the references of other pages,
//! or that is written in no indirect object, which cannot be written again
//! alone.

use std::collections::{HashMap, HashSet};

use crate::doc::Document;
use crate::edit_text::collect::FormUse;
use crate::edit_text::EditBlocker;
use crate::pages::rewrite::{reference_object, Rewriter};
use crate::syntax::{Name, ObjectId, Value};
use crate::text::structure::{
    form_references, kid_kind, page_of, FormReference, Kid, K_KEY, STM_KEY,
};
use crate::PdfError;

/// The references of the structure tree that an edit of text reached
/// through `chain` must point at the copies of the forms, or why the edit
/// cannot keep the tree pointing at its content. `invocations` counts how
/// often each form is invoked on `page`.
pub(super) fn references_on(
    doc: &Document,
    page: ObjectId,
    chain: &[FormUse],
    invocations: &HashMap<ObjectId, u32>,
) -> Result<Result<Vec<FormReference>, EditBlocker>, PdfError> {
    if chain.is_empty() {
        return Ok(Ok(Vec::new()));
    }
    let forms: HashSet<ObjectId> = chain.iter().map(|used| used.id).collect();
    let mut found = Vec::new();
    for reference in form_references(doc)? {
        if !forms.contains(&reference.form) {
            continue;
        }
        match reference.page {
            Some(of) if of != page => continue,
            Some(_) => {}
            None => return Ok(Err(EditBlocker::TaggedFormContent)),
        }
        if reference.holder.is_none() || invocations.get(&reference.form).copied().unwrap_or(0) > 1
        {
            return Ok(Err(EditBlocker::TaggedFormContent));
        }
        found.push(reference);
    }
    Ok(Ok(found))
}

/// Points each of `references`, all of them of `page`, at the copy
/// `copies` gives for its form: the object each is written in is written
/// again.
pub(super) fn retarget(
    rewriter: &mut Rewriter<'_>,
    page: ObjectId,
    references: &[FormReference],
    copies: &HashMap<ObjectId, ObjectId>,
) -> Result<(), PdfError> {
    let mut done = HashSet::new();
    for reference in references {
        let Some(holder) = reference.holder else {
            continue;
        };
        if !done.insert(holder) {
            continue;
        }
        let Some(mut object) = rewriter.read(holder)? else {
            return Err(PdfError::MissingObject { object: holder });
        };
        let target = Target {
            doc: rewriter.document,
            page,
            copies,
        };
        target.apply(object.value_mut(), reference.holder_page)?;
        rewriter.set(holder, object)?;
    }
    Ok(())
}

/// What [`retarget`] points references at.
struct Target<'a> {
    doc: &'a Document,
    page: ObjectId,
    copies: &'a HashMap<ObjectId, ObjectId>,
}

impl Target<'_> {
    /// Points the references of the page written directly in `value`, a
    /// `K` entry or an object it holds, at the copies; `inherited` is the
    /// page of the element above it. A reference to another object is
    /// another holder, and an integer is a sequence of a page's own
    /// content: neither is followed. The nesting of direct objects is
    /// bounded by the parser.
    fn apply(&self, value: &mut Value, inherited: Option<ObjectId>) -> Result<(), PdfError> {
        match value {
            Value::Array(items) => {
                for item in items {
                    self.apply(item.value_mut(), inherited)?;
                }
            }
            Value::Dictionary(dictionary) => {
                let page = page_of(dictionary, inherited);
                match kid_kind(self.doc, dictionary)? {
                    Kid::Object => {}
                    Kid::MarkedContent => {
                        if page != Some(self.page) {
                            return Ok(());
                        }
                        let copy = match dictionary.get(STM_KEY).map(|stm| stm.value()) {
                            Some(Value::Reference(form)) => self.copies.get(form).copied(),
                            _ => None,
                        };
                        if let Some(copy) = copy {
                            dictionary.insert(Name::new(STM_KEY), reference_object(copy));
                        }
                    }
                    Kid::Element => {
                        if let Some(kids) = dictionary.get_mut(K_KEY) {
                            self.apply(kids.value_mut(), page)?;
                        }
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
}
