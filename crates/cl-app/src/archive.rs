//! Keeping projects safe and moving them: packages (a project with all its
//! files, as a folder or a `.zip`), backups and templates.
//!
//! A package holds `flickline-package.json`, `project.json` with relative
//! paths, the cover, and the folders `media`, `fonts`, `luts` and `stickers`.

use crate::app::{App, JobProgress, lock};
use crate::media::asset_for;
use crate::{AppError, AppEvent, Result};
use cl_core::{MediaId, ProjectId, Time, TimeRange};
use cl_model::{ClipKind, MediaKind, MediaStatus, Project, Timeline};
use cl_project_io::ProjectMeta;
use cl_project_io::store::{BackupInfo, PROJECT_FILE, load_file};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

const MARK: &str = "flickline-package.json";
const VERSION: u64 = 1;
/// Extra material kept around each used part when files are shortened.
const HANDLES: Time = Time::from_secs(2);
/// Shortening must save at least this much, or the whole file is taken.
const WORTH: Time = Time::from_secs(10);
const JOB: &str = "package";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageOptions {
    /// The folder the package goes into; the project's name is added.
    pub folder: String,
    pub zip: bool,
    /// Keep only the parts of videos that are used, plus two seconds.
    pub trim: bool,
    /// Also take files no clip uses.
    pub unused: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageReport {
    pub path: String,
    pub files: u32,
    pub bytes: u64,
    /// Files that were not found and are not in the package.
    pub missing: Vec<String>,
}

fn io(e: impl std::fmt::Display) -> AppError {
    AppError::Invalid(e.to_string())
}

/// Where package files are written to.
enum Target {
    Folder(PathBuf),
    Zip(Box<zip::ZipWriter<BufWriter<File>>>),
}

struct Writer<'a> {
    target: Target,
    cancel: &'a AtomicBool,
    progress: &'a dyn Fn(u64),
    bytes: u64,
    files: u32,
}

impl Writer<'_> {
    fn add(&mut self, name: &str, mut from: impl Read) -> Result<()> {
        let mut file;
        let out: &mut dyn Write = match &mut self.target {
            Target::Folder(root) => {
                let path = root.join(name);
                if let Some(d) = path.parent() {
                    std::fs::create_dir_all(d).map_err(io)?;
                }
                file = File::create(path).map_err(io)?;
                &mut file
            }
            Target::Zip(z) => {
                // Media does not get smaller; large_file allows more than 4 GB.
                let o = zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Stored)
                    .large_file(true);
                z.start_file(name, o).map_err(io)?;
                z
            }
        };
        let mut buf = vec![0u8; 1 << 20];
        loop {
            if self.cancel.load(Ordering::Acquire) {
                return Err(cl_media::MediaError::Cancelled.into());
            }
            let n = from.read(&mut buf).map_err(io)?;
            if n == 0 {
                break;
            }
            out.write_all(&buf[..n]).map_err(io)?;
            self.bytes += n as u64;
            (self.progress)(self.bytes);
        }
        self.files += 1;
        Ok(())
    }

    fn add_file(&mut self, name: &str, path: &Path) -> Result<()> {
        self.add(name, File::open(path).map_err(|e| io(format!("{}: {e}", path.display())))?)
    }
}

/// Every string of a JSON value.
fn strings<'a>(v: &'a Value, f: &mut dyn FnMut(&'a str)) {
    match v {
        Value::String(s) => f(s),
        Value::Array(a) => a.iter().for_each(|x| strings(x, f)),
        Value::Object(o) => o.values().for_each(|x| strings(x, f)),
        _ => {}
    }
}

