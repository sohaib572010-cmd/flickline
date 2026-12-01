//! Text rasterization (§9.6): cosmic-text shaping + swash glyph coverage,
//! then fill/gradient, stroke and glow (Euclidean distance transform),
//! shadow (separable box blur) and a rounded background box. Per-glyph
//! animation (typewriter, rise, pop, wave, spread) is applied at raster time.
//!
//! Output is straight-alpha sRGB RGBA8, uploaded as an `Rgba8UnormSrgb`
//! texture by the compositor.

use crate::colr::{self, ColrImage};
use cl_core::Color;
use cl_model::animations::{AnimSample, GlyphMode};
use cl_model::{TextAlign, TextStyle};
use cosmic_text::{
    Align, Attrs, Buffer, Family, FontSystem, Metrics, Shaping, Style, SwashCache, SwashContent, Weight,
};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

/// A rasterized text block.
#[derive(Debug, Clone)]
pub struct TextRaster {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    /// Pixels per 1080p-reference canvas pixel used for this raster.
    pub scale: f32,
}

struct Engine {
    fonts: FontSystem,
    cache: SwashCache,
    /// Cached COLRv1/COLRv0 color glyph rasters keyed by `(font_id, glyph_id, size_px_x4)`.
    colr_cache: HashMap<(cosmic_text::fontdb::ID, u16, u32), Option<ColrImage>>,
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

fn engine() -> &'static Mutex<Engine> {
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

/// Cache key for a raster.
pub fn raster_key(content: &str, style: &TextStyle, scale: f32, anim: &AnimSample) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    content.hash(&mut h);
    if let Ok(s) = serde_json::to_string(style) {
        s.hash(&mut h);
    }
    ((scale * 64.0).round() as i64).hash(&mut h);
    if anim.glyph != GlyphMode::None {
        ((anim.reveal * 240.0).round() as i64).hash(&mut h);
        ((anim.phase * 240.0).round() as i64).hash(&mut h);
        format!("{:?}", anim.glyph).hash(&mut h);
    }
    h.finish()
}

#[derive(Clone, Copy)]
struct Rgbaf {
    r: f32,
    g: f32,
    b: f32,
    a: f32,
}

fn over(dst: &mut [f32; 4], src: Rgbaf) {
    let a = src.a + dst[3] * (1.0 - src.a);
    if a <= 1e-6 {
        *dst = [0.0; 4];
        return;
    }
    let k = dst[3] * (1.0 - src.a);
    dst[0] = (src.r * src.a + dst[0] * k) / a;
    dst[1] = (src.g * src.a + dst[1] * k) / a;
    dst[2] = (src.b * src.a + dst[2] * k) / a;
    dst[3] = a;
}

/// 1D squared distance transform (Felzenszwalb & Huttenlocher).
fn edt_1d(f: &[f32], d: &mut [f32], v: &mut [usize], z: &mut [f32]) {
    let n = f.len();
    if n == 0 {
        return;
    }
    let mut k = 0usize;
    v[0] = 0;
    z[0] = f32::NEG_INFINITY;
    z[1] = f32::INFINITY;
    for q in 1..n {
        loop {
            let vk = v[k];
            let s = ((f[q] + (q * q) as f32) - (f[vk] + (vk * vk) as f32)) / (2.0 * q as f32 - 2.0 * vk as f32);
            if s <= z[k] && k > 0 {
                k -= 1;
                continue;
            }
            if s <= z[k] {
                v[0] = q;
                z[0] = f32::NEG_INFINITY;
                z[1] = f32::INFINITY;
                k = 0;
                break;
            }
            k += 1;
            v[k] = q;
            z[k] = s;
            z[k + 1] = f32::INFINITY;
            break;
        }
    }
    k = 0;
    for (q, dq) in d.iter_mut().enumerate().take(n) {
        while z[k + 1] < q as f32 {
            k += 1;
        }
        let vk = v[k];
        let dx = q as f32 - vk as f32;
        *dq = dx * dx + f[vk];
    }
}

