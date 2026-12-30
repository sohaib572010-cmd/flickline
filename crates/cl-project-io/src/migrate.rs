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

/// v2 adds fields with defaults (text layout, spans, captions); the number
/// keeps older versions from dropping them on save.
fn migrate_1_to_2(mut v: Value) -> Value {
    if let Some(s) = v.get_mut("settings").and_then(Value::as_object_mut)
        && s.remove("proxyMode") == Some(json!(true))
    {
        s.insert("proxies".into(), json!("always"));
    }
    v["schema"] = json!(2);
    v
}

/// Schema number of a raw project document.
pub fn schema_of(v: &Value) -> u32 {
    v.get("schema").and_then(Value::as_u64).unwrap_or(0) as u32
}

/// Migrates a raw project document to the current schema and decodes it.
pub fn migrate(mut v: Value) -> Result<Project> {
    let found = schema_of(&v);
    if found > SCHEMA_VERSION {
        return Err(IoError::TooNew { found, supported: SCHEMA_VERSION });
    }
    let mut ver = found;
    while ver < SCHEMA_VERSION {
        v = match ver {
            0 => migrate_0_to_1(v),
            1 => migrate_1_to_2(v),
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
        assert_eq!(p.schema, SCHEMA_VERSION);
        assert_eq!(p.settings.fps, cl_core::FrameRate::FPS_29_97);
        assert!(p.settings.edit.magnet);
        assert_eq!(p.timeline.tracks.len(), 1);
    }

    /// Every value of `old` is still there; new fields are allowed.
    fn kept(old: &Value, new: &Value, path: &str) {
        match (old, new) {
            (Value::Object(a), Value::Object(b)) => {
                // The switch for proxies became a choice of three.
                for (k, v) in a.iter().filter(|(k, _)| *k != "proxyMode") {
                    // The one mask of a layer became the first of a list.
                    let n = match b.get("masks") {
                        Some(masks) if k == "mask" => &masks[0],
                        _ => b.get(k).unwrap_or(&Value::Null),
                    };
                    kept(v, n, &format!("{path}/{k}"));
                }
            }
            (Value::Array(a), Value::Array(b)) => {
                assert_eq!(a.len(), b.len(), "{path}");
                for (i, (x, y)) in a.iter().zip(b).enumerate() {
                    kept(x, y, &format!("{path}/{i}"));
                }
            }
            (Value::Number(a), Value::Number(b)) => {
                let (a, b) = (a.as_f64().unwrap(), b.as_f64().unwrap());
                assert!((a - b).abs() <= 1e-6 * a.abs().max(1.0), "{path}: {a} != {b}");
            }
            // Case mapping moved from evaluation into the text layout.
            (Value::String(a), Value::String(b)) if path.ends_with("/source/content") => {
                assert_eq!(a.to_lowercase(), b.to_lowercase(), "{path}");
            }
            _ => assert_eq!(old, new, "{path}"),
        }
    }

    #[test]
    fn v1_project_opens_and_evaluates_as_before() {
        let v: Value = serde_json::from_str(include_str!("../tests/fixtures/project_v1.json")).unwrap();
        let p = migrate(v.clone()).unwrap();
        assert_eq!(p.schema, SCHEMA_VERSION);
        let mut now = serde_json::to_value(&p).unwrap();
        now["schema"] = json!(1);
        kept(&v, &now, "");
        let frames: Vec<Value> =
            serde_json::from_str(include_str!("../tests/fixtures/project_v1.frames.json")).unwrap();
        for f in &frames {
            let t: cl_core::Time = serde_json::from_value(f["t"].clone()).unwrap();
            let e = serde_json::to_value(cl_model::eval::evaluate(&p, t)).unwrap();
            kept(&f["frame"], &e, &format!("{t:?}"));
        }
        // And once more after a save.
        let again = migrate(serde_json::to_value(&p).unwrap()).unwrap();
        assert_eq!(again, p);
    }

    #[test]
    fn proxies_stay_on() {
        let mut v: Value = serde_json::from_str(include_str!("../tests/fixtures/project_v1.json")).unwrap();
        assert_eq!(migrate(v.clone()).unwrap().settings.proxies, cl_model::ProxyUse::Auto);
        v["settings"]["proxyMode"] = json!(true);
        assert_eq!(migrate(v).unwrap().settings.proxies, cl_model::ProxyUse::Always);
    }

    #[test]
    fn too_new_rejected() {
        let v = json!({"schema": 999});
        assert!(matches!(migrate(v), Err(IoError::TooNew { found: 999, .. })));
    }
}