fn rename_strings(v: &mut Value, names: &HashMap<String, String>) {
    match v {
        Value::String(s) => {
            if let Some(n) = names.get(s) {
                s.clone_from(n);
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|x| rename_strings(x, names)),
        Value::Object(o) => o.values_mut().for_each(|x| rename_strings(x, names)),
        _ => {}
    }
}

/// The used part of every file, in the file's own time.
fn used_ranges(t: &Timeline, out: &mut HashMap<MediaId, (Time, Time)>) {
    for c in t.clips() {
        match &c.kind {
            ClipKind::Media(m) => {
                let (a, b) = match m.freeze {
                    Some(f) => (f, f),
                    None => (m.source_in, m.source_in + m.source_duration(c.duration)),
                };
                let e = out.entry(m.media).or_insert((a, b));
                *e = (e.0.min(a), e.1.max(b));
            }
            ClipKind::Compound(k) => used_ranges(&k.timeline, out),
            _ => {}
        }
    }
}

fn shift_sources(t: &mut Timeline, id: MediaId, by: Time) {
    for c in t.tracks.iter_mut().flat_map(|t| &mut t.clips) {
        match &mut c.kind {
            ClipKind::Media(m) if m.media == id => {
                m.source_in = (m.source_in - by).max(Time::ZERO);
                m.freeze = m.freeze.map(|f| (f - by).max(Time::ZERO));
            }
            ClipKind::Compound(k) => shift_sources(&mut k.timeline, id, by),
            _ => {}
        }
    }
}

/// A plain relative path inside the package.
fn inside(name: &str) -> Option<PathBuf> {
    let p = Path::new(name);
    let ok = !name.is_empty() && !name.contains('\\') && p.components().all(|c| matches!(c, Component::Normal(_)));
    ok.then(|| p.to_path_buf())
}

/// Reads a package, wherever it lies.
enum Source {
    Folder(PathBuf),
    Zip(Box<zip::ZipArchive<BufReader<File>>>),
}

impl Source {
    fn open(path: &Path) -> Result<Self> {
        if path.is_dir() {
            return Ok(Self::Folder(path.to_path_buf()));
        }
        let f = File::open(path).map_err(|e| io(format!("{}: {e}", path.display())))?;
        let z = zip::ZipArchive::new(BufReader::new(f)).map_err(|_| io("this is not a Flickline package"))?;
        Ok(Self::Zip(Box::new(z)))
    }

    fn names(&self) -> Vec<String> {
        fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
            for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(root, &p, out);
                } else if let Ok(r) = p.strip_prefix(root) {
                    out.push(r.to_string_lossy().replace('\\', "/"));
                }
            }
        }
        match self {
            Self::Folder(d) => {
                let mut out = Vec::new();
                walk(d, d, &mut out);
                out
            }
            Self::Zip(z) => z.file_names().flatten().map(std::borrow::Cow::into_owned).collect(),
        }
    }

    fn read(&mut self, name: &str) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        match self {
            Self::Folder(d) => out = std::fs::read(d.join(name)).map_err(io)?,
            Self::Zip(z) => {
                z.by_name(name).map_err(io)?.read_to_end(&mut out).map_err(io)?;
            }
        }
        Ok(out)
    }

    fn extract(&mut self, name: &str, to: &Path) -> Result<()> {
        if let Some(d) = to.parent() {
            std::fs::create_dir_all(d).map_err(io)?;
        }
        match self {
            Self::Folder(d) => {
                std::fs::copy(d.join(name), to).map_err(io)?;
            }
            Self::Zip(z) => {
                let mut from = z.by_name(name).map_err(io)?;
                std::io::copy(&mut from, &mut File::create(to).map_err(io)?).map_err(io)?;
            }
        }
        Ok(())
    }
}

/// Removes a folder unless it was given up on.
struct Scratch(Option<PathBuf>);

impl Drop for Scratch {
    fn drop(&mut self) {
        if let Some(d) = self.0.take() {
            let _ = if d.is_dir() { std::fs::remove_dir_all(&d) } else { std::fs::remove_file(&d) };
        }
    }
}

/// A timeline written for another program, and what it leaves out.
#[derive(Debug, Clone, serde::Serialize)]
pub struct TimelineFile {
    pub text: String,
    pub notes: Vec<String>,
}

/// A project made of another program's timeline.
#[derive(Debug, Clone, serde::Serialize)]
pub struct TimelineProject {
    pub id: ProjectId,
    pub notes: Vec<String>,
}