/// Euclidean distance (pixels) from each pixel to the nearest "inside" pixel.
fn distance_field(mask: &[f32], w: usize, h: usize) -> Vec<f32> {
    let inf = 1e20f32;
    let mut grid: Vec<f32> = mask.iter().map(|&m| if m >= 0.5 { 0.0 } else { inf }).collect();
    let n = w.max(h);
    let mut f = vec![0.0f32; n];
    let mut d = vec![0.0f32; n];
    let mut v = vec![0usize; n];
    let mut z = vec![0.0f32; n + 1];
    for x in 0..w {
        for y in 0..h {
            f[y] = grid[y * w + x];
        }
        edt_1d(&f[..h], &mut d[..h], &mut v[..h], &mut z[..=h]);
        for y in 0..h {
            grid[y * w + x] = d[y];
        }
    }
    for y in 0..h {
        f[..w].copy_from_slice(&grid[y * w..(y + 1) * w]);
        edt_1d(&f[..w], &mut d[..w], &mut v[..w], &mut z[..=w]);
        for x in 0..w {
            grid[y * w + x] = d[x].sqrt();
        }
    }
    grid
}

/// Three-pass box blur approximating a gaussian of `radius`.
fn blur(src: &[f32], w: usize, h: usize, radius: f32) -> Vec<f32> {
    let r = (radius / 1.7).round().max(0.0) as usize;
    let mut a = src.to_vec();
    if r == 0 {
        return a;
    }
    let mut b = vec![0.0f32; a.len()];
    for _ in 0..3 {
        // horizontal
        for y in 0..h {
            let row = &a[y * w..(y + 1) * w];
            let mut acc = 0.0;
            for v in &row[..=r.min(w - 1)] {
                acc += v;
            }
            acc += row[0] * r as f32;
            for x in 0..w {
                b[y * w + x] = acc / (2 * r + 1) as f32;
                let add = row[(x + r + 1).min(w - 1)];
                let sub = row[x.saturating_sub(r)];
                acc += add - sub;
            }
        }
        // vertical
        for x in 0..w {
            let mut acc = 0.0;
            for i in 0..=r.min(h - 1) {
                acc += b[i * w + x];
            }
            acc += b[x] * r as f32;
            for y in 0..h {
                a[y * w + x] = acc / (2 * r + 1) as f32;
                let add = b[(y + r + 1).min(h - 1) * w + x];
                let sub = b[y.saturating_sub(r) * w + x];
                acc += add - sub;
            }
        }
    }
    a
}

fn rounded_rect_alpha(x: f32, y: f32, x0: f32, y0: f32, x1: f32, y1: f32, r: f32) -> f32 {
    let cx = f32::midpoint(x0, x1);
    let cy = f32::midpoint(y0, y1);
    let hx = (x1 - x0) * 0.5;
    let hy = (y1 - y0) * 0.5;
    let qx = (x - cx).abs() - hx + r;
    let qy = (y - cy).abs() - hy + r;
    let d = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - r;
    (0.5 - d).clamp(0.0, 1.0)
}

