//! Font database: system, bundled and imported fonts, families and scripts.

use crate::colr::{self, ColrImage};
use cl_model::TextStyle;
use cosmic_text::{Attrs, Family, FontSystem, Style, SwashCache, Weight};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

pub(super) struct Engine {
    pub fonts: FontSystem,
    pub cache: SwashCache,
    /// Cached COLRv1/COLRv0 color glyph rasters keyed by `(font_id, glyph_id, size_px_x4)`.
    pub colr_cache: HashMap<(cosmic_text::fontdb::ID, u16, u32), Option<ColrImage>>,
}

/// Directories of user-imported fonts (loaded at start and on reload).
fn user_dirs() -> &'static Mutex<Vec<PathBuf>> {
    static D: OnceLock<Mutex<Vec<PathBuf>>> = OnceLock::new();
    D.get_or_init(|| Mutex::new(Vec::new()))
}

/// Picks the first candidate family that actually exists in `db`.
fn pick_existing_family<'a>(db: &cosmic_text::fontdb::Database, candidates: &[&'a str]) -> Option<&'a str> {
    candidates
        .iter()
        .copied()
        .find(|name| db.faces().any(|f| f.families.iter().any(|(fam, _)| fam.eq_ignore_ascii_case(name))))
}

fn configure_generic_families(db: &mut cosmic_text::fontdb::Database) {
    // cosmic-text defaults to "Open Sans" and "DejaVu Serif", which are absent
    // on many Linux distros (e.g. Fedora), causing Sans and Serif to fall back
    // to the exact same face. Bind each generic family to a font that is
    // actually present in the loaded database.
    if let Some(sans) = pick_existing_family(
        db,
        &["Noto Sans", "Liberation Sans", "DejaVu Sans", "Adwaita Sans", "Inter", "Roboto", "Cantarell", "Droid Sans"],
    ) {
        db.set_sans_serif_family(sans);
    }
    if let Some(serif) = pick_existing_family(
        db,
        &["Noto Serif", "Liberation Serif", "DejaVu Serif", "Caladea", "Nimbus Roman", "C059", "Playfair Display"],
    ) {
        db.set_serif_family(serif);
    }
    if let Some(mono) = pick_existing_family(
        db,
        &[
            "Noto Sans Mono",
            "Liberation Mono",
            "DejaVu Sans Mono",
            "Adwaita Mono",
            "Source Code Pro",
            "JetBrains Mono",
            "Nimbus Mono PS",
        ],
    ) {
        db.set_monospace_family(mono);
    }
}

fn build_font_system() -> FontSystem {
    // `FontSystem::new` loads every system font fontconfig knows about
    // (`/usr/share/fonts`, `~/.local/share/fonts`, ...).
    let mut fonts = FontSystem::new();
    let bundled: Vec<PathBuf> = font_dirs().into_iter().filter(|d| d.is_dir()).collect();
    for dir in &bundled {
        fonts.db_mut().load_fonts_dir(dir);
    }
    prefer_bundled_faces(fonts.db_mut(), &bundled);
    let user = user_dirs().lock().map_or_default(|d| d.clone());
    for dir in user {
        if dir.is_dir() {
            fonts.db_mut().load_fonts_dir(&dir);
        }
    }
    configure_generic_families(fonts.db_mut());
    fonts
}

/// Removes system faces whose family is also provided by a bundled font, so
/// bundled fonts render identically on every OS. (E.g. Ubuntu's bitmap
/// "Noto Color Emoji" would otherwise shadow the bundled COLRv1 build and
/// emoji stickers would come out monochrome.)
fn prefer_bundled_faces(db: &mut cosmic_text::fontdb::Database, bundled: &[PathBuf]) {
    use cosmic_text::fontdb::Source;
    let path_of = |src: &Source| -> Option<PathBuf> {
        match src {
            Source::File(p) | Source::SharedFile(p, _) => Some(p.clone()),
            Source::Binary(_) => None,
        }
    };
    let is_bundled = |src: &Source| path_of(src).is_some_and(|p| bundled.iter().any(|d| p.starts_with(d)));
    let families: std::collections::HashSet<String> = db
        .faces()
        .filter(|f| is_bundled(&f.source))
        .flat_map(|f| f.families.iter().map(|(n, _)| n.to_lowercase()))
        .collect();
    let shadowed: Vec<_> = db
        .faces()
        .filter(|f| !is_bundled(&f.source) && f.families.iter().any(|(n, _)| families.contains(&n.to_lowercase())))
        .map(|f| f.id)
        .collect();
    for id in shadowed {
        db.remove_face(id);
    }
}

