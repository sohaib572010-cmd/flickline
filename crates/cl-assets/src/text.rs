//! Text style presets, templates and bubble shapes (§17.6, §20).

use cl_core::{Color, Vec2};
use cl_model::{BackgroundStyle, GlowStyle, ShadowStyle, StrokeStyle, TextStyle};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TextPreset {
    pub id: String,
    pub name: String,
    pub style: TextStyle,
}

fn hex(s: &str) -> Color {
    Color::from_hex(s).unwrap_or(Color::WHITE)
}

/// ≥ 40 style presets: 8 treatments × 5 palettes + specials.
pub fn presets() -> Vec<TextPreset> {
    let palettes = [
        ("Snow", "#ffffff", "#111111"),
        ("Cyan", "#22d3d8", "#062a2c"),
        ("Sunset", "#ffb347", "#5a1d0f"),
        ("Rose", "#ff5c8a", "#3a0b1c"),
        ("Lime", "#c6ff3d", "#1a2a05"),
    ];
    let mut out = Vec::new();
    for (pname, fill, dark) in palettes {
        let (fill, dark) = (hex(fill), hex(dark));
        let base = TextStyle { color: fill, bold: true, ..TextStyle::default() };
        let treatments: [(&str, TextStyle); 8] = [
            ("Solid", base.clone()),
            ("Outline", TextStyle { stroke: StrokeStyle { enabled: true, color: dark, width: 8.0 }, ..base.clone() }),
            (
                "Shadow",
                TextStyle {
                    shadow: ShadowStyle {
                        enabled: true,
                        color: dark,
                        opacity: 0.8,
                        blur: 6.0,
                        distance: 8.0,
                        angle: 45.0,
                    },
                    ..base.clone()
                },
            ),
            (
                "Neon",
                TextStyle {
                    glow: GlowStyle { enabled: true, color: fill, intensity: 1.0, radius: 22.0 },
                    color: Color::WHITE,
                    ..base.clone()
                },
            ),
            (
                "Box",
                TextStyle {
                    background: BackgroundStyle {
                        enabled: true,
                        color: fill,
                        opacity: 1.0,
                        roundness: 0.25,
                        padding_x: 28.0,
                        padding_y: 14.0,
                    },
                    color: dark,
                    ..base.clone()
                },
            ),
            (
                "Gradient",
                TextStyle {
                    gradient: Some(dark.to_linear()),
                    stroke: StrokeStyle { enabled: true, color: Color::WHITE, width: 4.0 },
                    ..base.clone()
                },
            ),
            (
                "Pop",
                TextStyle {
                    stroke: StrokeStyle { enabled: true, color: dark, width: 10.0 },
                    shadow: ShadowStyle {
                        enabled: true,
                        color: dark,
                        opacity: 1.0,
                        blur: 0.0,
                        distance: 10.0,
                        angle: 60.0,
                    },
                    ..base.clone()
                },
            ),
            (
                "Subtitle",
                TextStyle {
                    bold: false,
                    font_size: 56.0,
                    background: BackgroundStyle {
                        enabled: true,
                        color: Color::BLACK,
                        opacity: 0.55,
                        roundness: 0.15,
                        padding_x: 18.0,
                        padding_y: 8.0,
                    },
                    ..base.clone()
                },
            ),
        ];
        for (tname, mut style) in treatments {
            let id = format!("text.{}.{}", tname.to_lowercase(), pname.to_lowercase());
            style.preset_id = Some(id.clone());
            out.push(TextPreset { id, name: format!("{tname} {pname}"), style });
        }
    }
    let specials = [
        (
            "text.classic.serif",
            "Classic Serif",
            TextStyle { font_family: "Serif".into(), italic: true, ..TextStyle::default() },
        ),
        (
            "text.mono.typewriter",
            "Typewriter",
            TextStyle { font_family: "Monospace".into(), color: hex("#f2f2f2"), ..TextStyle::default() },
        ),
        (
            "text.headline.heavy",
            "Headline Heavy",
            TextStyle { bold: true, font_size: 110.0, letter_spacing: 4.0, ..TextStyle::default() },
        ),
        (
            "text.retro.glow",
            "Retro Glow",
            TextStyle {
                color: hex("#ff6ec7"),
                glow: GlowStyle { enabled: true, color: hex("#7a5cff"), intensity: 1.2, radius: 26.0 },
                bold: true,
                ..TextStyle::default()
            },
        ),
    ];
    for (id, name, mut style) in specials {
        style.preset_id = Some(id.to_owned());
        out.push(TextPreset { id: id.into(), name: name.into(), style });
    }
    out
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TemplateLayer {
    pub text: String,
    pub preset: String,
    pub font_size: f32,
    pub position: Vec2,
    pub anim_in: Option<String>,
    pub anim_out: Option<String>,
    /// Start offset and duration in seconds.
    pub start: f32,
    pub duration: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TextTemplate {
    pub id: String,
    pub name: String,
    pub category: String,
    pub layers: Vec<TemplateLayer>,
}

fn layer(text: &str, preset: &str, size: f32, y: f32, anim_in: &str, start: f32, duration: f32) -> TemplateLayer {
    TemplateLayer {
        text: text.into(),
        preset: preset.into(),
        font_size: size,
        position: Vec2::new(0.0, y),
        anim_in: Some(anim_in.into()),
        anim_out: Some("textFadeOut".into()),
        start,
        duration,
    }
}

/// ≥ 10 multi-layer templates.
pub fn templates() -> Vec<TextTemplate> {
    let t = |id: &str, name: &str, cat: &str, layers: Vec<TemplateLayer>| TextTemplate {
        id: id.into(),
        name: name.into(),
        category: cat.into(),
        layers,
    };
    vec![
        t(
            "tpl.title.bold",
            "Bold Title",
            "Titles",
            vec![
                layer("YOUR TITLE", "text.pop.snow", 120.0, -0.1, "popUp", 0.0, 4.0),
                layer("subtitle goes here", "text.subtitle.snow", 52.0, 0.15, "textSlideU", 0.3, 3.7),
            ],
        ),
        t(
            "tpl.title.neon",
            "Neon Night",
            "Titles",
            vec![
                layer("NEON", "text.neon.cyan", 150.0, -0.05, "textFlickerLoop", 0.0, 4.0),
                layer("night vibes", "text.neon.rose", 60.0, 0.2, "textFade", 0.5, 3.5),
            ],
        ),
        t(
            "tpl.lower.third",
            "Lower Third",
            "Lower thirds",
            vec![
                layer("Jane Doe", "text.box.cyan", 64.0, 0.62, "textSlideL", 0.0, 4.0),
                layer("Director", "text.subtitle.snow", 44.0, 0.75, "textSlideL", 0.2, 3.8),
            ],
        ),
        t(
            "tpl.lower.minimal",
            "Minimal Lower Third",
            "Lower thirds",
            vec![layer("Location", "text.solid.snow", 56.0, 0.7, "textSpread", 0.0, 4.0)],
        ),
        t(
            "tpl.intro.countdown",
            "Countdown",
            "Intro",
            vec![
                layer("3", "text.pop.sunset", 220.0, 0.0, "popUp", 0.0, 1.0),
                layer("2", "text.pop.sunset", 220.0, 0.0, "popUp", 1.0, 1.0),
                layer("1", "text.pop.sunset", 220.0, 0.0, "popUp", 2.0, 1.0),
            ],
        ),
        t(
            "tpl.intro.typewriter",
            "Typewriter Intro",
            "Intro",
            vec![layer("Once upon a time...", "text.mono.typewriter", 72.0, 0.0, "typewriter", 0.0, 4.0)],
        ),
        t(
            "tpl.outro.subscribe",
            "Thanks for Watching",
            "Outro",
            vec![
                layer("THANKS FOR WATCHING", "text.outline.snow", 90.0, -0.1, "letterRise", 0.0, 4.0),
                layer("see you next time", "text.gradient.cyan", 54.0, 0.15, "textFade", 0.6, 3.4),
            ],
        ),
        t(
            "tpl.vlog.date",
            "Vlog Date",
            "Vlog",
            vec![
                layer("DAY 01", "text.headline.heavy", 130.0, -0.08, "textZoom", 0.0, 3.0),
                layer("SUMMER TRIP", "text.box.sunset", 56.0, 0.14, "textSlideU", 0.2, 2.8),
            ],
        ),
        t(
            "tpl.quote",
            "Quote",
            "Social",
            vec![
                layer("\u{201c}Make it simple.\u{201d}", "text.classic.serif", 84.0, -0.05, "textBlur", 0.0, 4.0),
                layer("— someone wise", "text.subtitle.snow", 44.0, 0.15, "textFade", 0.8, 3.2),
            ],
        ),
        t(
            "tpl.sale",
            "Sale Badge",
            "Social",
            vec![
                layer("SALE", "text.pop.rose", 160.0, -0.05, "textBounce", 0.0, 3.0),
                layer("50% OFF", "text.box.lime", 70.0, 0.2, "popUp", 0.3, 2.7),
            ],
        ),
        t(
            "tpl.retro",
            "Retro Wave",
            "Titles",
            vec![layer("RETRO", "text.retro.glow", 140.0, 0.0, "textGlitchOut", 0.0, 3.5)],
        ),
        t(
            "tpl.chapter",
            "Chapter",
            "Vlog",
            vec![
                layer("CHAPTER ONE", "text.solid.snow", 48.0, -0.08, "textSpread", 0.0, 3.0),
                layer("The Beginning", "text.classic.serif", 90.0, 0.06, "textFade", 0.3, 2.7),
            ],
        ),
    ]
}

/// Bubble shapes drawn behind text (renderer: `text::rasterize`).
pub const BUBBLES: [(&str, &str); 12] = [
    ("rounded", "Rounded"),
    ("pill", "Pill"),
    ("speech", "Speech"),
    ("speechLeft", "Speech (left)"),
    ("thought", "Thought"),
    ("burst", "Burst"),
    ("banner", "Banner"),
    ("tag", "Tag"),
    ("hexagon", "Hexagon"),
    ("circle", "Circle"),
    ("underline", "Underline"),
    ("brackets", "Brackets"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts() {
        assert!(presets().len() >= 40);
        assert!(templates().len() >= 10);
        assert_eq!(BUBBLES.len(), 12);
        let ids: std::collections::HashSet<String> = presets().into_iter().map(|p| p.id).collect();
        for t in templates() {
            for l in t.layers {
                assert!(ids.contains(&l.preset), "{} uses missing preset {}", t.id, l.preset);
                for a in [l.anim_in, l.anim_out].into_iter().flatten() {
                    assert!(cl_model::animations::exists(&a), "{} uses missing animation {a}", t.id);
                }
            }
        }
    }
}
