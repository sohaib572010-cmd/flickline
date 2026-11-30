//! JSON helpers: RFC 7386 merge patch and keyframe edits by property path.

use crate::anim::{Animatable, Interp};
use crate::command::KfValue;
use crate::error::EditError;
use cl_core::{KeyframeId, Time, Vec2};
use serde_json::Value;

/// Applies an RFC 7386 JSON merge patch in place.
///
/// Extension: when the target is an array and the patch is an object whose keys
/// are all array indices (`{"0": {...}}`), the patch is merged element-wise. The
/// UI addresses list items by dotted index paths (`kind.effects.0.params.speed`,
/// `kind.adjustment.hsl.3.hue`); plain RFC 7386 would replace the array.
pub fn merge_patch(target: &mut Value, patch: &Value) {
    if let (Value::Array(items), Value::Object(p)) = (&mut *target, patch)
        && !p.is_empty()
        && p.keys().all(|k| k.parse::<usize>().is_ok_and(|i| i < items.len()))
    {
        for (k, v) in p {
            if let Some(item) = k.parse::<usize>().ok().and_then(|i| items.get_mut(i)) {
                merge_patch(item, v);
            }
        }
        return;
    }
    if let Value::Object(p) = patch {
        if !target.is_object() {
            *target = Value::Object(serde_json::Map::new());
        }
        if let Value::Object(t) = target {
            for (k, v) in p {
                if v.is_null() {
                    t.remove(k);
                } else {
                    merge_patch(t.entry(k.clone()).or_insert(Value::Null), v);
                }
            }
        }
    } else {
        *target = patch.clone();
    }
}

