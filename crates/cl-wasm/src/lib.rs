//! WASM facade over [`cl_model::Editor`]. All values cross the boundary as
//! JSON strings so the TypeScript side uses the generated binding types.

use cl_core::Time;
use cl_model::captions::CaptionFormat;
use cl_model::{Command, Editor, LiveReply, LiveSession, Project};
use wasm_bindgen::prelude::*;

fn js_err(e: impl std::fmt::Display) -> JsValue {
    JsValue::from_str(&e.to_string())
}

fn to_json<T: serde::Serialize>(v: &T) -> Result<String, JsValue> {
    serde_json::to_string(v).map_err(js_err)
}

/// A project editor instance.
#[wasm_bindgen]
#[derive(Debug)]
pub struct WasmEditor {
    ed: Editor,
    live: Option<LiveSession>,
    last_closed: u32,
}

impl WasmEditor {
    fn with(p: Project) -> Self {
        Self { ed: Editor::new(p), live: None, last_closed: 0 }
    }

    /// What the preview shows: the running gesture, or the project.
    fn view(&self) -> std::sync::Arc<Project> {
        self.live.as_ref().map_or_else(|| self.ed.view(), |l| l.view().clone())
    }

    fn close_live(&mut self, id: u32) {
        self.last_closed = self.last_closed.max(id);
        if self.live.as_ref().is_some_and(|l| l.id <= id) {
            self.live = None;
        }
    }

    fn rebase(&mut self) {
        let base = self.ed.view();
        if let Some(l) = self.live.as_mut() {
            l.rebase(base);
        }
    }
}

#[wasm_bindgen]
impl WasmEditor {
    /// Creates an editor for a new empty project.
    #[wasm_bindgen(js_name = newProject)]
    pub fn new_project(name: &str) -> WasmEditor {
        Self::with(cl_model::new_project(name))
    }

    /// Creates an editor from a project JSON document.
    #[wasm_bindgen(js_name = fromJson)]
    pub fn from_json(json: &str) -> Result<WasmEditor, JsValue> {
        let p: Project = serde_json::from_str(json).map_err(js_err)?;
        Ok(Self::with(p))
    }

    pub fn snapshot(&self) -> Result<String, JsValue> {
        to_json(self.ed.project())
    }

    /// The project with its revision and undo labels (JSON `ProjectSnapshot`).
    #[wasm_bindgen(js_name = fullSnapshot)]
    pub fn full_snapshot(&self) -> Result<String, JsValue> {
        to_json(&self.ed.full_snapshot())
    }

    /// Shows a running gesture; same rules as `cl_app::App::live_update`.
    /// Returns a `LiveReply` (JSON).
    #[wasm_bindgen(js_name = liveUpdate)]
    pub fn live_update(&mut self, id: u32, seq: u32, commands: &str, want_layout: bool) -> Result<String, JsValue> {
        let commands: Vec<Command> = serde_json::from_str(commands).map_err(js_err)?;
        let mut reply = LiveReply { seq, ..LiveReply::default() };
        if id <= self.last_closed || self.live.as_ref().is_some_and(|l| l.id > id) {
            reply.superseded = true;
            return to_json(&reply);
        }
        if self.live.as_ref().is_none_or(|l| l.id != id) {
            self.live = Some(LiveSession::new(id, self.ed.view()));
        }
        if let Some(l) = self.live.as_mut() {
            match l.update(seq, commands, want_layout) {
                Ok(Some(l)) => reply.layout = want_layout.then_some(l),
                Ok(None) => reply.superseded = true,
                Err(e) => reply.error = Some(e.to_string()),
            }
        }
        to_json(&reply)
    }

    /// Ends a gesture as one undo step (JSON `ApplyResult`).
    #[wasm_bindgen(js_name = liveCommit)]
    pub fn live_commit(&mut self, id: u32, label: String, commands: &str) -> Result<String, JsValue> {
        self.close_live(id);
        let commands: Vec<Command> = serde_json::from_str(commands).map_err(js_err)?;
        to_json(&self.ed.commit_gesture(label, commands).map_err(js_err)?)
    }

    #[wasm_bindgen(js_name = liveCancel)]
    pub fn live_cancel(&mut self, id: u32) {
        self.close_live(id);
    }

    pub fn rev(&self) -> f64 {
        self.ed.rev() as f64
    }

    /// Applies a command (JSON) and returns an `ApplyResult` (JSON).
    pub fn apply(&mut self, cmd: &str) -> Result<String, JsValue> {
        let c: Command = serde_json::from_str(cmd).map_err(js_err)?;
        let r = self.ed.apply(&c).map_err(js_err)?;
        self.rebase();
        to_json(&r)
    }