/// Quantizes the raster scale *upwards* to quarter-octave steps
/// (…, 0.84, 1.0, 1.19, 1.41, …) so interactive scaling reuses cached GPU
/// textures, while text is always rasterized at or above its display size and
/// only ever downsampled (by at most ~19%) — never stretched and blurred.
/// Small text is supersampled from at least 0.5 for smoother anti-aliasing.
pub fn quantize_scale(raw: f32) -> f32 {
    let raw = if raw.is_finite() { raw.clamp(0.5, 16.0) } else { 1.0 };
    let q = (raw.log2() * 4.0 - 1e-4).ceil() / 4.0;
    (2f32.powf(q) * 1000.0).round() / 1000.0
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
fn resolve_attrs<'a>(db: &cosmic_text::fontdb::Database, style: &'a TextStyle) -> (Attrs<'a>, bool) {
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
fn get_colr_image<'a>(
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

fn compute_margin(style: &TextStyle, scale: f32, font_px: f32, anim: &AnimSample) -> f32 {
    let stroke_w = if style.stroke.enabled { style.stroke.width * scale } else { 0.0 };
    let shadow_extent =
        if style.shadow.enabled { (style.shadow.distance + style.shadow.blur * 2.0) * scale } else { 0.0 };
    let glow_extent = if style.glow.enabled { style.glow.radius * scale * 1.5 } else { 0.0 };
    let (bg_px, bg_py) = if style.background.enabled {
        (style.background.padding_x * scale, style.background.padding_y * scale)
    } else {
        (0.0, 0.0)
    };
    let wave_extra = if anim.glyph == GlyphMode::Wave || anim.glyph == GlyphMode::Rise { font_px * 0.4 } else { 0.0 };
    (stroke_w + shadow_extent.max(glow_extent) + (4.0 * scale).max(2.0)).max(bg_px.max(bg_py) + (2.0 * scale).max(2.0))
        + wave_extra
}

/// Exact base (scale = 1) dimensions in canvas pixels for a text layer,
/// matching what [`rasterize`] + `Renderer::text_source` draw.
pub fn measure_base(content: &str, style: &TextStyle, canvas_w: u32, canvas_h: u32) -> (f32, f32) {
    let ref_k = (canvas_w.min(canvas_h) as f32) / 1080.0;
    let font_px = style.font_size.max(1.0);
    let line_px = font_px * style.line_spacing.max(0.5);
    let Ok(mut guard) = engine().lock() else {
        return (font_px * 4.0 * ref_k, line_px * ref_k);
    };
    let Engine { fonts, .. } = &mut *guard;
    let mut buffer = Buffer::new(fonts, Metrics::new(font_px, line_px));
    let (attrs, _) = resolve_attrs(fonts.db(), style);
    let align = match style.align {
        TextAlign::Left => Align::Left,
        TextAlign::Center => Align::Center,
        TextAlign::Right => Align::Right,
    };
    buffer.set_size(None, None);
    let cased = style.case.apply(content);
    let text = if cased.is_empty() { " " } else { cased.as_str() };
    set_text_emoji_aware(&mut buffer, fonts, text, &attrs, align);
    buffer.shape_until_scroll(fonts, false);
    let mut text_w: f32 = 0.0;
    let mut text_h: f32 = 0.0;
    for run in buffer.layout_runs() {
        text_w = text_w.max(run.line_w);
        text_h = text_h.max(run.line_top + run.line_height);
    }
    if text_w <= 0.0 {
        text_w = font_px * 0.3;
    }
    let margin = compute_margin(style, 1.0, font_px, &AnimSample::default());
    let w = (text_w + 2.0 * margin).ceil();
    let h = (text_h + 2.0 * margin).ceil();
    (w * ref_k, h * ref_k)
}

/// Color emoji families, most preferred first (the bundled COLRv1 font first).
const EMOJI_FAMILIES: [&str; 3] = ["Noto Color Emoji", "Segoe UI Emoji", "Apple Color Emoji"];

fn emoji_family(db: &cosmic_text::fontdb::Database) -> Option<&'static str> {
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
fn emoji_runs(text: &str) -> Vec<(&str, bool)> {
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

/// `Buffer::set_text`, but emoji runs use the color emoji font explicitly.
/// Generic fallback would otherwise pick a monochrome font that happens to
/// contain emoticons (DejaVu Sans on Debian/Ubuntu) before any emoji font.
fn set_text_emoji_aware(buffer: &mut Buffer, fonts: &FontSystem, text: &str, attrs: &Attrs<'_>, align: Align) {
    let runs = emoji_runs(text);
    match emoji_family(fonts.db()) {
        Some(fam) if runs.iter().any(|r| r.1) => {
            let emoji_attrs = attrs.clone().family(cosmic_text::Family::Name(fam));
            let spans = runs.into_iter().map(|(t, e)| (t, if e { emoji_attrs.clone() } else { attrs.clone() }));
            buffer.set_rich_text(spans, attrs, Shaping::Advanced, Some(align));
        }
        _ => buffer.set_text(text, attrs, Shaping::Advanced, Some(align)),
    }
}

/// Rasterizes `content` with `style`. `scale` = output pixels per reference
/// (1080p canvas) pixel.
pub fn rasterize(content: &str, style: &TextStyle, scale: f32, anim: &AnimSample) -> Option<TextRaster> {
    let scale = scale.clamp(0.05, 16.0);
    let font_px = (style.font_size * scale).max(1.0);
    let line_px = font_px * style.line_spacing.max(0.5);

    let (w, h, ox, oy, text_w, text_h, stroke_w, bg_px, bg_py, mut mask, color_layer, faux_bold) = {
        let mut guard = engine().lock().ok()?;
        let Engine { fonts, cache, colr_cache } = &mut *guard;
        let mut buffer = Buffer::new(fonts, Metrics::new(font_px, line_px));
        let (attrs, faux_bold) = resolve_attrs(fonts.db(), style);
        let align = match style.align {
            TextAlign::Left => Align::Left,
            TextAlign::Center => Align::Center,
            TextAlign::Right => Align::Right,
        };
        buffer.set_size(None, None);
        let text = if content.is_empty() { " " } else { content };
        set_text_emoji_aware(&mut buffer, fonts, text, &attrs, align);
        buffer.shape_until_scroll(fonts, false);

        let mut text_w: f32 = 0.0;
        let mut text_h: f32 = 0.0;
        let mut glyph_count = 0usize;
        for run in buffer.layout_runs() {
            text_w = text_w.max(run.line_w);
            text_h = text_h.max(run.line_top + run.line_height);
            glyph_count += run.glyphs.len();
        }
        if text_w <= 0.0 {
            text_w = font_px * 0.3;
        }
        let stroke_w = if style.stroke.enabled { style.stroke.width * scale } else { 0.0 };
        let (bg_px, bg_py) = if style.background.enabled {
            (style.background.padding_x * scale, style.background.padding_y * scale)
        } else {
            (0.0, 0.0)
        };
        let spread_extra = if anim.glyph == GlyphMode::Spread {
            (1.0 - anim.reveal) * font_px * 0.5 * glyph_count as f32
        } else {
            0.0
        };
        let margin = compute_margin(style, scale, font_px, anim);
        let w = (text_w + 2.0 * margin + spread_extra).ceil() as usize;
        let h = (text_h + 2.0 * margin).ceil() as usize;
        if w == 0 || h == 0 || w > 8192 || h > 8192 {
            return None;
        }
        let ox = margin + spread_extra * 0.5;
        let oy = margin;
        let mut mask = vec![0.0f32; w * h];
        let mut color_layer: Vec<[f32; 4]> = Vec::new();
        let n = glyph_count.max(1) as f32;
        let mut gi = 0usize;
        for run in buffer.layout_runs() {
            for g in run.glyphs {
                let i = gi as f32;
                gi += 1;
                // Per-glyph animation.
                let (alpha_k, dx, dy) = match anim.glyph {
                    GlyphMode::None => (1.0, 0.0, 0.0),
                    GlyphMode::Typewriter => (if i < (anim.reveal * n).floor() { 1.0 } else { 0.0 }, 0.0, 0.0),
                    GlyphMode::Rise | GlyphMode::Pop => {
                        let p = (anim.reveal * (n + 2.0) - i).clamp(0.0, 1.0);
                        let e = 1.0 - (1.0 - p).powi(3);
                        let dy = if anim.glyph == GlyphMode::Rise { (1.0 - e) * font_px * 0.4 } else { 0.0 };
                        (e, 0.0, dy)
                    }
                    GlyphMode::Wave => {
                        (1.0, 0.0, (anim.phase * std::f32::consts::TAU + i * 0.6).sin() * font_px * 0.15)
                    }
                    GlyphMode::Spread => (1.0, (1.0 - anim.reveal) * font_px * 0.5 * (i - (n - 1.0) * 0.5), 0.0),
                };
                if alpha_k <= 0.0 {
                    continue;
                }
                let phys = g.physical((ox + dx, oy + run.line_y + dy), 1.0);
                // Prefer full-color COLR v1/v0 rendering when present (handles Noto-COLRv1.ttf emoji).
                let glyph_px = f32::from_bits(phys.cache_key.font_size_bits);
                if let Some(cimg) =
                    get_colr_image(fonts, colr_cache, phys.cache_key.font_id, phys.cache_key.glyph_id, glyph_px)
                {
                    if color_layer.is_empty() {
                        color_layer = vec![[0.0; 4]; w * h];
                    }
                    let left = phys.x + cimg.left;
                    let top = phys.y - cimg.top;
                    let (iw, ih) = (cimg.width as i32, cimg.height as i32);
                    for yy in 0..ih {
                        let py = top + yy;
                        if py < 0 || py >= h as i32 {
                            continue;
                        }
                        for xx in 0..iw {
                            let pxx = left + xx;
                            if pxx < 0 || pxx >= w as i32 {
                                continue;
                            }
                            let idx = py as usize * w + pxx as usize;
                            let si = (yy * iw + xx) as usize;
                            let p = &cimg.rgba[si * 4..si * 4 + 4];
                            let a = f32::from(p[3]) / 255.0 * alpha_k;
                            if a > 0.0 {
                                over(
                                    &mut color_layer[idx],
                                    Rgbaf {
                                        r: f32::from(p[0]) / 255.0,
                                        g: f32::from(p[1]) / 255.0,
                                        b: f32::from(p[2]) / 255.0,
                                        a,
                                    },
                                );
                            }
                        }
                    }
                    continue;
                }
                let Some(img) = cache.get_image(fonts, phys.cache_key).as_ref() else { continue };
                let left = phys.x + img.placement.left;
                let top = phys.y - img.placement.top;
                let (iw, ih) = (img.placement.width as i32, img.placement.height as i32);
                for yy in 0..ih {
                    let py = top + yy;
                    if py < 0 || py >= h as i32 {
                        continue;
                    }
                    for xx in 0..iw {
                        let pxx = left + xx;
                        if pxx < 0 || pxx >= w as i32 {
                            continue;
                        }
                        let idx = py as usize * w + pxx as usize;
                        let si = (yy * iw + xx) as usize;
                        match img.content {
                            SwashContent::Mask => {
                                let a = f32::from(img.data.get(si).copied().unwrap_or(0)) / 255.0 * alpha_k;
                                mask[idx] = (mask[idx] + a).min(1.0);
                            }
                            SwashContent::SubpixelMask => {
                                let a = f32::from(img.data.get(si * 4).copied().unwrap_or(0)) / 255.0 * alpha_k;
                                mask[idx] = (mask[idx] + a).min(1.0);
                            }
                            SwashContent::Color => {
                                if color_layer.is_empty() {
                                    color_layer = vec![[0.0; 4]; w * h];
                                }
                                let p = &img.data[si * 4..si * 4 + 4];
                                let a = f32::from(p[3]) / 255.0 * alpha_k;
                                let src = Rgbaf {
                                    r: f32::from(p[0]) / 255.0,
                                    g: f32::from(p[1]) / 255.0,
                                    b: f32::from(p[2]) / 255.0,
                                    a,
                                };
                                over(&mut color_layer[idx], src);
                            }
                        }
                    }
                }
            }
            if style.underline {
                let y0 = (oy + run.line_y + font_px * 0.12).round() as usize;
                let th = (font_px * 0.06).max(1.0).round() as usize;
                let line_x0 = match style.align {
                    TextAlign::Left => ox,
                    TextAlign::Center => ox + (text_w - run.line_w) * 0.5,
                    TextAlign::Right => ox + text_w - run.line_w,
                } as usize;
                for yy in y0..(y0 + th).min(h) {
                    for xx in line_x0..((line_x0 as f32 + run.line_w) as usize).min(w) {
                        mask[yy * w + xx] = 1.0;
                    }
                }
            }
        }
        (w, h, ox, oy, text_w, text_h, stroke_w, bg_px, bg_py, mask, color_layer, faux_bold)
    };
    // Font engine mutex is now released so `measure_text` and `font_catalog`
    // are never blocked by post-processing (faux-bold, EDT, blur, compositing).

    // Subtle horizontal dilation for single-weight fonts when Bold is toggled.
    if faux_bold {
        let dilate = (font_px * 0.024).round().clamp(1.0, 3.0) as usize;
        let orig = mask.clone();
        for y in 0..h {
            let row = y * w;
            for x in 0..w {
                let mut m = orig[row + x];
                for dx in 1..=dilate {
                    if x >= dx {
                        m = m.max(orig[row + x - dx] * 0.85);
                    }
                }
                mask[row + x] = m;
            }
        }
    }

    // Fast path for pure color-glyph layers (e.g. emoji stickers with no text effects).
    if !style.background.enabled
        && stroke_w <= 0.0
        && !style.shadow.enabled
        && !style.glow.enabled
        && !color_layer.is_empty()
        && mask.iter().all(|&m| m == 0.0)
    {
        let rgba: Vec<u8> =
            color_layer.iter().flat_map(|p| p.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)).collect();
        return Some(TextRaster { width: w as u32, height: h as u32, rgba, scale });
    }

    // Fast path for plain text (no background/stroke/shadow/glow/emoji color):
    // avoids allocating the f32 RGBA scratch buffer and stroke_mask clone.
    if !style.background.enabled
        && stroke_w <= 0.0
        && !style.shadow.enabled
        && !style.glow.enabled
        && color_layer.is_empty()
    {
        let top_c = style.color;
        let bot_c: Color = style.gradient.unwrap_or(style.color);
        let mut rgba = vec![0u8; w * h * 4];
        for y in 0..h {
            let t = ((y as f32 - oy) / text_h.max(1.0)).clamp(0.0, 1.0);
            let r = ((top_c.r + (bot_c.r - top_c.r) * t).clamp(0.0, 1.0) * 255.0).round() as u8;
            let g = ((top_c.g + (bot_c.g - top_c.g) * t).clamp(0.0, 1.0) * 255.0).round() as u8;
            let b = ((top_c.b + (bot_c.b - top_c.b) * t).clamp(0.0, 1.0) * 255.0).round() as u8;
            let ca = (top_c.a + (bot_c.a - top_c.a) * t).clamp(0.0, 1.0);
            let row_m = &mask[y * w..(y + 1) * w];
            let row_o = &mut rgba[y * w * 4..(y + 1) * w * 4];
            for (x, &m) in row_m.iter().enumerate() {
                if m > 0.0 {
                    let a = ((m * ca).clamp(0.0, 1.0) * 255.0).round() as u8;
                    let o = x * 4;
                    row_o[o] = r;
                    row_o[o + 1] = g;
                    row_o[o + 2] = b;
                    row_o[o + 3] = a;
                }
            }
        }
        return Some(TextRaster { width: w as u32, height: h as u32, rgba, scale });
    }

    let mut out = vec![[0.0f32; 4]; w * h];
    // Background box.
    if style.background.enabled {
        let c = style.background.color;
        let x0 = ox - bg_px;
        let y0 = oy - bg_py;
        let x1 = ox + text_w + bg_px;
        let y1 = oy + text_h + bg_py;
        let r = style.background.roundness.clamp(0.0, 1.0) * ((y1 - y0).min(x1 - x0) * 0.5);
        for y in 0..h {
            for x in 0..w {
                let a = rounded_rect_alpha(x as f32 + 0.5, y as f32 + 0.5, x0, y0, x1, y1, r)
                    * style.background.opacity
                    * c.a;
                if a > 0.0 {
                    over(&mut out[y * w + x], Rgbaf { r: c.r, g: c.g, b: c.b, a });
                }
            }
        }
    }
    let need_df = stroke_w > 0.0 || style.glow.enabled;
    let df = if need_df { distance_field(&mask, w, h) } else { Vec::new() };
    let stroke_mask: Vec<f32> = if stroke_w > 0.0 {
        df.iter().zip(&mask).map(|(&d, &m)| (stroke_w + 0.5 - d).clamp(0.0, 1.0).max(m)).collect()
    } else {
        mask.clone()
    };
    // Shadow from the outline (stroke) silhouette.
    if style.shadow.enabled {
        let c = style.shadow.color;
        let ang = style.shadow.angle.to_radians();
        let dist = style.shadow.distance * scale;
        let (sx, sy) = ((ang.cos() * dist).round() as i64, (ang.sin() * dist).round() as i64);
        let blurred = blur(&stroke_mask, w, h, style.shadow.blur * scale);
        for y in 0..h as i64 {
            for x in 0..w as i64 {
                let (qx, qy) = (x - sx, y - sy);
                if qx < 0 || qy < 0 || qx >= w as i64 || qy >= h as i64 {
                    continue;
                }
                let a = blurred[qy as usize * w + qx as usize] * style.shadow.opacity * c.a;
                if a > 0.0 {
                    over(&mut out[y as usize * w + x as usize], Rgbaf { r: c.r, g: c.g, b: c.b, a });
                }
            }
        }
    }
    if style.glow.enabled {
        let c = style.glow.color;
        let radius = (style.glow.radius * scale).max(1.0);
        for (i, px) in out.iter_mut().enumerate() {
            let d = df[i];
            let a = ((1.0 - d / radius).clamp(0.0, 1.0)).powi(2) * style.glow.intensity.clamp(0.0, 2.0) * c.a;
            if a > 0.0 {
                over(px, Rgbaf { r: c.r, g: c.g, b: c.b, a: a.min(1.0) });
            }
        }
    }
    if stroke_w > 0.0 {
        let c = style.stroke.color;
        for (i, px) in out.iter_mut().enumerate() {
            let a = stroke_mask[i] * c.a;
            if a > 0.0 {
                over(px, Rgbaf { r: c.r, g: c.g, b: c.b, a });
            }
        }
    }
    // Fill (solid or vertical gradient).
    let top_c = style.color;
    let bot_c: Color = style.gradient.unwrap_or(style.color);
    for y in 0..h {
        let t = ((y as f32 - oy) / text_h.max(1.0)).clamp(0.0, 1.0);
        let c = Rgbaf {
            r: top_c.r + (bot_c.r - top_c.r) * t,
            g: top_c.g + (bot_c.g - top_c.g) * t,
            b: top_c.b + (bot_c.b - top_c.b) * t,
            a: top_c.a + (bot_c.a - top_c.a) * t,
        };
        for x in 0..w {
            let a = mask[y * w + x] * c.a;
            if a > 0.0 {
                over(&mut out[y * w + x], Rgbaf { a, ..c });
            }
        }
    }
    if !color_layer.is_empty() {
        for (o, c) in out.iter_mut().zip(&color_layer) {
            if c[3] > 0.0 {
                over(o, Rgbaf { r: c[0], g: c[1], b: c[2], a: c[3] });
            }
        }
    }
    let rgba: Vec<u8> = out.iter().flat_map(|p| p.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)).collect();
    Some(TextRaster { width: w as u32, height: h as u32, rgba, scale })
}