pub(super) fn engine() -> &'static Mutex<Engine> {
    static E: OnceLock<Mutex<Engine>> = OnceLock::new();
    E.get_or_init(|| {
        Mutex::new(Engine { fonts: build_font_system(), cache: SwashCache::new(), colr_cache: HashMap::new() })
    })
}

/// Directories containing bundled fonts (`assets/fonts`).
pub fn font_dirs() -> Vec<std::path::PathBuf> {
    let mut v = Vec::new();
    if let Ok(d) = std::env::var("FLICKLINE_ASSETS") {
        v.push(Path::new(&d).join("fonts"));
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        for rel in [
            "fonts",
            "assets/fonts",
            "../assets/fonts",
            "../share/flickline/fonts",
            "../share/Flickline/fonts",
            "../lib/flickline/fonts",
            "../lib/Flickline/fonts",
        ] {
            let p = dir.join(rel);
            if p.is_dir() {
                v.push(p);
            }
        }
    }
    v.push(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/fonts"));
    v
}

/// Resolves a relative font path inside the bundled font directories (for `@font-face` preview serving).
pub fn find_bundled_font(rel_path: &str) -> Option<PathBuf> {
    if rel_path.contains("..") || rel_path.starts_with('/') || rel_path.contains('\\') {
        return None;
    }
    for dir in font_dirs() {
        let candidate = dir.join(rel_path);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Registers a directory of user fonts (e.g. `<data>/fonts`). Fonts in it
/// are available immediately and after every [`reload_fonts`].
pub fn add_user_font_dir(dir: &Path) {
    if let Ok(mut d) = user_dirs().lock() {
        if d.iter().any(|x| x == dir) {
            return;
        }
        d.push(dir.to_path_buf());
    }
    if dir.is_dir()
        && let Ok(mut e) = engine().lock()
    {
        e.fonts.db_mut().load_fonts_dir(dir);
    }
    invalidate_catalog();
}

/// Rescans system and user fonts (picks up fonts installed while running).
pub fn reload_fonts() {
    let fonts = build_font_system();
    if let Ok(mut e) = engine().lock() {
        e.fonts = fonts;
        e.cache = SwashCache::new();
        e.colr_cache.clear();
    }
    invalidate_catalog();
}

/// Font file extensions the engine can load.
pub const FONT_EXTENSIONS: &[&str] = &["ttf", "otf", "ttc", "otc"];

/// Family names contained in a font file (validates that it parses).
pub fn font_file_families(path: &Path) -> Result<Vec<String>, String> {
    let mut db = cosmic_text::fontdb::Database::new();
    db.load_font_file(path).map_err(|e| e.to_string())?;
    let mut names: Vec<String> = db.faces().filter_map(|f| f.families.first().map(|(n, _)| n.clone())).collect();
    names.sort();
    names.dedup();
    if names.is_empty() {
        return Err(format!("{} is not a supported font (TrueType/OpenType)", path.display()));
    }
    Ok(names)
}

/// Loads one font file into the running engine.
pub fn load_font_file(path: &Path) -> Result<Vec<String>, String> {
    let names = font_file_families(path)?;
    let mut e = engine().lock().map_err(|_| "font engine unavailable".to_owned())?;
    e.fonts.db_mut().load_font_file(path).map_err(|err| err.to_string())?;
    drop(e);
    invalidate_catalog();
    Ok(names)
}

/// Names of all font families available (system + bundled), sorted.
pub fn font_families() -> Vec<String> {
    font_catalog().into_iter().map(|f| f.family).collect()
}

/// A font family with the writing systems it covers.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FontInfo {
    pub family: String,
    /// Scripts with glyph coverage: `latin`, `arabic`, `hebrew`, `cyrillic`,
    /// `greek`, `devanagari`, `thai`, `cjk`, `japanese`, `korean`.
    pub scripts: Vec<String>,
    pub monospace: bool,
    /// File name inside a user font directory (imported fonts), for previews.
    pub user_file: Option<String>,
    /// Relative path inside the bundled `assets/fonts/` directory, for UI `@font-face` previews.
    #[serde(default)]
    pub bundled_file: Option<String>,
    /// Number of faces (weights/styles) in the family.
    pub faces: u32,
}

const SCRIPT_PROBES: &[(&str, &[char])] = &[
    ("latin", &['a', 'Z']),
    ("arabic", &['\u{0628}', '\u{0644}']),
    ("hebrew", &['\u{05D0}']),
    ("cyrillic", &['\u{0416}']),
    ("greek", &['\u{03A9}']),
    ("devanagari", &['\u{0915}']),
    ("thai", &['\u{0E01}']),
    ("cjk", &['\u{4E2D}']),
    ("japanese", &['\u{3042}']),
    ("korean", &['\u{D55C}']),
];

fn catalog_cell() -> &'static Mutex<Option<Vec<FontInfo>>> {
    static C: OnceLock<Mutex<Option<Vec<FontInfo>>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(None))
}

