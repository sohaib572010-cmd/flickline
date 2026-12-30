//! `latest.json`, written by the release workflow.

use semver::Version;
use serde::Deserialize;
use std::collections::HashMap;

/// The newest release.
///
/// `version`, `platforms.*.url` and `platforms.*.signature` are also what the updater of
/// 0.1.4 to 1.0.0 reads; keep them.
#[derive(Debug, Clone, Deserialize)]
pub struct Manifest {
    pub version: Version,
    /// Release notes (Markdown).
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub pub_date: Option<String>,
    /// Packages the app installs itself, by `{os}-{arch}-{kind}`.
    #[serde(default)]
    pub platforms: HashMap<String, Package>,
    /// Every file of the release, for people who download by hand.
    #[serde(default)]
    pub downloads: Vec<Download>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Package {
    pub url: String,
    pub signature: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Download {
    pub name: String,
    pub url: String,
    #[serde(default)]
    pub size: u64,
}

impl Manifest {
    /// The package for this system and kind of installation (`rpm`, `nsis`, …).
    pub fn package(&self, kind: &str) -> Option<&Package> {
        let key = format!("{}-{}-{kind}", std::env::consts::OS, std::env::consts::ARCH);
        self.platforms.get(&key).filter(|p| is_https_url(&p.url))
    }

    /// Files for `os`, the one for `kind` first.
    pub fn downloads_for(&self, os: &str, kind: &str) -> Vec<Download> {
        let mut found: Vec<(u8, &Download)> = self
            .downloads
            .iter()
            .filter(|d| is_https_url(&d.url))
            .filter_map(|d| {
                let (file_os, file_kind, rank) = classify(&d.name)?;
                (file_os == os).then_some((if file_kind == kind { 0 } else { rank }, d))
            })
            .collect();
        found.sort_by_key(|(rank, _)| *rank);
        found.into_iter().map(|(_, d)| d.clone()).collect()
    }
}

/// System, kind of installation and order of a release file.
fn classify(name: &str) -> Option<(&'static str, &'static str, u8)> {
    let name = name.to_ascii_lowercase();
    [
        (".appimage", ("linux", "appimage", 1)),
        (".deb", ("linux", "deb", 2)),
        (".rpm", ("linux", "rpm", 3)),
        (".tar.gz", ("linux", "manual", 4)),
        (".exe", ("windows", "nsis", 1)),
        (".zip", ("windows", "manual", 2)),
    ]
    .into_iter()
    .find_map(|(ext, class)| name.ends_with(ext).then_some(class))
}

/// True for a well-formed `https://` address, the only kind the app opens or downloads.
pub fn is_https_url(url: &str) -> bool {
    url.strip_prefix("https://")
        .is_some_and(|rest| !rest.is_empty() && !url.chars().any(|c| c.is_whitespace() || c.is_control()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest() -> Manifest {
        let file = |n: &str| format!(r#"{{ "name": "{n}", "url": "https://example.org/{n}", "size": 5 }}"#);
        let files =
            ["a.AppImage", "a.deb", "a.rpm", "a.tar.gz", "a.exe", "a.zip", "SHA256SUMS.txt"].map(file).join(",");
        let json = format!(
            r#"{{ "version": "1.2.0", "notes": "n", "pub_date": "2026-12-31T00:00:00Z",
                "platforms": {{
                    "{os}-{arch}-rpm": {{ "url": "https://example.org/a.rpm", "signature": "s" }},
                    "{os}-{arch}-deb": {{ "url": "http://example.org/a.deb", "signature": "s" }}
                }},
                "downloads": [{files}] }}"#,
            os = std::env::consts::OS,
            arch = std::env::consts::ARCH,
        );
        serde_json::from_str(&json).unwrap_or_else(|e| panic!("{e}"))
    }

    #[test]
    fn finds_the_package_of_this_installation() {
        let m = manifest();
        assert_eq!(m.package("rpm").map(|p| p.url.as_str()), Some("https://example.org/a.rpm"));
        assert_eq!(m.package("deb"), None, "never over plain http");
        assert_eq!(m.package("appimage"), None);
    }

    #[test]
    fn offers_the_matching_file_first() {
        let m = manifest();
        let names = |os, kind| m.downloads_for(os, kind).into_iter().map(|d| d.name).collect::<Vec<_>>();
        assert_eq!(names("linux", "rpm"), ["a.rpm", "a.AppImage", "a.deb", "a.tar.gz"]);
        assert_eq!(names("linux", "manual"), ["a.tar.gz", "a.AppImage", "a.deb", "a.rpm"]);
        assert_eq!(names("windows", "nsis"), ["a.exe", "a.zip"]);
    }

    #[test]
    fn reads_the_manifest_of_older_releases() {
        let m: Manifest =
            serde_json::from_str(r#"{ "version": "1.0.0", "platforms": {} }"#).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(m.version, Version::new(1, 0, 0));
        assert_eq!(m.downloads, Vec::new());
    }

    #[test]
    fn only_https_addresses() {
        assert!(is_https_url("https://github.com/x"));
        for bad in ["http://github.com", "file:///etc/passwd", "javascript:alert(1)", "https://", "https://a b"] {
            assert!(!is_https_url(bad), "{bad}");
        }
    }
}
