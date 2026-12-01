//! GitHub Releases version checker.
//!
//! Queries GitHub's REST API (`releases/latest`) over HTTPS using rustls + ring
//! (no OpenSSL build dependency on Linux or Windows), compares SemVer versions,
//! and returns structured release metadata plus platform-filtered download assets.

use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::time::Duration;

/// GitHub Releases API endpoint for the latest stable release.
pub const LATEST_RELEASE_API_URL: &str = "https://api.github.com/repos/sohaib572010-cmd/flickline/releases/latest";

/// Fallback web page when opening releases in a browser.
pub const RELEASES_PAGE_URL: &str = "https://github.com/sohaib572010-cmd/flickline/releases/latest";

/// Network timeout so offline machines fail quickly without hanging.
const CHECK_TIMEOUT: Duration = Duration::from_secs(10);

/// Current application version baked in from `src-tauri/Cargo.toml`.
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

/// A downloadable release binary relevant to the user's platform.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateAsset {
    pub name: String,
    pub download_url: String,
    pub size: u64,
}

/// Result of checking GitHub for the latest Flickline release.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub current_version: String,
    pub latest_version: String,
    pub tag_name: String,
    pub update_available: bool,
    pub release_url: String,
    pub release_name: Option<String>,
    pub release_notes: Option<String>,
    pub published_at: Option<String>,
    pub assets: Vec<UpdateAsset>,
}

#[derive(Debug, Deserialize)]
struct GhRelease {
    tag_name: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    html_url: Option<String>,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

#[derive(Debug, Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PreIdent {
    Num(u64),
    Alpha(String),
}

impl Ord for PreIdent {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Num(a), Self::Num(b)) => a.cmp(b),
            (Self::Num(_), Self::Alpha(_)) => Ordering::Less,
            (Self::Alpha(_), Self::Num(_)) => Ordering::Greater,
            (Self::Alpha(a), Self::Alpha(b)) => a.cmp(b),
        }
    }
}

