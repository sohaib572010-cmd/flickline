// Mix — Flickline built-in transition (original work, GPL-3.0-or-later).
fn transition(uv: vec2<f32>) -> vec4<f32> { return mix(sample_src(uv), sample_to(uv), fx.progress); }
