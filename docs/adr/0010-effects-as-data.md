# ADR-0010: Effects and transitions as data

Status: accepted (2026-11-29)

Each effect/transition is `assets/{effects,transitions}/<id>.wgsl` plus `<id>.json`
(name, category, parameters with range/default/animatable, colors, default duration).
`cl-assets` embeds them at build time; `cl-render` prepends a standard header (bindings,
`Fx` uniform block, `sample_src`/`sample_to` helpers) and generates typed accessors
(`p_speed()`, `c_tint()`) from the manifest, so shaders never index raw arrays. Pipelines
compile lazily or in a warm-up pass; a shader that fails validation is reported and skipped
(the layer renders without it) instead of crashing. The inspector UI is generated from the
same manifests.
