// Mix — Cutline built-in transition (original work, MPL-2.0).
fn transition(uv: vec2<f32>) -> vec4<f32> { return mix(sample_src(uv), sample_to(uv), fx.progress); }