impl App {
    /// Collects the open project and everything it needs. Its job id is `package`.
    pub fn package_project(&self, o: &PackageOptions) -> Result<PackageReport> {
        let folder = PathBuf::from(&o.folder);
        if !folder.is_absolute() {
            return Err(AppError::RelativeFolder(o.folder.clone()));
        }
        let shared = self.whole_project()?;
        let mut p = Project::clone(&shared);
        let base = cl_core::sanitize_file_name(&p.name, "project");
        let ext = if o.zip { ".zip" } else { "" };
        let target = (1..u32::MAX)
            .map(|n| folder.join(if n == 1 { format!("{base}{ext}") } else { format!("{base} ({n}){ext}") }))
            .find(|t| !t.exists())
            .unwrap_or_else(|| folder.join(&base));
        std::fs::create_dir_all(&folder).map_err(io)?;

        let used = p.used_media();
        if !o.unused {
            p.media.retain(|id, _| used.contains(id));
        }
        let mut missing = Vec::new();
        p.media.values_mut().for_each(|a| {
            a.proxy = Default::default();
            if !Path::new(&a.path).exists() {
                a.status = MediaStatus::Missing;
                missing.push(a.name.clone());
            }
        });

        let partial = folder.join(format!(".{base}.{}.partial", std::process::id()));
        let mut scratch = Scratch(Some(partial.clone()));
        let cuts = Scratch(Some(folder.join(format!(".{base}.{}.cuts", std::process::id()))));
        let cancel = self.jobs.begin(JOB)?;
        let r = (|| -> Result<(u32, u64)> {
            if o.trim {
                Self::shorten(&mut p, cuts.0.as_deref().unwrap_or(&folder), &cancel)?;
            }
            // Names inside the package are unique, whatever the disk thinks of case.
            let mut names = HashSet::new();
            let mut files: Vec<(String, PathBuf)> = Vec::new();
            for a in p.media.values_mut().filter(|a| a.status != MediaStatus::Missing) {
                let from = PathBuf::from(&a.path);
                let file = from.file_name().map_or_else(|| "file".into(), |n| n.to_string_lossy().into_owned());
                let (stem, ext) = file.rsplit_once('.').map_or((file.as_str(), ""), |(s, e)| (s, e));
                let stem = cl_core::sanitize_file_name(stem, "file");
                let dot = if ext.is_empty() { "" } else { "." };
                let name = (1..u32::MAX)
                    .map(|n| if n == 1 { format!("{stem}{dot}{ext}") } else { format!("{stem}_{n}{dot}{ext}") })
                    .find(|n| names.insert(n.to_lowercase()))
                    .unwrap_or_default();
                let name = format!("media/{name}");
                a.path.clone_from(&name);
                a.rel_path = Some(name.clone());
                files.push((name, from));
            }
            let doc = serde_json::to_value(&p).map_err(io)?;
            files.extend(self.package_extras(&doc));
            if let Some(cover) = lock(&self.store)?.cover_path(p.id) {
                let ext = cover.extension().map_or_default(|e| e.to_string_lossy().into_owned());
                files.push((format!("cover.{ext}"), cover));
            }
            let total: u64 = files.iter().filter_map(|(_, f)| f.metadata().ok()).map(|m| m.len()).sum();
            let last = std::cell::Cell::new(std::time::Instant::now());
            let report = |done: u64| {
                if last.get().elapsed().as_millis() >= 250 {
                    last.set(std::time::Instant::now());
                    self.package_progress(done as f32 / total.max(1) as f32 * 0.99);
                }
            };
            let dest = if o.zip {
                Target::Zip(Box::new(zip::ZipWriter::new(BufWriter::new(File::create(&partial).map_err(io)?))))
            } else {
                std::fs::create_dir_all(&partial).map_err(io)?;
                Target::Folder(partial.clone())
            };
            let mut w = Writer { target: dest, cancel: &cancel, progress: &report, bytes: 0, files: 0 };
            let mark = json!({ "flickline": "package", "version": VERSION, "name": p.name });
            w.add(MARK, mark.to_string().as_bytes())?;
            w.add(PROJECT_FILE, serde_json::to_vec_pretty(&doc).map_err(io)?.as_slice())?;
            for (name, from) in &files {
                w.add_file(name, from)?;
            }
            if let Target::Zip(z) = w.target {
                z.finish().map_err(io)?.flush().map_err(io)?;
            }
            std::fs::rename(&partial, &target).map_err(io)?;
            Ok((w.files, w.bytes))
        })();
        self.jobs.end(JOB);
        self.package_progress(if r.is_ok() { 1.0 } else { -1.0 });
        let (files, bytes) = r?;
        scratch.0 = None;
        Ok(PackageReport { path: target.display().to_string(), files, bytes, missing })
    }

