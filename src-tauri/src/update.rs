//! Updates (ADR-0022): look for a release, download it, check it, install it, start again.
//!
//! | Installed as | How the new version replaces the old one |
//! |---|---|
//! | `.rpm`, `.deb` | `flickline-update-helper`, through polkit and without a password |
//! | AppImage | the file is replaced in one step |
//! | Windows installer | the new installer runs without questions after the app has closed |
//! | anything else | the person downloads it (archives, Flatpak, development builds) |
//!
//! Until the new version is in place the app keeps running, so a failure costs nothing.

use cl_update::{Download, HELPER_PATH, Manifest, Version, helper_exit, verify_package};
use serde::Serialize;
use std::io::{Seek, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::Manager;
use tauri::ipc::Channel;

const RELEASES: &str = "https://github.com/sohaib572010-cmd/flickline/releases";
/// Only a build can change the address, for tests of the whole update.
const MANIFEST_URL: &str = match option_env!("FLICKLINE_BUILD_UPDATE_URL") {
    Some(url) => url,
    None => "https://github.com/sohaib572010-cmd/flickline/releases/latest/download/latest.json",
};
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
/// Downloads next to an AppImage; on the same disk, so that they can take its place.
const STAGED_PREFIX: &str = ".flickline-update-";
/// Interrupted downloads continue; this many failures in a row without a new byte end them.
const ATTEMPTS: u32 = 5;

/// How this copy was installed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum InstallKind {
    Nsis,
    Appimage,
    Deb,
    Rpm,
    Manual,
}

impl InstallKind {
    fn key(self) -> &'static str {
        match self {
            Self::Nsis => "nsis",
            Self::Appimage => "appimage",
            Self::Deb => "deb",
            Self::Rpm => "rpm",
            Self::Manual => "manual",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "phase", rename_all = "camelCase")]
