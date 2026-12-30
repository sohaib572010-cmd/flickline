//! Project directory store: list/create/open/save/rename/duplicate/delete,
//! `.lock` handling, rotating backups and crash recovery.

use crate::atomic::{write_atomic, write_json_atomic};
use crate::migrate::migrate;
use crate::{IoError, Result, io_err};
use cl_core::{ProjectId, Time};
use cl_model::{MediaAsset, Project, ProjectSettings};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const PROJECT_FILE: &str = "project.json";
pub const META_FILE: &str = "meta.json";
pub const LOCK_FILE: &str = ".lock";
/// Deleted projects wait here (inside the projects root) until restored or purged.
pub const TRASH_DIR: &str = ".trash";
/// Projects kept as starting points, a store of their own inside the root.
const TEMPLATE_DIR: &str = ".templates";
pub const BACKUP_DIR: &str = "backups";
pub const MAX_BACKUPS: usize = 10;
/// Minimum interval between rotating backups.
pub const BACKUP_INTERVAL_MS: u64 = 5 * 60 * 1000;

/// Lightweight project info for the home screen.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct ProjectMeta {
    pub id: ProjectId,
    pub name: String,
    #[cfg_attr(feature = "specta", specta(type = specta_typescript::Number))]
    pub created_ms: u64,
    #[cfg_attr(feature = "specta", specta(type = specta_typescript::Number))]
    pub modified_ms: u64,
    pub duration: Time,
    pub clip_count: u32,
    pub cover: Option<String>,
}

/// A deleted project that can still be restored.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct TrashedProject {
    /// Folder name inside the trash; identifies the entry.
    pub key: String,
    #[cfg_attr(feature = "specta", specta(type = specta_typescript::Number))]
    pub deleted_ms: u64,
    pub meta: ProjectMeta,
}

/// An earlier state of a project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct BackupInfo {
    /// Unix milliseconds; identifies the backup.
    #[cfg_attr(feature = "specta", specta(type = specta_typescript::Number))]
    pub at: u64,
    pub duration: Time,
    pub clip_count: u32,
}

/// Outcome of opening a project.
#[derive(Debug, Clone)]
pub struct Opened {
    pub project: Project,
    /// Set when the project was restored after a crash (path used).
    pub recovered_from: Option<PathBuf>,
}

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

#[derive(Debug, Clone)]
pub struct ProjectStore {
    root: PathBuf,
}

#[cfg(not(windows))]
fn pid_alive(pid: u32) -> bool {
    Path::new(&format!("/proc/{pid}")).exists()
}

#[cfg(windows)]
fn pid_alive(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, STILL_ACTIVE};
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    // SAFETY: plain Win32 calls; the handle is checked and closed.
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return false;
        }
        let mut code = 0u32;
        let ok = GetExitCodeProcess(h, &raw mut code) != 0;
        CloseHandle(h);
        ok && code == STILL_ACTIVE as u32
    }
}

