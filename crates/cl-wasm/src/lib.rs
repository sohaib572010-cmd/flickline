//! WASM facade over [`cl_model::Editor`]. All values cross the boundary as
//! JSON strings so the TypeScript side uses the generated binding types.

use cl_core::Time;
use cl_model::{Command, Editor, Project};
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
}

#[wasm_bindgen]
impl WasmEditor {
    /// Creates an editor for a new empty project.
    #[wasm_bindgen(js_name = newProject)]
    pub fn new_project(name: &str) -> WasmEditor {
        WasmEditor { ed: Editor::new(cl_model::new_project(name)) }
    }

    /// Creates an editor from a project JSON document.
    #[wasm_bindgen(js_name = fromJson)]
    pub fn from_json(json: &str) -> Result<WasmEditor, JsValue> {
        let p: Project = serde_json::from_str(json).map_err(js_err)?;
        Ok(WasmEditor { ed: Editor::new(p) })
    }

    pub fn snapshot(&self) -> Result<String, JsValue> {
        to_json(self.ed.project())
    }

    pub fn rev(&self) -> f64 {
        self.ed.rev() as f64
    }

    /// Applies a command (JSON) and returns an `ApplyResult` (JSON).
    pub fn apply(&mut self, cmd: &str) -> Result<String, JsValue> {
        let c: Command = serde_json::from_str(cmd).map_err(js_err)?;
        let r = self.ed.apply(&c).map_err(js_err)?;
        to_json(&r)
    }

    pub fn undo(&mut self) -> Result<String, JsValue> {
        let r = self.ed.undo().map_err(js_err)?;
        to_json(&r)
    }

    pub fn redo(&mut self) -> Result<String, JsValue> {
        let r = self.ed.redo().map_err(js_err)?;
        to_json(&r)
    }

    #[wasm_bindgen(js_name = beginTransaction)]
    pub fn begin_transaction(&mut self, label: &str) -> Result<(), JsValue> {
        self.ed.begin_transaction(label).map_err(js_err)
    }

    #[wasm_bindgen(js_name = commitTransaction)]
    pub fn commit_transaction(&mut self) -> Result<String, JsValue> {
        let r = self.ed.commit_transaction().map_err(js_err)?;
        to_json(&r)
    }

    #[wasm_bindgen(js_name = rollbackTransaction)]
    pub fn rollback_transaction(&mut self) -> Result<String, JsValue> {
        let r = self.ed.rollback_transaction().map_err(js_err)?;
        to_json(&r)
    }

    /// Evaluates the frame description at `t` flicks (JSON `FrameEval`).
    pub fn evaluate(&self, t: f64) -> Result<String, JsValue> {
        to_json(&cl_model::eval::evaluate(self.ed.project(), Time(t as i64)))
    }
}

/// Animation presets (JSON `AnimPresetInfo[]`).
#[wasm_bindgen(js_name = animPresets)]
pub fn anim_presets() -> Result<String, JsValue> {
    to_json(&cl_model::animations::list())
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
}
