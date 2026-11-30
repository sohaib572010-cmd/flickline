//! Effect/transition runtime: compiles manifest-described WGSL shaders
//! lazily (or in a warm-up pass) and evaluates parameters into uniforms.

use crate::preproc::preprocess;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt::Write as _;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ShaderKind {
    Effect,
    Transition,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParamDef {
    pub id: String,
    pub name: String,
    #[serde(default = "f_min")]
    pub min: f32,
    #[serde(default = "f_max")]
    pub max: f32,
    pub default: f32,
    #[serde(default = "yes")]
    pub animatable: bool,
}

fn f_min() -> f32 {
    0.0
}
fn f_max() -> f32 {
    100.0
}
fn yes() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ColorDef {
    pub id: String,
    pub name: String,
    pub default: String,
}

/// An effect or transition definition (manifest + WGSL body).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShaderDef {
    pub id: String,
    pub name: String,
    pub category: String,
    pub kind: ShaderKind,
    #[serde(default)]
    pub params: Vec<ParamDef>,
    #[serde(default)]
    pub colors: Vec<ColorDef>,
    #[serde(default = "default_duration")]
    pub default_duration: f32,
    #[serde(skip)]
    pub wgsl: String,
}

fn default_duration() -> f32 {
    3.0
}

impl ShaderDef {
    /// Full WGSL module source: header + generated accessors + body + entry point.
    pub fn module_source(&self) -> Result<String, String> {
        let mut src = String::from("#include \"fx_header.wgsl\"\n");
        for (i, p) in self.params.iter().enumerate() {
            let _ = writeln!(src, "fn p_{}() -> f32 {{ return param({i}u); }}", sanitize(&p.id));
        }
        for (i, c) in self.colors.iter().enumerate() {
            let _ = writeln!(src, "fn c_{}() -> vec3<f32> {{ return fx.colors[{i}].rgb; }}", sanitize(&c.id));
        }
        src.push_str(&self.wgsl);
        src.push('\n');
        match self.kind {
            ShaderKind::Effect => src.push_str(
                "@fragment\nfn fs_main(in: VsOut) -> @location(0) vec4<f32> {\n    let c = effect(in.uv);\n    return from_display(c);\n}\n",
            ),
            ShaderKind::Transition => src.push_str(
                "@fragment\nfn fs_main(in: VsOut) -> @location(0) vec4<f32> {\n    let c = transition(in.uv);\n    return from_display(c);\n}\n",
            ),
        }
        preprocess(&src, &|_| None)
    }

    /// Packs evaluated parameter values (defaults for missing ones).
    pub fn pack_params(&self, values: &std::collections::BTreeMap<String, f32>) -> [f32; 16] {
        let mut out = [0.0f32; 16];
        for (i, p) in self.params.iter().take(16).enumerate() {
            out[i] = values.get(&p.id).copied().unwrap_or(p.default).clamp(p.min.min(p.max), p.max.max(p.min));
        }
        out
    }
}

fn sanitize(id: &str) -> String {
    id.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' }).collect()
}

/// Registry of definitions by id.
#[derive(Debug, Default, Clone)]
pub struct ShaderLibrary {
    defs: HashMap<String, ShaderDef>,
}

impl ShaderLibrary {
    pub fn new(defs: impl IntoIterator<Item = ShaderDef>) -> Self {
        Self { defs: defs.into_iter().map(|d| (d.id.clone(), d)).collect() }
    }

    pub fn get(&self, id: &str) -> Option<&ShaderDef> {
        self.defs.get(id)
    }

    pub fn len(&self) -> usize {
        self.defs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.defs.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &ShaderDef> {
        self.defs.values()
    }
}

/// Uniform block layout shared by all effect shaders (matches `Fx` in WGSL).
#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct FxUniform {
    pub resolution: [f32; 2],
    pub time: f32,
    pub duration: f32,
    pub progress: f32,
    pub seed: f32,
    pub intensity: f32,
    pub aspect: f32,
    pub params: [f32; 16],
    pub colors: [[f32; 4]; 2],
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn module_source_has_accessors() {
        let d = ShaderDef {
            id: "x".into(),
            name: "X".into(),
            category: "Basic".into(),
            kind: ShaderKind::Effect,
            params: vec![ParamDef {
                id: "speed".into(),
                name: "Speed".into(),
                min: 0.0,
                max: 100.0,
                default: 50.0,
                animatable: true,
            }],
            colors: vec![ColorDef { id: "tint".into(), name: "Tint".into(), default: "#ffffff".into() }],
            default_duration: 3.0,
            wgsl: "fn effect(uv: vec2<f32>) -> vec4<f32> { return sample_src(uv) * p_speed(); }".into(),
        };
        let s = d.module_source().unwrap();
        assert!(s.contains("fn p_speed()"));
        assert!(s.contains("fn c_tint()"));
        assert!(s.contains("fn srgb_to_linear"));
        let mut v = std::collections::BTreeMap::new();
        v.insert("speed".to_owned(), 500.0);
        assert_eq!(d.pack_params(&v)[0], 100.0);
        assert_eq!(d.pack_params(&Default::default())[0], 50.0);
        assert_eq!(std::mem::size_of::<FxUniform>(), 128);
    }
}