impl ProjectStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn dir(&self, id: ProjectId) -> PathBuf {
        self.root.join(id.to_string())
    }

    /// Locates the project's saved cover thumbnail if one exists.
    pub fn cover_path(&self, id: ProjectId) -> Option<PathBuf> {
        let dir = self.dir(id);
        for name in ["cover.png", "cover.jpg", "cover.webp"] {
            let p = dir.join(name);
            if p.exists() {
                return Some(p);
            }
        }
        None
    }

    /// Lists projects sorted by modification time (newest first).
    pub fn list(&self) -> Result<Vec<ProjectMeta>> {
        let Ok(rd) = fs::read_dir(&self.root) else { return Ok(Vec::new()) };
        let mut out = Vec::new();
        for e in rd.flatten() {
            let stored = fs::read(e.path().join(META_FILE)).ok().and_then(|b| serde_json::from_slice(&b).ok());
            if let Some(mut m) = stored.or_else(|| self.meta_from_project(&e.path())) {
                m.cover = self.cover_path(m.id).map(|p| p.display().to_string());
                out.push(m);
            }
        }
        out.sort_by_key(|m| std::cmp::Reverse(m.modified_ms));
        Ok(out)
    }

    /// Creates and saves a new project.
    pub fn create(&self, name: &str, settings: Option<ProjectSettings>) -> Result<Project> {
        let mut p = cl_model::new_project(name);
        if let Some(s) = settings {
            p.settings = s;
        }
        self.save(&p)?;
        Ok(p)
    }

    fn meta_of(&self, p: &Project, created_ms: Option<u64>) -> ProjectMeta {
        let now = now_ms();
        ProjectMeta {
            id: p.id,
            name: p.name.clone(),
            created_ms: created_ms.unwrap_or(now),
            modified_ms: now,
            duration: p.duration(),
            clip_count: p.timeline.clips().count() as u32,
            cover: self.cover_path(p.id).map(|c| c.display().to_string()),
        }
    }

    /// A project whose meta.json is lost or damaged is still in the list.
    fn meta_from_project(&self, dir: &Path) -> Option<ProjectMeta> {
        let file = dir.join(PROJECT_FILE);
        let time = fs::metadata(&file).ok()?.modified().ok()?;
        let p = load_file(&file).ok().filter(|p| self.dir(p.id) == dir)?;
        let ms = time.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
        Some(ProjectMeta { modified_ms: ms, ..self.meta_of(&p, Some(ms)) })
    }

    fn read_meta(&self, id: ProjectId) -> Option<ProjectMeta> {
        fs::read(self.dir(id).join(META_FILE)).ok().and_then(|b| serde_json::from_slice(&b).ok())
    }

    /// Saves project.json + meta.json atomically, rotating backups.
    pub fn save(&self, p: &Project) -> Result<()> {
        let dir = self.dir(p.id);
        fs::create_dir_all(&dir).map_err(io_err(&dir))?;
        let file = dir.join(PROJECT_FILE);
        Self::keep_old_format(&dir, &file)?;
        Self::maybe_backup(&dir, &file)?;
        // Files inside the project's folder are also found when it moves.
        let rel =
            |a: &MediaAsset| Path::new(&a.path).strip_prefix(&dir).ok().map(|r| r.to_string_lossy().replace('\\', "/"));
        if p.media.values().any(|a| a.rel_path != rel(a)) {
            let mut q = p.clone();
            for a in q.media.values_mut() {
                a.rel_path = rel(a);
            }
            write_json_atomic(&file, &q)?;
        } else {
            write_json_atomic(&file, p)?;
        }
        let created = self.read_meta(p.id).map(|m| m.created_ms);
        write_json_atomic(&dir.join(META_FILE), &self.meta_of(p, created))?;
        Ok(())
    }

    /// The first save in a newer format keeps the last file older versions can
    /// open, as `project.v1.json` next to it.
    fn keep_old_format(dir: &Path, file: &Path) -> Result<()> {
        #[derive(Deserialize)]
        struct Head {
            #[serde(default)]
            schema: u32,
        }
        let Ok(data) = fs::read(file) else { return Ok(()) };
        let Ok(head) = serde_json::from_slice::<Head>(&data) else { return Ok(()) };
        let old = dir.join(format!("project.v{}.json", head.schema));
        if head.schema >= cl_model::SCHEMA_VERSION || old.exists() {
            return Ok(());
        }
        write_atomic(&old, &data)
    }

    fn maybe_backup(dir: &Path, file: &Path) -> Result<()> {
        if !file.exists() {
            return Ok(());
        }
        let bdir = dir.join(BACKUP_DIR);
        let mut backups = list_backups(&bdir);
        let newest = backups.last().and_then(|p| backup_ts(p)).unwrap_or(0);
        let now = now_ms();
        if now.saturating_sub(newest) < BACKUP_INTERVAL_MS {
            return Ok(());
        }
        fs::create_dir_all(&bdir).map_err(io_err(&bdir))?;
        let target = bdir.join(format!("project.{now}.json"));
        let data = fs::read(file).map_err(io_err(file))?;
        write_atomic(&target, &data)?;
        backups.push(target);
        while backups.len() > MAX_BACKUPS {
            let old = backups.remove(0);
            let _ = fs::remove_file(old);
        }
        Ok(())
    }

    /// Forces a backup now (used when opening a project).
    pub fn backup_now(&self, id: ProjectId) -> Result<()> {
        let dir = self.dir(id);
        let file = dir.join(PROJECT_FILE);
        if !file.exists() {
            return Ok(());
        }
        let bdir = dir.join(BACKUP_DIR);
        fs::create_dir_all(&bdir).map_err(io_err(&bdir))?;
        let data = fs::read(&file).map_err(io_err(&file))?;
        write_atomic(&bdir.join(format!("project.{}.json", now_ms())), &data)?;
        let mut backups = list_backups(&bdir);
        while backups.len() > MAX_BACKUPS {
            let old = backups.remove(0);
            let _ = fs::remove_file(old);
        }
        Ok(())
    }

    /// Opens a project, taking the lock. A stale lock triggers recovery from
    /// the newest readable of project.json and backups.
    pub fn open(&self, id: ProjectId) -> Result<Opened> {
        let dir = self.dir(id);
        if !dir.exists() {
            return Err(IoError::NotFound(id.to_string()));
        }
        let lock = dir.join(LOCK_FILE);
        let mut crashed = false;
        if let Ok(s) = fs::read_to_string(&lock) {
            let pid: u32 = s.trim().parse().unwrap_or(0);
            if pid != 0 && pid != std::process::id() && pid_alive(pid) {
                return Err(IoError::Locked(pid));
            }
            crashed = pid != std::process::id();
        }
        let file = dir.join(PROJECT_FILE);
        let (project, recovered_from) = match load_file(&file) {
            Ok(p) if !crashed => (p, None),
            primary => {
                // Recovery: pick the newest readable candidate.
                let mut candidates: Vec<PathBuf> = list_backups(&dir.join(BACKUP_DIR));
                candidates.reverse();
                let mut chosen: Option<(Project, PathBuf)> = None;
                if let Ok(p) = primary {
                    chosen = Some((p, file.clone()));
                }
                let primary_mtime = mtime(&file);
                for c in candidates {
                    if chosen.as_ref().is_some_and(|_| mtime(&c) <= primary_mtime) {
                        break;
                    }
                    if let Ok(p) = load_file(&c) {
                        chosen = Some((p, c));
                        break;
                    }
                }
                let (p, from) = chosen.ok_or_else(|| IoError::Format {
                    path: file.display().to_string(),
                    msg: "no readable project or backup".into(),
                })?;
                tracing::warn!(project = %id, from = %from.display(), "recovered project after unclean shutdown");
                (p, Some(from))
            }
        };
        write_atomic(&lock, std::process::id().to_string().as_bytes())?;
        let mut project = project;
        find_inside(&mut project, &dir);
        Ok(Opened { project, recovered_from })
    }

    /// Releases the lock.
    pub fn close(&self, id: ProjectId) {
        let _ = fs::remove_file(self.dir(id).join(LOCK_FILE));
    }

    pub fn rename(&self, id: ProjectId, name: &str) -> Result<()> {
        let file = self.dir(id).join(PROJECT_FILE);
        let mut p = load_file(&file)?;
        name.trim().clone_into(&mut p.name);
        self.save(&p)
    }

    pub fn duplicate(&self, id: ProjectId) -> Result<Project> {
        let name = format!("{} copy", load_file(&self.dir(id).join(PROJECT_FILE))?.name);
        let new = self.copy_to(id, self, &name)?;
        load_file(&self.dir(new).join(PROJECT_FILE))
    }

    /// The store of templates.
    pub fn templates(&self) -> Self {
        Self::new(self.root.join(TEMPLATE_DIR))
    }

    /// Copies a project with its cover and the files in its folder.
    pub fn copy_to(&self, id: ProjectId, to: &Self, name: &str) -> Result<ProjectId> {
        self.copy_state(id, load_file(&self.dir(id).join(PROJECT_FILE))?, to, name)
    }

    fn copy_state(&self, id: ProjectId, mut p: Project, to: &Self, name: &str) -> Result<ProjectId> {
        let from = self.dir(id);
        find_inside(&mut p, &from);
        p.id = ProjectId::new();
        let name = name.trim();
        if !name.is_empty() {
            name.clone_into(&mut p.name);
        }
        let dir = to.dir(p.id);
        fs::create_dir_all(&dir).map_err(io_err(&dir))?;
        if let Some(cover) = self.cover_path(id)
            && let Some(name) = cover.file_name()
        {
            let _ = fs::copy(&cover, dir.join(name));
        }
        // The copy must live on when the original is deleted.
        for a in p.media.values_mut() {
            let Ok(rel) = Path::new(&a.path).strip_prefix(&from) else { continue };
            let (src, dst) = (from.join(rel), dir.join(rel));
            if let Some(d) = dst.parent() {
                fs::create_dir_all(d).map_err(io_err(d))?;
            }
            // The same file under a second name takes no space.
            if src.exists() && !dst.exists() && fs::hard_link(&src, &dst).is_err() {
                fs::copy(&src, &dst).map_err(io_err(&src))?;
            }
            a.path = dst.display().to_string();
        }
        to.save(&p)?;
        Ok(p.id)
    }

    /// Removes a project at once, without the trash (templates).
    pub fn remove(&self, id: ProjectId) -> Result<()> {
        let dir = self.dir(id);
        if !dir.join(META_FILE).exists() {
            return Err(IoError::NotFound(id.to_string()));
        }
        fs::remove_dir_all(&dir).map_err(io_err(&dir))
    }

    /// Earlier states of a project, newest first.
    pub fn backups(&self, id: ProjectId) -> Vec<BackupInfo> {
        let mut out: Vec<BackupInfo> = list_backups(&self.dir(id).join(BACKUP_DIR))
            .iter()
            .filter_map(|f| {
                let p = load_file(f).ok()?;
                let clip_count = p.timeline.clips().count() as u32;
                Some(BackupInfo { at: backup_ts(f)?, duration: p.duration(), clip_count })
            })
            .collect();
        out.reverse();
        out
    }

    /// Makes a project of its own from the backup of time `at`.
    pub fn restore_backup(&self, id: ProjectId, at: u64) -> Result<ProjectId> {
        let p = load_file(&self.dir(id).join(BACKUP_DIR).join(format!("project.{at}.json")))?;
        let name = format!("{} (backup)", p.name);
        self.copy_state(id, p, self, &name)
    }

    pub fn delete(&self, id: ProjectId) -> Result<()> {
        let dir = self.dir(id);
        if !dir.join(META_FILE).exists() {
            return Err(IoError::NotFound(id.to_string()));
        }
        if let Some(pid) = self.foreign_lock(id) {
            return Err(IoError::Locked(pid));
        }
        let trash = self.root.join(TRASH_DIR);
        fs::create_dir_all(&trash).map_err(io_err(&trash))?;
        self.close(id);
        fs::rename(&dir, trash.join(format!("{id}-{}", now_ms()))).map_err(io_err(&dir))
    }

    /// Process id of another running Flickline that has this project open.
    fn foreign_lock(&self, id: ProjectId) -> Option<u32> {
        let pid: u32 = fs::read_to_string(self.dir(id).join(LOCK_FILE)).ok()?.trim().parse().ok()?;
        (pid != 0 && pid != std::process::id() && pid_alive(pid)).then_some(pid)
    }

    /// Deleted projects, most recently deleted first.
    pub fn trash(&self) -> Vec<TrashedProject> {
        let Ok(rd) = fs::read_dir(self.root.join(TRASH_DIR)) else { return Vec::new() };
        let mut out: Vec<TrashedProject> = rd
            .flatten()
            .filter_map(|e| {
                let key = e.file_name().into_string().ok()?;
                let deleted_ms = trash_ts(&key)?;
                let mut meta: ProjectMeta = serde_json::from_slice(&fs::read(e.path().join(META_FILE)).ok()?).ok()?;
                meta.cover = None;
                Some(TrashedProject { key, deleted_ms, meta })
            })
            .collect();
        out.sort_by_key(|t| std::cmp::Reverse(t.deleted_ms));
        out
    }

    fn trash_entry(&self, key: &str) -> Result<PathBuf> {
        let dir = self.root.join(TRASH_DIR).join(key);
        if trash_ts(key).is_none() || key.contains(['/', '\\']) || !dir.is_dir() {
            return Err(IoError::NotFound(key.to_owned()));
        }
        Ok(dir)
    }

    /// Moves a deleted project back to the project list.
    pub fn restore(&self, key: &str) -> Result<ProjectId> {
        let dir = self.trash_entry(key)?;
        let meta = fs::read(dir.join(META_FILE)).map_err(io_err(&dir))?;
        let meta: ProjectMeta = serde_json::from_slice(&meta)
            .map_err(|e| IoError::Format { path: dir.display().to_string(), msg: e.to_string() })?;
        let target = self.dir(meta.id);
        if target.exists() {
            return Err(IoError::Format { path: target.display().to_string(), msg: "project already exists".into() });
        }
        fs::rename(&dir, &target).map_err(io_err(&target))?;
        Ok(meta.id)
    }

    /// Permanently removes one deleted project.
    pub fn purge(&self, key: &str) -> Result<()> {
        let dir = self.trash_entry(key)?;
        fs::remove_dir_all(&dir).map_err(io_err(&dir))
    }

    /// Permanently removes projects deleted at least `age_ms` ago (0 = all).
    pub fn purge_older_than(&self, age_ms: u64) -> usize {
        let limit = now_ms().saturating_sub(age_ms);
        self.trash().iter().filter(|t| t.deleted_ms <= limit).filter(|t| self.purge(&t.key).is_ok()).count()
    }
}