    fn package_progress(&self, progress: f32) {
        self.sink.emit(AppEvent::JobProgress(JobProgress {
            job_id: JOB.into(),
            kind: "package",
            progress,
            media_id: None,
        }));
    }

    /// Cuts videos down to what is used. A file that cannot be cut exactly stays whole.
    fn shorten(p: &mut Project, dir: &Path, cancel: &AtomicBool) -> Result<()> {
        let mut ranges = HashMap::new();
        used_ranges(&p.timeline, &mut ranges);
        // Angles share one time base; cutting one would move it.
        let angles: HashSet<MediaId> = p.timeline.multicam.iter().flat_map(|g| &g.angles).map(|a| a.media).collect();
        for (i, (id, (from, to))) in ranges.into_iter().enumerate() {
            if cancel.load(Ordering::Acquire) {
                return Err(cl_media::MediaError::Cancelled.into());
            }
            let Some(a) = p.media.get(&id).filter(|a| a.kind == MediaKind::Video && a.status != MediaStatus::Missing)
            else {
                continue;
            };
            let start = (from - HANDLES).max(Time::ZERO);
            let part = TimeRange { start, duration: to + HANDLES - start };
            if angles.contains(&id) || a.info.duration - part.duration < WORTH {
                continue;
            }
            std::fs::create_dir_all(dir).map_err(io)?;
            let src = PathBuf::from(&a.path);
            let name = src.file_name().map_or_else(|| "video.mkv".into(), |n| n.to_string_lossy().into_owned());
            let dst = dir.join(i.to_string()).join(name);
            std::fs::create_dir_all(dir.join(i.to_string())).map_err(io)?;
            let Ok(begin) = cl_media::trim::copy_range(&src, part, &dst) else { continue };
            let Ok(cut) = asset_for(&dst) else { continue };
            shift_sources(&mut p.timeline, id, begin);
            if let Some(a) = p.media.get_mut(&id) {
                (a.path, a.info, a.content_hash) = (cut.path, cut.info, cut.content_hash);
                let end = a.info.duration;
                let shift = |r: TimeRange| {
                    let s = (r.start - begin).max(Time::ZERO);
                    let e = (r.start + r.duration - begin).min(end);
                    (e > s).then(|| TimeRange { start: s, duration: e - s })
                };
                a.marks = a.marks.and_then(shift);
                a.subclips.retain_mut(|c| shift(c.range).map(|r| c.range = r).is_some());
            }
        }
        Ok(())
    }

    /// Imported fonts, LUTs and stickers the project mentions.
    fn package_extras(&self, doc: &Value) -> Vec<(String, PathBuf)> {
        let mut words = HashSet::new();
        strings(doc, &mut |s| {
            words.insert(s);
        });
        let data = &self.paths().data_dir;
        let files = |sub: &str| -> Vec<(String, PathBuf)> {
            std::fs::read_dir(data.join(sub))
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
                .collect()
        };
        let mut out = Vec::new();
        for (name, path) in files("luts") {
            let stem = path.file_stem().map_or_default(|s| s.to_string_lossy().into_owned());
            if words.contains(format!("custom:{stem}").as_str()) {
                out.push((format!("luts/{name}"), path));
            }
        }
        for (name, path) in files("stickers") {
            if words.contains(format!("sticker:{name}").as_str()) {
                out.push((format!("stickers/{name}"), path));
            }
        }
        for (name, path) in files("fonts") {
            let families = cl_render::text::font_file_families(&path).unwrap_or_default();
            if families.iter().any(|f| words.contains(f.as_str())) {
                out.push((format!("fonts/{name}"), path));
            }
        }
        out
    }