fn invalidate_catalog() {
    super::layout::clear_cache();
    if let Ok(mut c) = catalog_cell().lock() {
        *c = None;
    }
}

/// All font families with script coverage, sorted by name (cached until the
/// font set changes).
pub fn font_catalog() -> Vec<FontInfo> {
    if let Some(c) = catalog_cell().lock().ok().and_then(|c| c.clone()) {
        return c;
    }
    let user = user_dirs().lock().map_or_default(|d| d.clone());
    let bundled_dirs: Vec<PathBuf> = font_dirs().into_iter().filter(|d| d.is_dir()).collect();
    let Ok(e) = engine().lock() else { return Vec::new() };
    let db = e.fonts.db();
    let mut by_family: std::collections::BTreeMap<String, FontInfo> = std::collections::BTreeMap::new();
    for face in db.faces() {
        let Some((name, _)) = face.families.first() else { continue };
        if name.starts_with('.') {
            continue;
        }
        let path = match &face.source {
            cosmic_text::fontdb::Source::File(p) | cosmic_text::fontdb::Source::SharedFile(p, _) => Some(p.clone()),
            cosmic_text::fontdb::Source::Binary(_) => None,
        };
        let user_file = path
            .as_ref()
            .filter(|p| user.iter().any(|d| p.starts_with(d)))
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned());
        let bundled_file = path.as_ref().and_then(|p| {
            bundled_dirs.iter().find_map(|d| p.strip_prefix(d).ok().map(|rel| rel.to_string_lossy().replace('\\', "/")))
        });
        let scripts = db
            .with_face_data(face.id, |data, index| {
                use cosmic_text::skrifa::MetadataProvider;
                let Ok(font) = cosmic_text::skrifa::FontRef::from_index(data, index) else { return Vec::new() };
                let cmap = font.charmap();
                SCRIPT_PROBES
                    .iter()
                    .filter(|(_, chars)| chars.iter().all(|c| cmap.map(*c).is_some()))
                    .map(|(s, _)| (*s).to_owned())
                    .collect()
            })
            .unwrap_or_default();
        if let Some(info) = by_family.get_mut(name) {
            info.faces += 1;
            for sc in scripts {
                if !info.scripts.contains(&sc) {
                    info.scripts.push(sc);
                }
            }
            if info.user_file.is_none() && user_file.is_some() {
                info.user_file = user_file;
            }
            if info.bundled_file.is_none() && bundled_file.is_some() {
                info.bundled_file = bundled_file;
            }
            continue;
        }
        by_family.insert(
            name.clone(),
            FontInfo { family: name.clone(), scripts, monospace: face.monospaced, user_file, bundled_file, faces: 1 },
        );
    }
    let list: Vec<FontInfo> = by_family.into_values().collect();
    drop(e);
    if let Ok(mut c) = catalog_cell().lock() {
        *c = Some(list.clone());
    }
    list
}

fn family_of(name: &str) -> Family<'_> {
    match name {
        "" | "Sans" | "sans-serif" => Family::SansSerif,
        "Serif" | "serif" => Family::Serif,
        "Monospace" | "monospace" => Family::Monospace,
        other => Family::Name(other),
    }
}