impl PartialOrd for PreIdent {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Parsed Semantic Version (`major.minor.patch[-prerelease]`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemVer {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pre: Vec<PreIdent>,
}

impl SemVer {
    /// Parses a version string such as `"0.1.1"`, `"v0.2.0"`, or `"1.0.0-rc.1+build.4"`.
    pub fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        let without_v = trimmed.strip_prefix('v').or_else(|| trimmed.strip_prefix('V')).unwrap_or(trimmed);
        // Build metadata (`+...`) does not affect version precedence.
        let without_build = without_v.split('+').next().unwrap_or("");
        let (core, pre_str) = match without_build.split_once('-') {
            Some((c, p)) if !p.is_empty() => (c, Some(p)),
            Some((c, _)) => (c, None),
            None => (without_build, None),
        };
        let mut parts = core.split('.');
        let major = parts.next()?.parse::<u64>().ok()?;
        let minor = parts.next()?.parse::<u64>().ok()?;
        let patch = match parts.next() {
            Some(p) => p.parse::<u64>().ok()?,
            None => 0,
        };
        if parts.next().is_some() {
            return None;
        }
        let pre = match pre_str {
            Some(p) => {
                let mut idents = Vec::new();
                for ident in p.split('.') {
                    if ident.is_empty() {
                        return None;
                    }
                    if ident.bytes().all(|b| b.is_ascii_digit()) {
                        if let Ok(n) = ident.parse::<u64>() {
                            idents.push(PreIdent::Num(n));
                        } else {
                            idents.push(PreIdent::Alpha(ident.to_owned()));
                        }
                    } else {
                        idents.push(PreIdent::Alpha(ident.to_owned()));
                    }
                }
                idents
            }
            None => Vec::new(),
        };
        Some(Self { major, minor, patch, pre })
    }

    /// Canonical display form without a leading `v` (e.g. `"0.1.2"` or `"0.2.0-rc.1"`).
    pub fn normalized(&self) -> String {
        if self.pre.is_empty() {
            format!("{}.{}.{}", self.major, self.minor, self.patch)
        } else {
            let pre: Vec<String> = self
                .pre
                .iter()
                .map(|p| match p {
                    PreIdent::Num(n) => n.to_string(),
                    PreIdent::Alpha(s) => s.clone(),
                })
                .collect();
            format!("{}.{}.{}-{}", self.major, self.minor, self.patch, pre.join("."))
        }
    }
}

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch).cmp(&(other.major, other.minor, other.patch)).then_with(|| {
            match (self.pre.is_empty(), other.pre.is_empty()) {
                (true, true) => Ordering::Equal,
                // A normal release has higher precedence than a pre-release.
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                (false, false) => self.pre.cmp(&other.pre),
            }
        })
    }
}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn has_ext(name: &str, ext: &str) -> bool {
    std::path::Path::new(name).extension().is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

fn asset_priority(name: &str, os: &str) -> Option<u8> {
    let lower = name.to_ascii_lowercase();
    if lower.contains("sha256") || has_ext(name, "txt") || has_ext(name, "sig") || has_ext(name, "asc") {
        return None;
    }
    match os {
        "windows" => {
            if has_ext(name, "exe") {
                Some(0)
            } else if has_ext(name, "msi") {
                Some(1)
            } else if has_ext(name, "zip") {
                Some(2)
            } else {
                None
            }
        }
        "linux" => {
            if has_ext(name, "appimage") {
                Some(0)
            } else if has_ext(name, "deb") {
                Some(1)
            } else if has_ext(name, "rpm") {
                Some(2)
            } else if lower.ends_with(".tar.gz") {
                Some(3)
            } else {
                None
            }
        }
        "macos" => {
            if has_ext(name, "dmg") {
                Some(0)
            } else if lower.ends_with(".tar.gz") || has_ext(name, "zip") {
                Some(1)
            } else {
                None
            }
        }
        _ => None,
    }
}

fn select_platform_assets(assets: &[GhAsset], os: &str) -> Vec<UpdateAsset> {
    let mut matched: Vec<(u8, UpdateAsset)> = assets
        .iter()
        .filter(|a| is_safe_https_url(&a.browser_download_url))
        .filter_map(|a| {
            let prio = asset_priority(&a.name, os)?;
            Some((
                prio,
                UpdateAsset { name: a.name.clone(), download_url: a.browser_download_url.clone(), size: a.size },
            ))
        })
        .collect();
    matched.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.name.cmp(&b.1.name)));
    matched.into_iter().map(|(_, asset)| asset).collect()
}

fn clean_opt(s: Option<String>) -> Option<String> {
    s.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
}

/// Validates that an external URL is a well-formed `https://` URL before opening it.
pub fn is_safe_https_url(url: &str) -> bool {
    let trimmed = url.trim();
    if !trimmed.starts_with("https://") {
        return false;
    }
    if trimmed.len() <= "https://".len() {
        return false;
    }
    !trimmed.chars().any(|c| c.is_whitespace() || c.is_control())
}

fn evaluate_release(release: GhRelease, current_version: &str, os: &str) -> Result<UpdateInfo, String> {
    let current = SemVer::parse(current_version)
        .ok_or_else(|| format!("Invalid current application version: {current_version}"))?;
    let latest = SemVer::parse(&release.tag_name)
        .ok_or_else(|| format!("Invalid latest release tag from GitHub: {}", release.tag_name))?;

    let update_available = !release.draft && !release.prerelease && latest > current;
    let release_url = release.html_url.filter(|u| is_safe_https_url(u)).unwrap_or_else(|| RELEASES_PAGE_URL.to_owned());

    Ok(UpdateInfo {
        current_version: current.normalized(),
        latest_version: latest.normalized(),
        tag_name: release.tag_name,
        update_available,
        release_url,
        release_name: clean_opt(release.name),
        release_notes: clean_opt(release.body),
        published_at: clean_opt(release.published_at),
        assets: select_platform_assets(&release.assets, os),
    })
}

/// Installs the process-wide rustls crypto provider (ring) once; shared with the updater plugin.
pub fn ensure_crypto_provider() {
    let _ = rustls::crypto::ring::default_provider().install_default();
}

