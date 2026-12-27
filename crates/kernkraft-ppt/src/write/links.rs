// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! Links and actions as `a:hlinkClick` and its like (ECMA-376 Part 1,
//! 20.1.2.2.23 and 20.1.2.2.24), with the sounds they play.

use std::collections::BTreeMap;

use crate::document::Document;
use crate::links::{Hyperlink, Interaction, Sound};
use crate::write::shapes::Relations;
use crate::write::xml::escape;

const NOWHERE: &str = "a link that points nowhere";
const NAMED_SHOW: &str = "a link to a named show";

/// A sound written as a part.
struct SoundPart {
    part: String,
    /// The name PowerPoint shows.
    name: String,
}

pub(crate) struct Links<'a> {
    hyperlinks: &'a BTreeMap<u32, Hyperlink>,
    sounds: &'a BTreeMap<u32, Sound<'a>>,
    /// Each slide's id as the old file lists it, and its part.
    slides: Vec<(u32, String)>,
    written: BTreeMap<u32, SoundPart>,
    /// The parts the sounds need: name, content type and data.
    pub parts: Vec<(String, &'static str, Vec<u8>)>,
}

impl<'a> Links<'a> {
    pub fn new(document: &'a Document<'a>, slides: Vec<(u32, String)>) -> Links<'a> {
        Links {
            hyperlinks: &document.hyperlinks,
            sounds: &document.sounds,
            slides,
            written: BTreeMap::new(),
            parts: Vec::new(),
        }
    }

    /// The relationship of the page being written to sound `id`, and the
    /// sound's name; nothing where the document holds no such sound.
    pub fn sound(&mut self, id: u32, relations: &mut Relations) -> Option<(String, String)> {
        if !self.written.contains_key(&id) {
            let sound = self.sounds.get(&id)?;
            let (extension, content_type) = if sound.data.starts_with(b"FORM") {
                ("aiff", "audio/aiff")
            } else {
                ("wav", "audio/wav")
            };
            let part = format!("/ppt/media/audio{}.{extension}", self.parts.len() + 1);
            let ending = sound.extension.to_lowercase();
            let name = if ending.is_empty() || sound.name.to_lowercase().ends_with(&ending) {
                sound.name.clone()
            } else {
                format!("{}{ending}", sound.name)
            };
            self.parts
                .push((part.clone(), content_type, sound.data.to_vec()));
            self.written.insert(id, SoundPart { part, name });
        }
        let sound = self.written.get(&id)?;
        Some((relations.add("audio", &sound.part), sound.name.clone()))
    }

    /// The element `tag` of an interaction, empty where it does nothing, or
    /// why it cannot be carried.
    pub fn element(
        &mut self,
        tag: &str,
        it: &Interaction,
        relations: &mut Relations,
    ) -> Result<String, &'static str> {
        let (id, action) = self.target(it, relations)?;
        let sound = match it.sound {
            0 => None,
            sound => self.sound(sound, relations),
        };
        if id.is_empty() && action.is_empty() && sound.is_none() && !it.stop_sound {
            return Ok(String::new());
        }
        // An action of its own where there is only a sound to start or stop.
        let action = match (id.is_empty(), action.is_empty()) {
            (true, true) => "ppaction://noaction".to_owned(),
            _ => action,
        };
        let mut attributes = format!(" r:id=\"{id}\"");
        if !action.is_empty() {
            attributes += &format!(" action=\"{}\"", escape(&action));
        }
        if it.stop_sound && sound.is_none() {
            attributes += " endSnd=\"1\"";
        }
        Ok(match sound {
            Some((embed, name)) => format!(
                "<{tag}{attributes}><a:snd r:embed=\"{embed}\" name=\"{}\"/></{tag}>",
                escape(&name)
            ),
            None => format!("<{tag}{attributes}/>"),
        })
    }

    /// The relationship an interaction leads to and its `ppaction`, either
    /// empty where it has none.
    fn target(
        &self,
        it: &Interaction,
        relations: &mut Relations,
    ) -> Result<(String, String), &'static str> {
        let show = |jump: &str| {
            (
                String::new(),
                format!("ppaction://hlinkshowjump?jump={jump}"),
            )
        };
        let link = || self.hyperlinks.get(&it.link).ok_or(NOWHERE);
        Ok(match it.action {
            0 => (String::new(), String::new()),
            1 => (String::new(), format!("ppaction://macro?name={}", it.name)),
            2 if !it.name.is_empty() => (
                relations.add_outside(&file_address(&it.name)),
                "ppaction://program".to_owned(),
            ),
            // `InteractiveInfoJumpEnum` (MS-PPT section 2.13.14).
            3 => match it.jump {
                1 => show("nextslide"),
                2 => show("previousslide"),
                3 => show("firstslide"),
                4 => show("lastslide"),
                5 => show("lastslideviewed"),
                6 => show("endshow"),
                _ => (String::new(), String::new()),
            },
            // `LinkToEnum` (section 2.13.15).
            4 => match it.link_to {
                0 => show("nextslide"),
                1 => show("previousslide"),
                2 => show("firstslide"),
                3 => show("lastslide"),
                6 => return Err(NAMED_SHOW),
                7 => {
                    let part = self.slide(&link()?.location).ok_or(NOWHERE)?;
                    (
                        relations.add("slide", part),
                        "ppaction://hlinksldjump".to_owned(),
                    )
                }
                9 | 10 => {
                    let link = link()?;
                    if link.target.is_empty() {
                        return Err(NOWHERE);
                    }
                    let action = if it.link_to == 9 {
                        "ppaction://hlinkpres?slideindex=1&slidetitle="
                    } else {
                        "ppaction://hlinkfile"
                    };
                    (
                        relations.add_outside(&file_address(&link.target)),
                        action.to_owned(),
                    )
                }
                _ => {
                    let link = link()?;
                    if link.target.is_empty() {
                        return Err(NOWHERE);
                    }
                    let address = if link.location.is_empty() {
                        link.target.clone()
                    } else {
                        format!("{}#{}", link.target, link.location)
                    };
                    (relations.add_outside(&address), String::new())
                }
            },
            5 => return Err("an embedded object's action on a click"),
            6 => return Err("playing a movie or sound on a click"),
            7 => return Err(NAMED_SHOW),
            _ => return Err("an action on a click"),
        })
    }

    /// The part of the slide a location names as `id,number,title`.
    fn slide(&self, location: &str) -> Option<&str> {
        let mut fields = location.splitn(3, ',');
        let id = fields.next().and_then(|f| f.trim().parse::<u32>().ok());
        let number = fields.next().and_then(|f| f.trim().parse::<usize>().ok());
        let by_id = id.and_then(|id| self.slides.iter().find(|(i, _)| *i == id));
        by_id
            .or_else(|| number.and_then(|n| self.slides.get(n.checked_sub(1)?)))
            .map(|(_, part)| part.as_str())
    }
}

/// A file's path as the address a relationship holds: a full Windows path
/// takes the `file` scheme.
fn file_address(path: &str) -> String {
    let full = path.starts_with("\\\\") || path.get(1..3) == Some(":\\");
    if full {
        format!("file:///{path}")
    } else {
        path.to_owned()
    }
}