/// Deletion time encoded in a trash entry's name (`<project id>-<ms>`).
fn trash_ts(key: &str) -> Option<u64> {
    let (id, ms) = key.rsplit_once('-')?;
    id.parse::<ProjectId>().ok()?;
    ms.parse().ok()
}

fn mtime(p: &Path) -> u64 {
    fs::metadata(p)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis() as u64)
}

fn backup_ts(p: &Path) -> Option<u64> {
    p.file_name()?.to_str()?.strip_prefix("project.")?.strip_suffix(".json")?.parse().ok()
}

fn list_backups(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = fs::read_dir(dir) else { return Vec::new() };
    let mut v: Vec<(u64, PathBuf)> = rd.flatten().filter_map(|e| backup_ts(&e.path()).map(|t| (t, e.path()))).collect();
    v.sort_by_key(|(t, _)| *t);
    v.into_iter().map(|(_, p)| p).collect()
}

/// Points files that lie in the project's folder there, wherever it is now.
fn find_inside(p: &mut Project, dir: &Path) {
    for a in p.media.values_mut() {
        let Some(rel) = a.rel_path.as_deref() else { continue };
        let plain = Path::new(rel).components().all(|c| matches!(c, std::path::Component::Normal(_)));
        let here = dir.join(rel);
        if plain && here.exists() {
            a.path = here.display().to_string();
        }
    }
}

