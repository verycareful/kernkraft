// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

//! 3-D models: put on a slide from a file, asked what they carry, and drawn
//! as a drag or an animation shows them. A drag ends in the `rotateModel`
//! change, which makes the same turns.

use std::path::PathBuf;
use std::sync::Arc;

use kernkraft_pdf_engine::{Fields, JobId, WireError};
use kernkraft_pptx::{ModelLook, ObjectOp, Op, SlideId};
use kernkraft_scene::{Adjust, Crop, LayerId, Rect, Step, Transform};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::deck::file_bytes;
use crate::editing::changed;
use crate::{cancelled, object, picture, wire, Engine, ObjectRequest};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelFileRequest {
    pub handle: i64,
    pub slide: u32,
    /// A binary glTF file (`.glb`).
    pub path: PathBuf,
    /// Left, top, width and height in slide points of the box the model is
    /// fitted into.
    pub at: [f64; 4],
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModelPictureRequest {
    pub handle: i64,
    pub slide: u32,
    pub shape: u32,
    /// The turns about x, y and z to start from, in degrees; the stored ones
    /// where absent.
    pub turns: Option<[f64; 3]>,
    /// Degrees dragged about the screen's vertical and horizontal.
    pub drag: Option<[f64; 2]>,
    /// The place of an animation in the list `slides_model_info` answers.
    pub animation: Option<usize>,
    /// Milliseconds into that animation.
    pub ms: Option<f64>,
    /// Drawn small, for a model on the move.
    #[serde(default)]
    pub moving: bool,
    pub job: Option<JobId>,
}

impl Engine {
    pub fn insert_model(&self, request: ModelFileRequest) -> Result<Fields, WireError> {
        self.idle(request.handle)?;
        let data = file_bytes(&request.path, "a model")?;
        let [x, y, width, height] = request.at;
        let at = Rect {
            x,
            y,
            width,
            height,
        };
        self.sessions.with(request.handle, |session| {
            let made = session
                .edit
                .apply(Op::Object {
                    slide: SlideId(request.slide),
                    op: ObjectOp::InsertModel { data, at },
                })
                .map_err(|e| wire(&e))?;
            changed(session, &made)
        })
    }

    /// The `turns` a model stands at and its `animations`, each a `name` and
    /// its `ms`.
    pub fn model_info(&self, request: ObjectRequest) -> Result<Fields, WireError> {
        self.sessions.with(request.handle, |session| {
            let info = session
                .edit
                .deck_mut()
                .model_info(SlideId(request.slide), request.shape)
                .map_err(|e| wire(&e))?;
            let animations: Vec<Value> = info
                .animations
                .iter()
                .map(|(name, seconds)| json!({ "name": name, "ms": seconds * 1000.0 }))
                .collect();
            Ok(object(json!({
                "turns": info.turns,
                "animations": animations,
            })))
        })
    }

    /// A model seen as the request says, with nothing around it and the slide
    /// left as it is. `size` is the width and height in points its frame has
    /// in that view, about the same middle, and `turns` the view's.
    pub fn model_picture(
        &self,
        request: ModelPictureRequest,
    ) -> Result<(Fields, Vec<u8>), WireError> {
        let running = self.jobs.begin(request.job, Some(request.handle))?;
        let ms = request.ms.unwrap_or(0.0);
        if !ms.is_finite() {
            return Err(WireError::bad_request("the time is not a number"));
        }
        let [about_up, about_right] = request.drag.unwrap_or_default();
        let look = ModelLook {
            turns: request.turns,
            drag: (about_up, about_right),
            animation: request.animation.map(|at| (at, ms.max(0.0) / 1000.0)),
            moving: request.moving,
        };
        let shot = self.sessions.with(request.handle, |session| {
            session
                .edit
                .deck_mut()
                .model_picture(SlideId(request.slide), request.shape, look)
                .map_err(|e| wire(&e))
        })?;
        cancelled(&running)?;
        let (width, height) = shot.size;
        let area = Rect {
            x: 0.0,
            y: 0.0,
            width,
            height,
        };
        let scale = f64::from(shot.bitmap.width) / width;
        let layer = kernkraft_scene::Layer::new(
            LayerId(0),
            vec![Step::Image {
                image: Arc::new(shot.bitmap),
                placement: Transform {
                    xx: width,
                    xy: 0.0,
                    x0: 0.0,
                    yx: 0.0,
                    yy: height,
                    y0: 0.0,
                },
                crop: Crop::default(),
                adjust: Adjust::default(),
            }],
        )
        .map_err(|e| WireError::new("Scene", e.to_string()))?;
        let (pixels, backend) = self.painter(|p| p.paint(layer, scale, Some(area), &running))?;
        let (mut fields, data) = picture(pixels, backend);
        fields.insert("size".to_owned(), json!([width, height]));
        fields.insert("turns".to_owned(), json!(shot.turns));
        Ok((fields, data))
    }
}