#[cfg(test)]
mod tests {
    #[test]
    fn font_catalog_detects_scripts() {
        let cat = font_catalog();
        assert!(cat.len() > 3, "no system fonts found");
        // Families named for Arabic must be detected as covering Arabic.
        for f in cat.iter().filter(|f| f.family.contains("Arabic") || f.family.contains("Naskh")) {
            assert!(f.scripts.iter().any(|s| s == "arabic"), "{} not detected as Arabic: {:?}", f.family, f.scripts);
        }
        let mut names: Vec<_> = cat.iter().map(|f| f.family.clone()).collect();
        names.dedup();
        assert_eq!(names.len(), cat.len(), "families must be unique");
    }

    #[test]
    fn imported_font_file_loads() {
        // Any installed TrueType font stands in for a user import.
        let Some(path) = ["/usr/share/fonts", "/usr/local/share/fonts"]
            .iter()
            .filter_map(|d| std::fs::read_dir(d).ok())
            .flat_map(std::iter::Iterator::flatten)
            .filter_map(|e| std::fs::read_dir(e.path()).ok())
            .flat_map(std::iter::Iterator::flatten)
            .map(|e| e.path())
            .find(|p| p.extension().is_some_and(|x| x == "ttf"))
        else {
            eprintln!("no .ttf font installed; skipping");
            return;
        };
        let fams = font_file_families(&path).expect("parse font");
        let first = fams.first().expect("at least one family").clone();
        assert!(font_file_families(Path::new("/etc/hostname")).is_err());
        let loaded = load_font_file(&path).expect("load font");
        assert_eq!(loaded, fams);
        assert!(font_families().contains(&first));
    }