/// Loads and migrates a project file.
pub fn load_file(path: &Path) -> Result<Project> {
    let bytes = fs::read(path).map_err(io_err(path))?;
    let value: serde_json::Value = serde_json::from_slice(&bytes)
        .map_err(|e| IoError::Format { path: path.display().to_string(), msg: e.to_string() })?;
    migrate(value).map_err(|e| match e {
        IoError::Format { msg, .. } => IoError::Format { path: path.display().to_string(), msg },
        other => other,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use cl_model::{Command, TrackKind, apply};

    #[test]
    fn roundtrip_and_list() {
        let d = tempfile::tempdir().unwrap();
        let s = ProjectStore::new(d.path());
        let mut p = s.create("Alpha", None).unwrap();
        apply(&mut p, &Command::AddTrack { kind: TrackKind::Text, index: None }).unwrap();
        s.save(&p).unwrap();
        let o = s.open(p.id).unwrap();
        assert_eq!(o.project, p);
        assert!(o.recovered_from.is_none());
        let list = s.list().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "Alpha");
        // Same process may reopen.
        assert!(s.open(p.id).is_ok());
        s.close(p.id);
        s.rename(p.id, "Beta").unwrap();
        assert_eq!(s.list().unwrap()[0].name, "Beta");
        let dup = s.duplicate(p.id).unwrap();
        assert_eq!(s.list().unwrap().len(), 2);
        s.delete(dup.id).unwrap();
        assert_eq!(s.list().unwrap().len(), 1);
    }

    #[test]
    fn a_project_without_meta_is_listed() {
        let d = tempfile::tempdir().unwrap();
        let s = ProjectStore::new(d.path());
        let (a, b) = (s.create("Lost", None).unwrap(), s.create("Damaged", None).unwrap());
        fs::remove_file(s.dir(a.id).join(META_FILE)).unwrap();
        fs::write(s.dir(b.id).join(META_FILE), "{ broken").unwrap();
        fs::create_dir(d.path().join("something else")).unwrap();
        let mut names: Vec<_> = s.list().unwrap().into_iter().map(|m| m.name).collect();
        names.sort();
        assert_eq!(names, ["Damaged", "Lost"]);
    }

    #[test]
    fn deleted_projects_can_be_restored_until_purged() {
        let d = tempfile::tempdir().unwrap();
        let s = ProjectStore::new(d.path());
        let p = s.create("Keep me", None).unwrap();
        s.delete(p.id).unwrap();
        assert_eq!(s.list().unwrap().len(), 0);
        let t = s.trash();
        assert_eq!(t.len(), 1);
        assert_eq!(t[0].meta.name, "Keep me");
        assert_eq!(s.purge_older_than(60_000), 0, "fresh deletions stay");
        assert_eq!(s.restore(&t[0].key).unwrap(), p.id);
        assert_eq!(s.open(p.id).unwrap().project, p);
        s.close(p.id);
        assert_eq!(s.trash().len(), 0);
        s.delete(p.id).unwrap();
        assert!(s.purge("../escape").is_err());
        assert_eq!(s.purge_older_than(0), 1);
        assert!(s.trash().is_empty() && s.list().unwrap().is_empty());
    }

    #[test]
    fn stale_lock_recovers_from_backup_when_main_corrupt() {
        let d = tempfile::tempdir().unwrap();
        let s = ProjectStore::new(d.path());
        let p = s.create("Crashy", None).unwrap();
        s.backup_now(p.id).unwrap();
        // Simulate a crash: stale lock of a dead pid + corrupted project.json.
        fs::write(s.dir(p.id).join(LOCK_FILE), "999999999").unwrap();
        fs::write(s.dir(p.id).join(PROJECT_FILE), "{ broken").unwrap();
        let o = s.open(p.id).unwrap();
        assert_eq!(o.project, p);
        assert!(o.recovered_from.unwrap().to_string_lossy().contains("backups"));
    }

    #[test]
    fn live_foreign_lock_rejected() {
        let d = tempfile::tempdir().unwrap();
        let s = ProjectStore::new(d.path());
        let p = s.create("L", None).unwrap();
        // A real, live foreign process: it waits on stdin until we close it.
        let mut child = if cfg!(windows) {
            std::process::Command::new("findstr").arg("x").stdin(std::process::Stdio::piped()).spawn()
        } else {
            std::process::Command::new("cat").stdin(std::process::Stdio::piped()).spawn()
        }
        .unwrap();
        let pid = child.id();
        fs::write(s.dir(p.id).join(LOCK_FILE), pid.to_string()).unwrap();
        let locked = matches!(s.open(p.id), Err(IoError::Locked(x)) if x == pid);
        let _ = child.kill();
        let _ = child.wait();
        assert!(locked, "a lock held by a running process must be rejected");
        // Once that process is gone the lock is stale and the project opens.
        assert!(s.open(p.id).is_ok());
    }

    #[test]
    fn first_save_in_a_new_format_keeps_the_old_file() {
        let tmp = tempfile::tempdir().unwrap();
        let s = ProjectStore::new(tmp.path());
        let raw = include_str!("../tests/fixtures/project_v1.json");
        let mut p = migrate(serde_json::from_str(raw).unwrap()).unwrap();
        let dir = s.dir(p.id);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(PROJECT_FILE), raw).unwrap();
        s.save(&p).unwrap();
        p.name = "later".into();
        s.save(&p).unwrap();
        assert_eq!(fs::read_to_string(dir.join("project.v1.json")).unwrap(), raw);
        assert!(!dir.join("project.v2.json").exists());
    }

    #[test]
    fn backups_rotate() {
        let d = tempfile::tempdir().unwrap();
        let s = ProjectStore::new(d.path());
        let p = s.create("B", None).unwrap();
        for _ in 0..15 {
            s.backup_now(p.id).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert_eq!(list_backups(&s.dir(p.id).join(BACKUP_DIR)).len(), MAX_BACKUPS);
    }
}