async fn check_url(url: &str, current_version: &str, os: &str) -> Result<UpdateInfo, String> {
    ensure_crypto_provider();
    let client = reqwest::Client::builder()
        .timeout(CHECK_TIMEOUT)
        .user_agent(format!("Flickline/{current_version}"))
        .build()
        .map_err(|e| format!("Failed to initialize HTTP client: {e}"))?;

    let resp = client
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .send()
        .await
        .map_err(|e| format!("Could not reach GitHub: {e}"))?;

    let status = resp.status();
    if status == reqwest::StatusCode::NOT_FOUND {
        return Err("No published releases found on GitHub".to_owned());
    }
    if status == reqwest::StatusCode::FORBIDDEN || status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        return Err("GitHub API rate limit exceeded; please try again later".to_owned());
    }
    if !status.is_success() {
        return Err(format!("GitHub returned HTTP {}", status.as_u16()));
    }

    let release = resp.json::<GhRelease>().await.map_err(|e| format!("Invalid response from GitHub: {e}"))?;

    evaluate_release(release, current_version, os)
}

/// Checks GitHub Releases for the latest stable version of Flickline.
pub async fn check_for_updates() -> Result<UpdateInfo, String> {
    check_url(LATEST_RELEASE_API_URL, CURRENT_VERSION, std::env::consts::OS).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_parsing_and_ordering() {
        let v010 = SemVer::parse("0.1.0");
        let v011 = SemVer::parse("v0.1.1");
        let v012 = SemVer::parse("V0.1.2");
        let patch_ten = SemVer::parse("0.1.10");
        let v020 = SemVer::parse("v0.2.0+meta");
        let v100_alpha = SemVer::parse("1.0.0-alpha.1");
        let v100_beta = SemVer::parse("1.0.0-beta.2");
        let v100_beta10 = SemVer::parse("1.0.0-beta.10");
        let v100 = SemVer::parse("1.0.0");

        assert!(v010 < v011);
        assert!(v011 < v012);
        assert!(v012 < patch_ten);
        assert!(patch_ten < v020);
        assert!(v020 < v100_alpha);
        assert!(v100_alpha < v100_beta);
        assert!(v100_beta < v100_beta10);
        assert!(v100_beta10 < v100);

        assert_eq!(SemVer::parse("v0.1.1"), SemVer::parse("0.1.1"));
        assert_eq!(SemVer::parse("0.2"), SemVer::parse("0.2.0"));
        assert_eq!(SemVer::parse("not-a-version"), None);
        assert_eq!(SemVer::parse("1.2.3.4"), None);
        assert_eq!(SemVer::parse("1.0.0-"), Some(SemVer { major: 1, minor: 0, patch: 0, pre: vec![] }));
        assert_eq!(v011.map(|v| v.normalized()), Some("0.1.1".to_owned()));
        assert_eq!(v100_beta.map(|v| v.normalized()), Some("1.0.0-beta.2".to_owned()));
    }

    #[test]
    fn evaluate_release_detects_newer_version_and_filters_assets() {
        let json = r####"{
            "tag_name": "v0.2.0",
            "name": "Flickline v0.2.0",
            "body": "### Highlights\n- Faster exports",
            "html_url": "https://github.com/sohaib572010-cmd/flickline/releases/tag/v0.2.0",
            "published_at": "2026-12-05T12:00:00Z",
            "draft": false,
            "prerelease": false,
            "assets": [
                { "name": "SHA256SUMS.txt", "browser_download_url": "https://github.com/example/SHA256SUMS.txt", "size": 512 },
                { "name": "Flickline-linux-x86_64.rpm", "browser_download_url": "https://github.com/example/f.rpm", "size": 100 },
                { "name": "Flickline-linux-x86_64.AppImage", "browser_download_url": "https://github.com/example/f.AppImage", "size": 200 },
                { "name": "Flickline-linux-amd64.deb", "browser_download_url": "https://github.com/example/f.deb", "size": 150 },
                { "name": "Flickline-linux-x86_64.tar.gz", "browser_download_url": "https://github.com/example/f.tar.gz", "size": 180 },
                { "name": "Flickline-windows-x64-portable.zip", "browser_download_url": "https://github.com/example/f.zip", "size": 300 },
                { "name": "Flickline-windows-x64-setup.exe", "browser_download_url": "https://github.com/example/f.exe", "size": 250 }
            ]
        }"####;

        let release: GhRelease = serde_json::from_str(json).unwrap_or_else(|e| panic!("valid json: {e}"));
        let linux = evaluate_release(release, "0.1.1", "linux").unwrap_or_else(|e| panic!("eval failed: {e}"));
        assert!(linux.update_available);
        assert_eq!(linux.current_version, "0.1.1");
        assert_eq!(linux.latest_version, "0.2.0");
        assert_eq!(linux.tag_name, "v0.2.0");
        assert_eq!(
            linux.assets.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(),
            vec![
                "Flickline-linux-x86_64.AppImage",
                "Flickline-linux-amd64.deb",
                "Flickline-linux-x86_64.rpm",
                "Flickline-linux-x86_64.tar.gz",
            ]
        );

        let release_win: GhRelease = serde_json::from_str(json).unwrap_or_else(|e| panic!("valid json: {e}"));
        let win = evaluate_release(release_win, "0.1.1", "windows").unwrap_or_else(|e| panic!("eval failed: {e}"));
        assert_eq!(
            win.assets.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(),
            vec!["Flickline-windows-x64-setup.exe", "Flickline-windows-x64-portable.zip"]
        );

        let release_same: GhRelease = serde_json::from_str(json).unwrap_or_else(|e| panic!("valid json: {e}"));
        let same = evaluate_release(release_same, "0.2.0", "linux").unwrap_or_else(|e| panic!("eval failed: {e}"));
        assert!(!same.update_available);

        let release_older: GhRelease = serde_json::from_str(json).unwrap_or_else(|e| panic!("valid json: {e}"));
        let older = evaluate_release(release_older, "0.3.0", "linux").unwrap_or_else(|e| panic!("eval failed: {e}"));
        assert!(!older.update_available);
    }

    #[test]
    fn url_validation_rejects_unsafe_schemes() {
        assert!(is_safe_https_url("https://github.com/sohaib572010-cmd/flickline/releases/latest"));
        assert!(!is_safe_https_url("http://github.com/sohaib572010-cmd/flickline"));
        assert!(!is_safe_https_url("file:///etc/passwd"));
        assert!(!is_safe_https_url("javascript:alert(1)"));
        assert!(!is_safe_https_url("https://"));
        assert!(!is_safe_https_url("https://github.com/foo bar"));
    }

    #[test]
    fn check_url_parses_local_http_server_response() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let Ok(listener) = TcpListener::bind("127.0.0.1:0") else {
            panic!("failed to bind test listener");
        };
        let Ok(addr) = listener.local_addr() else {
            panic!("failed to get listener addr");
        };

        let server = std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 2048];
                let _ = stream.read(&mut buf);
                let body = r#"{"tag_name":"v0.2.5","name":"Flickline v0.2.5","body":"Bug fixes","html_url":"https://github.com/sohaib572010-cmd/flickline/releases/tag/v0.2.5","assets":[]}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(resp.as_bytes());
            }
        });

        let url = format!("http://{addr}/releases/latest");
        let info = tauri::async_runtime::block_on(check_url(&url, "0.1.1", "linux"))
            .unwrap_or_else(|e| panic!("check_url failed: {e}"));
        let _ = server.join();

        assert!(info.update_available);
        assert_eq!(info.current_version, "0.1.1");
        assert_eq!(info.latest_version, "0.2.5");
        assert_eq!(info.release_name.as_deref(), Some("Flickline v0.2.5"));
    }

    #[test]
    #[ignore = "requires internet access to GitHub API"]
    fn live_github_release_check_detects_older_version() {
        let info = tauri::async_runtime::block_on(check_url(LATEST_RELEASE_API_URL, "0.1.0", "linux"))
            .unwrap_or_else(|e| panic!("live GitHub check failed: {e}"));
        assert!(info.update_available, "0.1.0 should see v0.1.1+ as an update: {info:?}");
        assert!(!info.assets.is_empty(), "expected Linux release assets: {info:?}");
        let current = tauri::async_runtime::block_on(check_for_updates())
            .unwrap_or_else(|e| panic!("live check_for_updates failed: {e}"));
        assert_eq!(current.current_version, CURRENT_VERSION);
    }
}