/// Resolves a dotted path (e.g. `kind.visual.opacity`, `kind.effects.0.params.speed`).
pub fn get_path_mut<'a>(root: &'a mut Value, path: &str) -> Option<&'a mut Value> {
    let mut cur = root;
    for seg in path.split('.').filter(|s| !s.is_empty()) {
        cur = match cur {
            Value::Object(m) => m.get_mut(seg)?,
            Value::Array(a) => a.get_mut(seg.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    Some(cur)
}

/// Keyframe edit operations on an animatable node.
#[derive(Debug, Clone, Copy)]
pub enum KfOp {
    Set { t: Time, value: KfValue, interp: Option<Interp> },
    Remove { id: KeyframeId },
    Move { id: KeyframeId, t: Time },
    Interp { id: KeyframeId, interp: Interp },
    Clear,
}

fn apply_typed<T: crate::anim::Lerp + serde::Serialize + serde::de::DeserializeOwned>(
    node: &mut Value,
    op: KfOp,
    value: Option<T>,
) -> Result<(), EditError> {
    let mut a: Animatable<T> =
        serde_json::from_value(node.clone()).map_err(|e| EditError::Invalid(format!("not animatable: {e}")))?;
    match op {
        KfOp::Set { t, interp, .. } => {
            let v = value.ok_or_else(|| EditError::Invalid("keyframe value type mismatch".into()))?;
            if t < Time::ZERO {
                return Err(EditError::Invalid("keyframe before clip start".into()));
            }
            let interp =
                interp.unwrap_or_else(|| a.keyframes.iter().find(|k| k.t == t).map_or(Interp::Linear, |k| k.interp));
            if a.keyframes.is_empty() {
                a.base = v;
            }
            a.set_keyframe(t, v, interp);
        }
        KfOp::Remove { id } => {
            let last_value = a.keyframes.iter().find(|k| k.id == id).map(|k| k.value);
            if !a.remove_keyframe(id) {
                return Err(EditError::NotFound(format!("keyframe {id}")));
            }
            if a.keyframes.is_empty()
                && let Some(v) = last_value
            {
                a.base = v;
            }
        }
        KfOp::Move { id, t } => {
            if a.keyframes.iter().any(|k| k.t == t && k.id != id) {
                return Err(EditError::Invalid("a keyframe already exists at that time".into()));
            }
            let k = a
                .keyframes
                .iter_mut()
                .find(|k| k.id == id)
                .ok_or_else(|| EditError::NotFound(format!("keyframe {id}")))?;
            k.t = t.max(Time::ZERO);
            a.keyframes.sort_by_key(|k| k.t);
        }
        KfOp::Interp { id, interp } => {
            let k = a
                .keyframes
                .iter_mut()
                .find(|k| k.id == id)
                .ok_or_else(|| EditError::NotFound(format!("keyframe {id}")))?;
            k.interp = interp;
        }
        KfOp::Clear => {
            if let Some(first) = a.keyframes.first() {
                a.base = first.value;
            }
            a.keyframes.clear();
        }
    }
    *node = serde_json::to_value(&a).map_err(|e| EditError::Invalid(e.to_string()))?;
    Ok(())
}

/// Applies a keyframe op to the animatable at `path` inside `root`.
pub fn keyframe_op(root: &mut Value, path: &str, op: KfOp) -> Result<(), EditError> {
    let node = get_path_mut(root, path).ok_or_else(|| EditError::NotFound(format!("property `{path}`")))?;
    let is_vec = node.get("base").is_some_and(Value::is_object);
    match (is_vec, op) {
        (true, KfOp::Set { value: KfValue::Vec2(v), .. }) => apply_typed::<Vec2>(node, op, Some(v)),
        (false, KfOp::Set { value: KfValue::Scalar(v), .. }) => apply_typed::<f32>(node, op, Some(v)),
        (_, KfOp::Set { .. }) => Err(EditError::Invalid("keyframe value type mismatch".into())),
        (true, _) => apply_typed::<Vec2>(node, op, None),
        (false, _) => apply_typed::<f32>(node, op, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn merge() {
        let mut v = json!({"a": 1, "b": {"c": 2, "d": 3}});
        merge_patch(&mut v, &json!({"b": {"c": null, "e": 4}, "f": [1]}));
        assert_eq!(v, json!({"a": 1, "b": {"d": 3, "e": 4}, "f": [1]}));
    }

    #[test]
    fn merge_into_array_by_index() {
        let mut v = json!({"hsl": [{"hue": 0, "sat": 0}, {"hue": 0, "sat": 0}]});
        merge_patch(&mut v, &json!({"hsl": {"1": {"hue": 5}}}));
        assert_eq!(v, json!({"hsl": [{"hue": 0, "sat": 0}, {"hue": 5, "sat": 0}]}));
        // Out-of-range or non-index keys fall back to RFC 7386 replacement.
        merge_patch(&mut v, &json!({"hsl": {"7": 1}}));
        assert_eq!(v, json!({"hsl": {"7": 1}}));
    }

    #[test]
    fn keyframes_by_path() {
        let mut v = json!({"kind": {"visual": {"opacity": {"base": 1.0}, "position": {"base": {"x": 0.0, "y": 0.0}}}}});
        keyframe_op(
            &mut v,
            "kind.visual.opacity",
            KfOp::Set { t: Time(10), value: KfValue::Scalar(0.5), interp: None },
        )
        .unwrap();
        assert_eq!(v["kind"]["visual"]["opacity"]["keyframes"][0]["value"], json!(0.5));
        keyframe_op(
            &mut v,
            "kind.visual.position",
            KfOp::Set { t: Time(0), value: KfValue::Vec2(Vec2::new(1.0, 2.0)), interp: None },
        )
        .unwrap();
        assert!(
            keyframe_op(
                &mut v,
                "kind.visual.position",
                KfOp::Set { t: Time(0), value: KfValue::Scalar(1.0), interp: None }
            )
            .is_err()
        );
        assert!(keyframe_op(&mut v, "kind.nope", KfOp::Clear).is_err());
        keyframe_op(&mut v, "kind.visual.opacity", KfOp::Clear).unwrap();
        assert_eq!(v["kind"]["visual"]["opacity"]["base"], json!(0.5));
    }
}