    /// Adds the project of a package (a folder or a `.zip`) to the projects.
    pub fn open_package(&self, path: &Path) -> Result<ProjectId> {
        let not_ours = || AppError::Invalid(format!("{} is not a Flickline package", path.display()));
        let mut src = Source::open(path)?;
        let mark: Value = serde_json::from_slice(&src.read(MARK).map_err(|_| not_ours())?).map_err(|_| not_ours())?;
        if mark["flickline"] != "package" {
            return Err(not_ours());
        }
        if mark["version"].as_u64().is_none_or(|v| v > VERSION) {
            return Err(AppError::Invalid("this package was made by a newer version of Flickline".into()));
        }
        let id = ProjectId::new();
        let dir = self.store_dir(id)?;
        let mut scratch = Scratch(Some(dir.clone()));
        let mut renamed = HashMap::new();
        let mut fonts = false;
        for name in src.names() {
            let Some(rel) = inside(&name) else { continue };
            let file = rel.file_name().map_or_default(|n| n.to_string_lossy().into_owned());
            match name.split_once('/') {
                Some(("media", _)) => src.extract(&name, &dir.join(&rel))?,
                None if name.starts_with("cover.") => src.extract(&name, &dir.join(&rel))?,
                Some((sub @ ("luts" | "stickers" | "fonts"), _)) => {
                    let data = src.read(&name)?;
                    let home = self.paths().data_dir.join(sub);
                    std::fs::create_dir_all(&home).map_err(io)?;
                    let (stem, ext) = file.rsplit_once('.').unwrap_or((&file, ""));
                    let dst = crate::library::file_for(&home, stem, ext, &data);
                    if !dst.exists() {
                        std::fs::write(&dst, &data).map_err(io)?;
                    }
                    let new = dst.file_name().map_or_default(|n| n.to_string_lossy().into_owned());
                    let new_stem = dst.file_stem().map_or_default(|n| n.to_string_lossy().into_owned());
                    match sub {
                        "luts" => {
                            if let Some(e) = self.engine.try_get()
                                && let Ok(lut) = cl_render::lut::parse_cube(&String::from_utf8_lossy(&data))
                            {
                                e.services.media.register_lut(&format!("custom:{new_stem}"), lut);
                            }
                            renamed.insert(format!("custom:{stem}"), format!("custom:{new_stem}"));
                        }
                        "stickers" => {
                            renamed.insert(format!("sticker:{file}"), format!("sticker:{new}"));
                        }
                        _ => fonts |= cl_render::text::load_font_file(&dst).is_ok(),
                    }
                }
                _ => {}
            }
        }
        // Read like any project file, so that older packages are brought up to date.
        std::fs::create_dir_all(&dir).map_err(io)?;
        let mut doc: Value = serde_json::from_slice(&src.read(PROJECT_FILE)?).map_err(io)?;
        rename_strings(&mut doc, &renamed);
        let file = dir.join(PROJECT_FILE);
        std::fs::write(&file, doc.to_string()).map_err(io)?;
        let mut p = load_file(&file)?;
        p.id = id;
        for a in p.media.values_mut() {
            // A missing file of the sender keeps its path, for relinking.
            if let Some(rel) = a.rel_path.as_deref().and_then(inside) {
                a.path = dir.join(rel).display().to_string();
            }
            a.status = if Path::new(&a.path).exists() { MediaStatus::Ok } else { MediaStatus::Missing };
        }
        lock(&self.store)?.save(&p)?;
        scratch.0 = None;
        if fonts {
            self.reload_fonts();
        }
        Ok(id)
    }

