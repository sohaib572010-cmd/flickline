//! Schema migrations: `v_n -> v_{n+1}` on raw JSON, then typed decode.

use crate::{IoError, Result};
use cl_model::{Project, SCHEMA_VERSION};
use serde_json::{Value, json};

fn fmt_err(msg: impl Into<String>) -> IoError {
    IoError::Format { path: String::new(), msg: msg.into() }
}

/// v0 (pre-release drafts): `settings.fps` was a float and there were no
/// edit flags; tracks used `type` instead of `kind`.
fn migrate_0_to_1(mut v: Value) -> Value {
    if let Some(settings) = v.get_mut("settings").and_then(Value::as_object_mut) {
        if let Some(f) = settings.get("fps").and_then(Value::as_f64) {
            let r = cl_core::Rational::approximate(f, 1001);
            settings.insert("fps".into(), json!({"num": r.num, "den": r.den}));
        }
        settings.entry("edit").or_insert(json!({"magnet": true, "linkage": true}));
    }
    if let Some(tracks) = v.pointer_mut("/timeline/tracks").and_then(Value::as_array_mut) {
        for t in tracks {
            if let Some(obj) = t.as_object_mut()
                && !obj.contains_key("kind")
                && let Some(k) = obj.remove("type")
            {
                obj.insert("kind".into(), k);
            }
        }
    }
    v["schema"] = json!(1);
    v
}

/// Migrates a raw project document to the current schema and decodes it.
pub fn migrate(mut v: Value) -> Result<Project> {
    let found = v.get("schema").and_then(Value::as_u64).unwrap_or(0) as u32;
    if found > SCHEMA_VERSION {
        return Err(IoError::TooNew { found, supported: SCHEMA_VERSION });
    }
    let mut ver = found;
    while ver < SCHEMA_VERSION {
        v = match ver {
            0 => migrate_0_to_1(v),
            other => return Err(fmt_err(format!("no migration from schema {other}"))),
        };
        ver += 1;
    }
    let p: Project = serde_json::from_value(v).map_err(|e| fmt_err(e.to_string()))?;
    let violations = cl_model::validate(&p);
    if !violations.is_empty() {
        return Err(fmt_err(format!("invalid project: {}", violations.join("; "))));
    }
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v0_fixture_migrates() {
        let raw = include_str!("../tests/fixtures/project_v0.json");
        let v: Value = serde_json::from_str(raw).unwrap();
        let p = migrate(v).unwrap();
        assert_eq!(p.schema, 1);
        assert_eq!(p.settings.fps, cl_core::FrameRate::FPS_29_97);
        assert!(p.settings.edit.magnet);
        assert_eq!(p.timeline.tracks.len(), 1);
    }

    #[test]
    fn too_new_rejected() {
        let v = json!({"schema": 999});
        assert!(matches!(migrate(v), Err(IoError::TooNew { found: 999, .. })));
    }
}