    /// Opens a compound clip (JSON list of clip ids; empty = the project).
    /// Returns `t` as a time there.
    #[wasm_bindgen(js_name = openScope)]
    pub fn open_scope(&mut self, path: &str, t: f64) -> Result<f64, JsValue> {
        let path: Vec<cl_core::ClipId> = serde_json::from_str(path).map_err(js_err)?;
        self.live = None;
        Ok(self.ed.open_scope(&path, Time(t as i64)).map_err(js_err)?.0 as f64)
    }

    /// The steps that can be undone and redone (JSON `History`).
    pub fn history(&self) -> Result<String, JsValue> {
        to_json(&self.ed.history())
    }

    #[wasm_bindgen(js_name = historyJump)]
    pub fn history_jump(&mut self, applied: u32) -> Result<String, JsValue> {
        let r = self.ed.history_jump(applied).map_err(js_err)?;
        self.rebase();
        to_json(&r)
    }

    pub fn undo(&mut self) -> Result<String, JsValue> {
        let r = self.ed.undo().map_err(js_err)?;
        self.rebase();
        to_json(&r)
    }

    pub fn redo(&mut self) -> Result<String, JsValue> {
        let r = self.ed.redo().map_err(js_err)?;
        self.rebase();
        to_json(&r)
    }

    #[wasm_bindgen(js_name = beginTransaction)]
    pub fn begin_transaction(&mut self, label: &str) -> Result<(), JsValue> {
        self.ed.begin_transaction(label).map_err(js_err)
    }

    #[wasm_bindgen(js_name = commitTransaction)]
    pub fn commit_transaction(&mut self) -> Result<String, JsValue> {
        let r = self.ed.commit_transaction().map_err(js_err)?;
        self.rebase();
        to_json(&r)
    }

    #[wasm_bindgen(js_name = rollbackTransaction)]
    pub fn rollback_transaction(&mut self) -> Result<String, JsValue> {
        let r = self.ed.rollback_transaction().map_err(js_err)?;
        self.rebase();
        to_json(&r)
    }

    /// Evaluates the frame description at `t` flicks (JSON `FrameEval`).
    pub fn evaluate(&self, t: f64) -> Result<String, JsValue> {
        to_json(&cl_model::eval::evaluate(&self.view(), Time(t as i64)))
    }
}

/// Animation presets (JSON `AnimPresetInfo[]`).
#[wasm_bindgen(js_name = animPresets)]
pub fn anim_presets() -> Result<String, JsValue> {
    to_json(&cl_model::animations::list())
}

/// Reads a caption file (JSON `Captions`).
#[wasm_bindgen(js_name = parseCaptions)]
pub fn parse_captions(text: &str, ext: &str) -> Result<String, JsValue> {
    let f = CaptionFormat::from_extension(ext).ok_or_else(|| js_err("not a caption format"))?;
    to_json(&cl_model::captions::parse(text, f).map_err(js_err)?)
}

/// Writes cues (JSON `Cue[]`) as a caption file.
#[wasm_bindgen(js_name = formatCaptions)]
pub fn format_captions(cues: &str, ext: &str) -> Result<String, JsValue> {
    let f = CaptionFormat::from_extension(ext).ok_or_else(|| js_err("not a caption format"))?;
    Ok(cl_model::captions::write(&serde_json::from_str::<Vec<_>>(cues).map_err(js_err)?, f))
}

/// Validates a project document; returns the list of invariant violations.
#[wasm_bindgen(js_name = validateProject)]
pub fn validate_project(json: &str) -> Result<String, JsValue> {
    let p: Project = serde_json::from_str(json).map_err(js_err)?;
    to_json(&cl_model::validate(&p))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_roundtrip_native() {
        let mut e = WasmEditor::new_project("x");
        let snap = e.snapshot().unwrap_or_default();
        assert!(snap.contains("\"isMain\":true"));
        let r = e.apply(r#"{"type":"addTrack","kind":"text","index":null}"#).unwrap_or_default();
        assert!(r.contains("trackUpsert"));
        assert!(e.undo().is_ok());
    }

    #[test]
    fn late_gesture_steps_are_ignored() {
        let mut e = WasmEditor::new_project("x");
        let add = r#"[{"type":"addTrack","kind":"text","index":null}]"#;
        assert!(e.live_update(1, 1, add, false).unwrap_or_default().contains("\"superseded\":false"));
        assert_eq!(e.rev(), 0.0, "a gesture does not change the project");
        assert!(e.live_commit(1, "Add".into(), add).unwrap_or_default().contains("trackUpsert"));
        assert!(e.live_update(1, 2, add, false).unwrap_or_default().contains("\"superseded\":true"));
        assert_eq!(e.view().timeline.tracks.len(), e.ed.project().timeline.tracks.len());
    }
}