    // ------------------------------------------------------------ backups and templates

    pub fn list_backups(&self, id: ProjectId) -> Result<Vec<BackupInfo>> {
        Ok(lock(&self.store)?.backups(id))
    }

    /// Keeps the saved state of a project as a backup now.
    pub fn store_backup(&self, id: ProjectId) -> Result<()> {
        Ok(lock(&self.store)?.backup_now(id)?)
    }

    /// Opens an earlier state as a project of its own; the current one stays.
    pub fn restore_backup(&self, id: ProjectId, at: u64) -> Result<ProjectId> {
        Ok(lock(&self.store)?.restore_backup(id, at)?)
    }

    pub fn list_templates(&self) -> Result<Vec<ProjectMeta>> {
        Ok(lock(&self.store)?.templates().list()?)
    }

    /// The open project for other programs: `otio`, `fcpxml` or `edl`.
    pub fn export_timeline(&self, format: &str) -> Result<TimelineFile> {
        use cl_project_io::interchange as x;
        let p = self.whole_project()?;
        let out = match format {
            "otio" => x::to_otio(&p),
            "fcpxml" => x::fcpxml(&p),
            "edl" => x::edl(&p),
            _ => return Err(AppError::Invalid(format!("unknown timeline format {format}"))),
        };
        Ok(TimelineFile { text: out.text, notes: out.notes })
    }

    /// Makes a project of an `OpenTimelineIO` file. Files that are not found
    /// can be searched for in the project.
    pub fn import_timeline(&self, path: &Path) -> Result<TimelineProject> {
        let io = |source| cl_project_io::IoError::Io { path: path.display().to_string(), source };
        let text = std::fs::read_to_string(path).map_err(io)?;
        let mut got = cl_project_io::interchange::from_otio(&text)?;
        let p = &mut got.project;
        // Files whose size this program did not write are looked at first.
        let mut foreign = true;
        for a in p.media.values_mut() {
            let file = match path.parent() {
                Some(dir) if Path::new(&a.path).is_relative() => dir.join(&a.path),
                _ => PathBuf::from(&a.path),
            };
            foreign &= a.content_hash.is_empty();
            let Ok(real) = asset_for(&file) else {
                a.status = MediaStatus::Missing;
                continue;
            };
            a.path = real.path;
            a.status = MediaStatus::Ok;
            if a.content_hash != real.content_hash {
                (a.kind, a.info, a.content_hash) = (real.kind, real.info, real.content_hash);
                a.proxy = Default::default();
            }
        }
        if foreign && let Some(a) = p.media.values().find(|a| a.kind == MediaKind::Video && a.info.width > 0) {
            (p.settings.canvas.width, p.settings.canvas.height) = a.info.display_size();
        }
        if let Some(wrong) = cl_model::validate(p).first() {
            return Err(AppError::Invalid(format!("The timeline does not fit its files: {wrong}")));
        }
        let missing = p.media.values().filter(|a| a.status != MediaStatus::Ok).count();
        if missing > 0 {
            got.notes.push(format!("{missing} of {} files were not found", p.media.len()));
        }
        lock(&self.store)?.save(p)?;
        Ok(TimelineProject { id: p.id, notes: got.notes })
    }

    /// Keeps a copy of a project as a starting point for others.
    pub fn save_template(&self, id: ProjectId, name: &str) -> Result<ProjectId> {
        if lock(&self.session)?.as_ref().is_some_and(|s| s.id() == id) {
            self.save_project()?;
        }
        let store = lock(&self.store)?;
        Ok(store.copy_to(id, &store.templates(), name)?)
    }

    pub fn delete_template(&self, id: ProjectId) -> Result<()> {
        Ok(lock(&self.store)?.templates().remove(id)?)
    }

    pub fn project_from_template(&self, id: ProjectId, name: &str) -> Result<ProjectId> {
        let store = lock(&self.store)?;
        Ok(store.templates().copy_to(id, &store, name)?)
    }
}