    #[test]
    fn raster_scale_never_below_display_scale() {
        for i in 1..400 {
            let raw = i as f32 * 0.02;
            let q = super::quantize_scale(raw);
            assert!(q >= raw.max(0.5) - 1e-3, "{raw} -> {q}");
            assert!(q <= raw.max(0.5) * 1.19 + 1e-3, "{raw} -> {q}");
        }
        assert_eq!(super::quantize_scale(1.0), 1.0);
        assert_eq!(super::quantize_scale(2.0), 2.0);
        assert_eq!(super::quantize_scale(f32::NAN), 1.0);
    }

    #[test]
    fn empty_and_huge_text_do_not_panic() {
        let style = cl_model::TextStyle::default();
        let anim = cl_model::animations::AnimSample::default();
        let _ = super::rasterize("", &style, 1.0, &anim);
        let big = cl_model::TextStyle { font_size: 400.0, ..Default::default() };
        let _ = super::rasterize("WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWW", &big, 8.0, &anim);
    }

    use super::*;

    #[test]
    fn rasterizes_with_effects() {
        let mut s = TextStyle { font_size: 40.0, ..TextStyle::default() };
        let plain = rasterize("Hi", &s, 1.0, &AnimSample::default()).unwrap();
        assert!(plain.width > 20 && plain.height > 20);
        let coverage: u32 = plain.rgba.chunks(4).map(|p| u32::from(p[3] > 128)).sum();
        assert!(coverage > 50, "glyphs drawn: {coverage}");
        s.stroke.enabled = true;
        s.shadow.enabled = true;
        s.background.enabled = true;
        s.glow.enabled = true;
        let fancy = rasterize("Hi", &s, 1.0, &AnimSample::default()).unwrap();
        let cov2: u32 = fancy.rgba.chunks(4).map(|p| u32::from(p[3] > 128)).sum();
        assert!(cov2 > coverage);
        // Typewriter at 0 reveals nothing.
        let a = AnimSample { glyph: GlyphMode::Typewriter, reveal: 0.0, ..AnimSample::default() };
        let none = rasterize("Hi", &TextStyle { font_size: 40.0, ..TextStyle::default() }, 1.0, &a).unwrap();
        assert!(none.rgba.chunks(4).all(|p| p[3] == 0));
    }