pub enum UpdateProgress {
    Downloading { downloaded: u64, total: Option<u64> },
    Installing,
    Restarting,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UpdateDownload {
    name: String,
    url: String,
    size: u64,
}

impl From<Download> for UpdateDownload {
    fn from(d: Download) -> Self {
        Self { name: d.name, url: d.url, size: d.size }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    current_version: String,
    latest_version: String,
    update_available: bool,
    install_kind: InstallKind,
    release_url: String,
    release_notes: Option<String>,
    published_at: Option<String>,
    downloads: Vec<UpdateDownload>,
}

/// The mark the bundler leaves in the program tells the package format, but copies in the
/// archives can carry one too: the surroundings have to agree.
pub fn install_kind() -> InstallKind {
    use tauri::utils::config::BundleType;

    if std::env::var_os("FLATPAK_ID").is_some() {
        return InstallKind::Manual;
    }
    let Ok(exe) = tauri::utils::platform::current_exe() else { return InstallKind::Manual };
    match tauri::utils::platform::bundle_type() {
        // The portable archive has no uninstaller.
        Some(BundleType::Nsis) if cfg!(windows) && exe.with_file_name("uninstall.exe").is_file() => InstallKind::Nsis,
        Some(BundleType::AppImage) if appimage().is_some() => InstallKind::Appimage,
        Some(BundleType::Deb) if exe.starts_with("/usr") && can_use_helper() => InstallKind::Deb,
        Some(BundleType::Rpm) if exe.starts_with("/usr") && can_use_helper() => InstallKind::Rpm,
        _ => InstallKind::Manual,
    }
}

fn appimage() -> Option<PathBuf> {
    // Links to the AppImage stay; the file they lead to is replaced.
    std::env::var_os("APPIMAGE").and_then(|p| std::fs::canonicalize(p).ok()).filter(|p| p.is_file())
}

/// Systems based on images (Silverblue) have a read-only `/usr`.
fn can_use_helper() -> bool {
    Path::new(HELPER_PATH).is_file() && !Path::new("/run/ostree-booted").exists()
}

fn client() -> Result<reqwest::Client, String> {
    let _ = rustls::crypto::ring::default_provider().install_default();
    reqwest::Client::builder()
        .https_only(true)
        .connect_timeout(Duration::from_secs(15))
        // Between two pieces of data: large downloads on slow lines are fine.
        .read_timeout(Duration::from_secs(30))
        .user_agent(concat!("Flickline/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| format!("Could not reach GitHub: {e}"))
}

async fn manifest(client: &reqwest::Client) -> Result<Manifest, String> {
    let resp = client
        .get(MANIFEST_URL)
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .map_err(|e| format!("Could not reach GitHub: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("GitHub returned HTTP {}", resp.status().as_u16()));
    }
    resp.json().await.map_err(|e| format!("Could not fetch update information: {e}"))
}

fn current_version() -> Result<Version, String> {
    Version::parse(CURRENT_VERSION).map_err(|e| e.to_string())
}

/// Asks GitHub for the newest release.
pub async fn check() -> Result<UpdateInfo, String> {
    Ok(describe(manifest(&client()?).await?, &current_version()?, install_kind(), std::env::consts::OS))
}

fn describe(m: Manifest, current: &Version, kind: InstallKind, os: &str) -> UpdateInfo {
    // A release that lacks our package can still be downloaded by hand.
    let install_kind = if m.package(kind.key()).is_some() { kind } else { InstallKind::Manual };
    UpdateInfo {
        update_available: m.version > *current,
        current_version: current.to_string(),
        latest_version: m.version.to_string(),
        install_kind,
        release_url: format!("{RELEASES}/tag/v{}", m.version),
        downloads: m.downloads_for(os, kind.key()).into_iter().map(Into::into).collect(),
        release_notes: m.notes,
        published_at: m.pub_date,
    }
}

/// What to start when the app has closed: the new version, or its installer.
static NEXT: Mutex<Option<Command>> = Mutex::new(None);
static BUSY: AtomicBool = AtomicBool::new(false);

/// Installs the newest release and closes the app; [`start_next`] opens the new version.
pub async fn install(handle: tauri::AppHandle, progress: Channel<UpdateProgress>) -> Result<(), String> {
    if BUSY.swap(true, Ordering::AcqRel) {
        return Err("An update is already being installed".to_owned());
    }
    let staged = Staged::default();
    let result = install_from(&handle, &progress, &staged).await;
    if let Err(e) = &result {
        tracing::error!(e, "the update failed");
        staged.remove();
        BUSY.store(false, Ordering::Release);
    }
    result
}

/// The downloaded file, removed when the update fails.
#[derive(Default)]
struct Staged(Mutex<Option<PathBuf>>);

impl Staged {
    fn set(&self, path: PathBuf) {
        if let Ok(mut s) = self.0.lock() {
            *s = Some(path);
        }
    }
    fn remove(&self) {
        if let Some(p) = self.0.lock().ok().and_then(|mut s| s.take()) {
            let _ = std::fs::remove_file(p);
        }
    }
}

async fn install_from(
    handle: &tauri::AppHandle,
    progress: &Channel<UpdateProgress>,
    staged: &Staged,
) -> Result<(), String> {
    let exporting = || handle.try_state::<Arc<cl_app::App>>().is_some_and(|core| core.exporting());
    let wait_for_export = || "Finish or cancel the export first, then update".to_owned();
    if exporting() {
        return Err(wait_for_export());
    }
    let kind = install_kind();
    let client = client()?;
    let manifest = manifest(&client).await?;
    if manifest.version <= current_version()? {
        return Err("No update is available for this installation.".to_owned());
    }
    let package = manifest
        .package(kind.key())
        .ok_or("This copy of Flickline cannot update itself; please download the new version.")?;
    let (version, signature) = (manifest.version.clone(), package.signature.clone());
    tracing::info!(%version, url = package.url, ?kind, "updating");

    let path = staging_path(kind)?;
    staged.set(path.clone());
    let mut last = Instant::now();
    download(&client, &package.url, &path, |downloaded, total| {
        // Often enough for a smooth bar.
        if last.elapsed() > Duration::from_millis(80) || Some(downloaded) == total {
            last = Instant::now();
            let _ = progress.send(UpdateProgress::Downloading { downloaded, total });
        }
    })
    .await?;

    if exporting() {
        return Err(wait_for_export());
    }
    let _ = progress.send(UpdateProgress::Installing);
    let next = tauri::async_runtime::spawn_blocking(move || {
        let bytes = std::fs::read(&path).map_err(|e| format!("Installation failed: {e}"))?;
        // The manifest is not signed: the signature decides which version this is.
        let signed = verify_package(&bytes, &signature).map_err(|e| e.to_string())?;
        drop(bytes);
        if signed != version {
            return Err(format!("Installation failed: expected version {version}, got {signed}"));
        }
        replace(kind, &path, &signature)
    })
    .await
    .map_err(|e| format!("Installation failed: {e}"))??;

    let _ = progress.send(UpdateProgress::Restarting);
    if let Ok(mut n) = NEXT.lock() {
        *n = Some(next);
    }
    // Saves the project (`RunEvent::Exit`), then `start_next`.
    handle.exit(0);
    Ok(())
}

/// Called last, when the project is saved and all work has stopped.
pub fn start_next() {
    let Some(mut next) = NEXT.lock().ok().and_then(|mut n| n.take()) else { return };
    tracing::info!(?next, "starting the new version");
    #[cfg(target_os = "linux")]
    keep_files_private(&mut next);
    if let Err(e) = next.stdin(Stdio::null()).spawn() {
        tracing::error!(%e, "could not start the new version");
    }
}

/// An AppImage stays mounted, and its deleted file on the disk, for as long as a process has the
/// pipe of its runtime open. The new version must not inherit that.
#[cfg(target_os = "linux")]
fn keep_files_private(c: &mut Command) {
    use std::os::unix::process::CommandExt;
    // SAFETY: a single system call, which may be made between fork and exec. It only marks the
    // descriptors after stderr as close-on-exec; where it is missing (before Linux 5.11) it fails
    // without an effect.
    unsafe {
        c.pre_exec(|| {
            libc::syscall(libc::SYS_close_range, 3_u32, u32::MAX, libc::CLOSE_RANGE_CLOEXEC);
            Ok(())
        });
    }
}

/// Removes what an update left behind.
pub fn clean_up() {
    let _ = std::fs::remove_dir_all(staging_dir());
    let Some(dir) = appimage().and_then(|p| p.parent().map(Path::to_path_buf)) else { return };
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if entry.file_name().to_string_lossy().starts_with(STAGED_PREFIX) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

fn staging_dir() -> PathBuf {
    cl_app::AppPaths::from_env().cache_dir.join("update")
}

fn staging_path(kind: InstallKind) -> Result<PathBuf, String> {
    if kind == InstallKind::Appimage {
        let app = appimage().ok_or("Installation failed: the AppImage was moved")?;
        return Ok(app.with_file_name(format!("{STAGED_PREFIX}{}", std::process::id())));
    }
    let dir = staging_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("Download failed: {e}"))?;
    Ok(dir.join(if kind == InstallKind::Nsis { "Flickline-setup.exe" } else { "package" }))
}

/// Downloads to `path`; continues where it stopped when the connection breaks.
async fn download(
    client: &reqwest::Client,
    url: &str,
    path: &Path,
    mut progress: impl FnMut(u64, Option<u64>),
) -> Result<(), String> {
    let mut file = std::fs::File::create(path).map_err(|e| format!("Download failed: {e}"))?;
    let mut have = 0_u64;
    let mut failures = 0;
    loop {
        let before = have;
        match fetch(client, url, &mut file, &mut have, &mut progress).await {
            Ok(()) => return file.sync_all().map_err(|e| format!("Download failed: {e}")),
            Err(Stop::Final(e)) => return Err(format!("Download failed: {e}")),
            Err(Stop::Retry(e)) => {
                failures = if have > before { 1 } else { failures + 1 };
                if failures >= ATTEMPTS {
                    return Err(format!("Download failed: {e}"));
                }
                tracing::warn!(e, have, "the download stopped; trying again");
                let wait = Duration::from_millis(500 << failures);
                let _ = tauri::async_runtime::spawn_blocking(move || std::thread::sleep(wait)).await;
            }
        }
    }
}

enum Stop {
    Retry(String),
    Final(String),
}

async fn fetch(
    client: &reqwest::Client,
    url: &str,
    file: &mut std::fs::File,
    have: &mut u64,
    progress: &mut impl FnMut(u64, Option<u64>),
) -> Result<(), Stop> {
    use reqwest::StatusCode;
    let net = |e: reqwest::Error| Stop::Retry(e.to_string());
    let disk = |e: std::io::Error| Stop::Final(e.to_string());

    let mut request = client.get(url);
    if *have > 0 {
        request = request.header("Range", format!("bytes={have}-"));
    }
    let mut resp = request.send().await.map_err(net)?;
    let status = resp.status();
    if status != StatusCode::PARTIAL_CONTENT {
        // The whole file, or nothing usable: from the start.
        *have = 0;
        file.set_len(0).map_err(disk)?;
        file.rewind().map_err(disk)?;
    }
    if !status.is_success() {
        let e = format!("GitHub returned HTTP {}", status.as_u16());
        let again = status.is_server_error()
            || matches!(status, StatusCode::TOO_MANY_REQUESTS | StatusCode::RANGE_NOT_SATISFIABLE);
        return Err(if again { Stop::Retry(e) } else { Stop::Final(e) });
    }
    let total = resp.content_length().map(|n| n + *have);
    while let Some(chunk) = resp.chunk().await.map_err(net)? {
        file.write_all(&chunk).map_err(disk)?;
        *have += chunk.len() as u64;
        progress(*have, total);
    }
    match total {
        Some(t) if *have < t => Err(Stop::Retry("the connection was closed".to_owned())),
        _ => Ok(()),
    }
}

/// Puts the new version in place of the old one. Returns what to start after closing.
fn replace(kind: InstallKind, package: &Path, signature: &str) -> Result<Command, String> {
    match kind {
        InstallKind::Appimage => {
            let app = appimage().ok_or("Installation failed: the AppImage was moved")?;
            replace_file(package, &app).map_err(|e| format!("Installation failed: {e}"))?;
            Ok(outside_appimage(Command::new(app)))
        }
        InstallKind::Deb | InstallKind::Rpm => {
            run_helper(package, signature)?;
            let _ = std::fs::remove_file(package);
            tauri::utils::platform::current_exe().map(Command::new).map_err(|e| format!("Installation failed: {e}"))
        }
        InstallKind::Nsis => {
            let mut setup = Command::new(package);
            // A progress bar without questions; replace; open the app.
            setup.args(["/P", "/UPDATE", "/R"]);
            Ok(setup)
        }
        InstallKind::Manual => {
            Err("This copy of Flickline cannot update itself; please download the new version.".to_owned())
        }
    }
}

/// The running AppImage keeps the old file open; a rename never leaves half a file.
fn replace_file(new: &Path, old: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(old)?.permissions().mode() | 0o500;
        std::fs::set_permissions(new, std::fs::Permissions::from_mode(mode))?;
    }
    std::fs::rename(new, old)
}

fn run_helper(package: &Path, signature: &str) -> Result<(), String> {
    let failed = |e: std::io::Error| format!("Installation failed: {e}");
    let out = Command::new("pkexec")
        .args(["--disable-internal-agent", HELPER_PATH, signature])
        .stdin(std::fs::File::open(package).map_err(failed)?)
        .output()
        .map_err(failed)?;
    let text = String::from_utf8_lossy(&out.stderr).trim().to_owned();
    match out.status.code() {
        Some(0) => Ok(()),
        Some(helper_exit::REJECTED | helper_exit::FAILED | helper_exit::USAGE) => {
            Err(format!("Installation failed: {text}"))
        }
        _ => {
            tracing::warn!(text, status = %out.status, "pkexec refused");
            Err("The system did not allow the installation".to_owned())
        }
    }
}

/// The new AppImage must not look for its libraries in the old one.
fn outside_appimage(mut c: Command) -> Command {
    let Some(appdir) = std::env::var("APPDIR").ok().filter(|d| d.len() > 1) else { return c };
    for (name, value) in std::env::vars_os() {
        let Some(value) = value.to_str().filter(|v| v.contains(&appdir)) else { continue };
        let kept: Vec<&str> = value.split(':').filter(|p| !p.is_empty() && !p.starts_with(&appdir)).collect();
        if kept.is_empty() {
            c.env_remove(name);
        } else {
            c.env(name, kept.join(":"));
        }
    }
    for name in ["APPDIR", "APPIMAGE", "ARGV0", "OWD"] {
        c.env_remove(name);
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    fn release(version: &str) -> Manifest {
        let json = format!(
            r#"{{ "version": "{version}", "notes": "- Faster",
                "platforms": {{ "{}-{}-rpm": {{ "url": "https://example.org/a.rpm", "signature": "s" }} }},
                "downloads": [{{ "name": "a.AppImage", "url": "https://example.org/a.AppImage", "size": 3 }},
                              {{ "name": "a.rpm", "url": "https://example.org/a.rpm", "size": 2 }}] }}"#,
            std::env::consts::OS,
            std::env::consts::ARCH,
        );
        serde_json::from_str(&json).unwrap_or_else(|e| panic!("{e}"))
    }

    #[test]
    fn describes_a_release() {
        let old = Version::new(1, 0, 0);
        let info = describe(release("1.1.0"), &old, InstallKind::Rpm, "linux");
        assert!(info.update_available);
        assert_eq!(info.install_kind, InstallKind::Rpm);
        assert!(info.release_url.ends_with("/releases/tag/v1.1.0"));
        assert_eq!(info.downloads[0].name, "a.rpm");
        for same_or_older in ["1.0.0", "0.9.0", "1.0.0-rc.1"] {
            assert!(!describe(release(same_or_older), &old, InstallKind::Rpm, "linux").update_available);
        }
        let other = describe(release("1.1.0"), &old, InstallKind::Deb, "linux");
        assert_eq!(other.install_kind, InstallKind::Manual, "no package for it in the release");
    }

    #[test]
    fn development_builds_do_not_update_themselves() {
        assert_eq!(install_kind(), InstallKind::Manual);
    }

    #[test]
    fn progress_for_the_interface() {
        let json = |p| serde_json::to_value(p).unwrap_or_default();
        assert_eq!(
            json(UpdateProgress::Downloading { downloaded: 1, total: Some(2) }),
            serde_json::json!({ "phase": "downloading", "downloaded": 1, "total": 2 })
        );
        assert_eq!(json(UpdateProgress::Installing), serde_json::json!({ "phase": "installing" }));
    }

    /// Answers each connection with the next response; returns the `Range` headers it saw.
    fn serve(responses: Vec<Vec<u8>>) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap_or_else(|e| panic!("{e}"));
        let url = listener.local_addr().map_or_default(|a| format!("http://{a}/f"));
        let thread = std::thread::spawn(move || {
            responses
                .into_iter()
                .map(|r| {
                    let Ok((mut s, _)) = listener.accept() else { return String::new() };
                    let head: Vec<String> = BufReader::new(&s)
                        .lines()
                        .map_while(Result::ok)
                        .take_while(|l| !l.is_empty())
                        .filter(|l| l.to_ascii_lowercase().starts_with("range:"))
                        .collect();
                    let _ = s.write_all(&r);
                    head.concat().to_ascii_lowercase()
                })
                .collect()
        });
        (url, thread)
    }

    fn get(name: &str, responses: Vec<Vec<u8>>) -> (Result<(), String>, Vec<u8>, Vec<String>) {
        let _ = rustls::crypto::ring::default_provider().install_default();
        let path = std::env::temp_dir().join(format!("flickline-{name}-{}", std::process::id()));
        let (url, server) = serve(responses);
        let plain = reqwest::Client::builder().no_proxy().build().unwrap_or_else(|e| panic!("{e}"));
        let result = tauri::async_runtime::block_on(download(&plain, &url, &path, |_, _| {}));
        let bytes = std::fs::read(&path).unwrap_or_default();
        let _ = std::fs::remove_file(&path);
        (result, bytes, server.join().unwrap_or_default())
    }

    #[test]
    fn a_broken_download_continues() {
        let (result, bytes, ranges) = get(
            "continue",
            vec![
                b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\nConnection: close\r\n\r\n01234".to_vec(),
                b"HTTP/1.1 206 Partial Content\r\nContent-Length: 5\r\nConnection: close\r\n\r\n56789".to_vec(),
            ],
        );
        assert_eq!(result, Ok(()));
        assert_eq!(bytes, b"0123456789");
        assert_eq!(ranges, ["", "range: bytes=5-"]);
    }

    #[test]
    fn a_server_that_cannot_continue_starts_over() {
        let (result, bytes, _) = get(
            "restart",
            vec![
                b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\nab".to_vec(),
                b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\nabcd".to_vec(),
            ],
        );
        assert_eq!(result, Ok(()));
        assert_eq!(bytes, b"abcd");
    }

    #[test]
    fn a_missing_file_fails_at_once() {
        let (result, _, _) =
            get("missing", vec![b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec()]);
        assert_eq!(result, Err("Download failed: GitHub returned HTTP 404".to_owned()));
    }
}
