//! Built-in content (§20): effects/transitions, filter LUTs, SFX, text style
//! presets, text templates, bubbles and stickers. All original; generated
//! procedurally or authored for Flickline.

pub mod luts;
pub mod sfx;
pub mod stickers;
pub mod text;

use cl_render::effects::{ShaderDef, ShaderKind, ShaderLibrary};
use serde::{Deserialize, Serialize};

mod embedded {
    include!(concat!(env!("OUT_DIR"), "/embedded.rs"));
}

/// Parses all embedded effect/transition definitions.
pub fn shader_defs() -> Vec<ShaderDef> {
    embedded::SHADERS
        .iter()
        .filter_map(|(json, wgsl)| match serde_json::from_str::<ShaderDef>(json) {
            Ok(mut d) => {
                (*wgsl).clone_into(&mut d.wgsl);
                Some(d)
            }
            Err(e) => {
                tracing::error!(%e, "invalid effect manifest");
                None
            }
        })
        .collect()
}

pub fn shader_library() -> ShaderLibrary {
    ShaderLibrary::new(shader_defs())
}

/// Asset listing for the UI (`list_assets`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetInfo {
    pub id: String,
    pub name: String,
    pub category: String,
    pub kind: String,
    #[serde(default)]
    pub params: Vec<cl_render::effects::ParamDef>,
    #[serde(default)]
    pub colors: Vec<cl_render::effects::ColorDef>,
    pub default_duration: f32,
}

/// Effects or transitions for the asset panels.
pub fn list(kind: ShaderKind) -> Vec<AssetInfo> {
    let mut v: Vec<AssetInfo> = shader_defs()
        .into_iter()
        .filter(|d| d.kind == kind)
        .map(|d| AssetInfo {
            id: d.id,
            name: d.name,
            category: d.category,
            kind: format!("{:?}", d.kind).to_lowercase(),
            params: d.params,
            colors: d.colors,
            default_duration: d.default_duration,
        })
        .collect();
    v.sort_by(|a, b| (a.category.as_str(), a.name.as_str()).cmp(&(b.category.as_str(), b.name.as_str())));
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_sizes() {
        let defs = shader_defs();
        let fx = defs.iter().filter(|d| d.kind == ShaderKind::Effect).count();
        let tr = defs.iter().filter(|d| d.kind == ShaderKind::Transition).count();
        assert!(fx >= 40, "{fx} effects");
        assert!(tr >= 30, "{tr} transitions");
        let mut ids: Vec<&str> = defs.iter().map(|d| d.id.as_str()).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), defs.len(), "unique ids");
        assert!(defs.iter().all(|d| d.params.iter().all(|p| p.min <= p.default && p.default <= p.max)));
    }
}