    #[test]
    fn distance_field_basic() {
        let mut m = vec![0.0; 25];
        m[12] = 1.0;
        let d = distance_field(&m, 5, 5);
        assert_eq!(d[12], 0.0);
        assert!((d[13] - 1.0).abs() < 1e-5);
        assert!((d[0] - 8f32.sqrt()).abs() < 1e-4);
    }

    #[test]
    fn measure_matches_rasterize() {
        let s = TextStyle { font_size: 64.0, bold: true, ..TextStyle::default() };
        let (mw, mh) = measure_base("hello world", &s, 1920, 1080);
        let r = rasterize("hello world", &s, 1.0, &AnimSample::default()).unwrap();
        assert!((mw - r.width as f32).abs() <= 2.0, "mw={mw} rw={}", r.width);
        assert!((mh - r.height as f32).abs() <= 2.0, "mh={mh} rh={}", r.height);
    }

    #[test]
    fn emoji_runs_keep_sequences_together() {
        let r = emoji_runs("Hi 👋🏽 ✓ ❤️ 👨‍👩‍👧!");
        let e: Vec<&str> = r.iter().filter(|x| x.1).map(|x| x.0).collect();
        assert_eq!(e, vec!["👋🏽", "❤️", "👨‍👩‍👧"]);
        assert!(r.iter().any(|x| !x.1 && x.0.contains('✓')), "plain ✓ stays text");
    }