/// Builds `cosmic_text::Attrs` for `style` against `db`, ensuring single-weight
/// or display fonts are never rejected by cosmic-text's strict weight matcher.
/// Returns `(attrs, needs_faux_bold)`.
pub(super) fn resolve_attrs<'a>(db: &cosmic_text::fontdb::Database, style: &'a TextStyle) -> (Attrs<'a>, bool) {
    let family = family_of(&style.font_family);
    let desired_weight = if style.bold { Weight::BOLD } else { Weight::NORMAL };
    let desired_style = if style.italic { Style::Italic } else { Style::Normal };
    let query = cosmic_text::fontdb::Query {
        families: &[family],
        weight: desired_weight,
        stretch: cosmic_text::Stretch::Normal,
        style: desired_style,
    };
    let mut weight = desired_weight;
    let mut faux_bold = false;
    if let Some(id) = db.query(&query)
        && let Some(face) = db.face(id)
    {
        let var_covers = db
            .with_face_data(id, |data, index| {
                use cosmic_text::skrifa::MetadataProvider;
                let font = cosmic_text::skrifa::FontRef::from_index(data, index).ok()?;
                let axis = font.axes().get_by_tag(cosmic_text::skrifa::Tag::new(b"wght"))?;
                let w = f32::from(desired_weight.0);
                Some(w >= axis.min_value() && w <= axis.max_value())
            })
            .flatten()
            .unwrap_or(false);
        if face.weight != desired_weight && !var_covers {
            // cosmic-text's `default_font_match_key` requires exact weight match
            // (or variable wght coverage) and otherwise discards the chosen family
            // and falls back to the default sans font. Pass the face's actual
            // weight so the user's chosen typeface is ALWAYS used.
            weight = face.weight;
            if style.bold && face.weight.0 < 600 {
                faux_bold = true;
            }
        }
    }
    let mut attrs = Attrs::new().family(family).weight(weight);
    if style.italic {
        attrs = attrs.style(Style::Italic);
    }
    if style.letter_spacing != 0.0 {
        attrs = attrs.letter_spacing(style.letter_spacing / 100.0);
    }
    (attrs, faux_bold)
}

/// Checks if a glyph in `fonts` has a `COLR` (v0/v1) color table and rasterizes
/// it with caching. This enables full-color `Noto-COLRv1.ttf` emoji on Linux.
pub(super) fn get_colr_image<'a>(
    fonts: &FontSystem,
    colr_cache: &'a mut HashMap<(cosmic_text::fontdb::ID, u16, u32), Option<ColrImage>>,
    font_id: cosmic_text::fontdb::ID,
    glyph_id: u16,
    font_px: f32,
) -> Option<&'a ColrImage> {
    let size_key = (font_px * 4.0).round().max(1.0) as u32;
    let key = (font_id, glyph_id, size_key);
    if colr_cache.len() > 2048 && !colr_cache.contains_key(&key) {
        colr_cache.clear();
    }
    colr_cache
        .entry(key)
        .or_insert_with(|| {
            fonts
                .db()
                .with_face_data(font_id, |data, index| colr::render_colr_glyph(data, index, glyph_id, font_px))
                .flatten()
        })
        .as_ref()
}

/// Color emoji families, most preferred first (the bundled COLRv1 font first).
const EMOJI_FAMILIES: [&str; 3] = ["Noto Color Emoji", "Segoe UI Emoji", "Apple Color Emoji"];

pub(super) fn emoji_family(db: &cosmic_text::fontdb::Database) -> Option<&'static str> {
    EMOJI_FAMILIES.into_iter().find(|f| db.faces().any(|face| face.families.iter().any(|(n, _)| n == f)))
}

/// Pictographs with default emoji presentation.
fn is_emoji_base(c: char) -> bool {
    matches!(u32::from(c),
        0x1F000..=0x1FAFF | 0x231A | 0x231B | 0x23E9..=0x23F3 | 0x23F8..=0x23FA | 0x2B50 | 0x2B55 | 0x2B1B | 0x2B1C)
}

/// Joins an emoji sequence (ZWJ, variation selector, skin tones, keycap, tags).
fn is_emoji_joiner(c: char) -> bool {
    matches!(u32::from(c), 0x200D | 0xFE0F | 0x1F3FB..=0x1F3FF | 0x20E3 | 0xE0020..=0xE007F)
}

/// Splits text into (segment, is_emoji) runs. Text symbols (U+2600–U+27BF,
/// e.g. ✓ ★) count as emoji only when followed by the emoji selector U+FE0F.
pub(super) fn emoji_runs(text: &str) -> Vec<(&str, bool)> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut runs: Vec<(usize, usize, bool)> = Vec::new();
    for (i, &(b, c)) in chars.iter().enumerate() {
        let next = chars.get(i + 1).map(|x| x.1);
        let in_emoji = runs.last().is_some_and(|r| r.2);
        let emoji = is_emoji_base(c)
            || (matches!(u32::from(c), 0x2600..=0x27BF) && next == Some('\u{FE0F}'))
            || (in_emoji && (is_emoji_joiner(c) || (chars.get(i.wrapping_sub(1)).is_some_and(|p| p.1 == '\u{200D}'))));
        let end = b + c.len_utf8();
        match runs.last_mut() {
            Some(r) if r.2 == emoji => r.1 = end,
            _ => runs.push((b, end, emoji)),
        }
    }
    runs.into_iter().map(|(a, b, e)| (&text[a..b], e)).collect()
}
