//! Built-in sticker catalog (§17.8). Built-in stickers are glyphs rendered
//! by the text engine (emoji via the system's Noto Emoji font, symbols and
//! shapes via any font), so no third-party image assets are bundled.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sticker {
    /// `builtin:<glyph>`.
    pub id: String,
    pub category: String,
    pub glyph: String,
    /// Suggested combo animation for "Animated" stickers.
    pub animation: Option<String>,
}

const EMOJI: &str = "😀😃😄😁😆😅😂🤣😊😇🙂🙃😉😌😍🥰😘😗😙😚😋😛😝😜🤪🤨🧐🤓😎🥳😏😒😞😔😟😕🙁😣😖😫😩🥺😢😭😤😠😡🤬🤯😳🥵🥶😱😨😰😥😓🤗🤔🤭🤫🤥😶😐😑😬🙄😯😦😧😮😲🥱😴🤤😪😵🤐🥴🤢🤮🤧😷🤒🤕🤑🤠😈👿👹👺🤡💩👻💀👽👾🤖🎃😺😸😹😻😼😽🙀😿😾👋🤚🖐✋🖖👌🤏✌🤞🤟🤘🤙👈👉👆👇☝👍👎✊👊🤛🤜👏🙌👐🤲🙏💪🦾🔥✨🌟💫⭐🌈☀🌙⚡❄☔🌸🌺🌻🌹🍀🍁🍂🍕🍔🍟🌮🍩🍪🎂🍰🧁🍦🍓🍉🍒🍑🥑☕🍷🍺🎉🎊🎈🎁🎀🏆🥇🎵🎶🎤🎧🎬📷💡💎💰📌📍✅❌❓❗💯💥💢💤💬💭";
const SHAPES: &str = "●○◆◇■□▲△▼▽★☆♥♡♦♣♠✦✧✪✿❀❖◉◎⬤⬟⬢⬣";
const ARROWS: &str = "←↑→↓↖↗↘↙↔↕⇦⇧⇨⇩➜➔➝➞➟➠➡⬅⬆⬇⤴⤵↩↪⟲⟳";
const BADGES: &str = "✔✖✓✗☑☒⚠⛔🆕🆒🆗🆙🔝🔞🔴🟠🟡🟢🔵🟣⚫⚪🏷🔖📢📣";

/// The full catalog (~300 stickers).
pub fn catalog() -> Vec<Sticker> {
    let mut out = Vec::new();
    for (cat, set) in [("Emoji", EMOJI), ("Shapes", SHAPES), ("Arrows", ARROWS), ("Badges", BADGES)] {
        for ch in set.chars() {
            out.push(Sticker {
                id: format!("builtin:{ch}"),
                category: cat.into(),
                glyph: ch.to_string(),
                animation: None,
            });
        }
    }
    for (g, anim) in [
        ("❤", "comboHeartbeat"),
        ("⭐", "comboSpin"),
        ("🔥", "comboFlicker"),
        ("👉", "comboSlideLR"),
        ("🎉", "comboBounce"),
        ("💡", "comboPulse"),
        ("⬇", "comboFloat"),
        ("✨", "comboBreath"),
        ("😂", "comboShake"),
        ("🎵", "comboSway"),
    ] {
        out.push(Sticker {
            id: format!("builtin:{g}"),
            category: "Animated".into(),
            glyph: g.into(),
            animation: Some(anim.into()),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn catalog_size() {
        let c = super::catalog();
        assert!(c.len() >= 250, "{}", c.len());
        assert!(
            c.iter()
                .filter(|s| s.category == "Animated")
                .all(|s| s.animation.as_deref().is_some_and(cl_model::animations::exists))
        );
    }
}