    #[test]
    fn emoji_stickers_render_visible_color_pixels() {
        let s = TextStyle { font_size: 160.0, ..TextStyle::default() };
        for emoji in ["😀", "🔥", "🎉", "🍕", "⭐"] {
            let r = rasterize(emoji, &s, 1.0, &AnimSample::default()).unwrap();
            let pixels = r.rgba.as_chunks::<4>().0;
            let opaque: usize = pixels.iter().filter(|p| p[3] > 128).count();
            assert!(opaque > 500, "emoji {emoji} rendered too few pixels: {opaque}");
            // Verify color emoji actually has non-monochrome colorful pixels (R != B or R != G).
            let colorful: usize =
                pixels.iter().filter(|p| p[3] > 128 && (p[0].abs_diff(p[2]) > 20 || p[0].abs_diff(p[1]) > 20)).count();
            assert!(colorful > 200, "emoji {emoji} was not rendered in color: colorful={colorful}");
        }
    }

    #[test]
    fn changing_fonts_including_bold_single_weight_produces_distinct_rasters() {
        let mut seen = std::collections::HashSet::new();
        for fam in ["Sans", "Serif", "Monospace", "Lobster", "Pacifico", "Bebas Neue", "Playfair Display"] {
            let s = TextStyle { font_family: fam.into(), font_size: 72.0, bold: true, ..TextStyle::default() };
            let r = rasterize("Hello World", &s, 1.0, &AnimSample::default()).unwrap();
            let opaque: usize = r.rgba.as_chunks::<4>().0.iter().filter(|p| p[3] > 128).count();
            assert!(opaque > 200, "font {fam} produced empty raster");
            let mut h = std::collections::hash_map::DefaultHasher::new();
            r.width.hash(&mut h);
            r.height.hash(&mut h);
            r.rgba.hash(&mut h);
            assert!(seen.insert(h.finish()), "font {fam} rendered identically to another family (fallback bug)");
        }
    }
}
