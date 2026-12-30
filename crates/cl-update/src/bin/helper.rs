//! `flickline-update-helper <signature> < package`: installs a Flickline `.deb` or `.rpm` as root.
//!
//! The app starts it with `pkexec`; the polkit action `org.flickline.update` lets the person at
//! the computer do that without a password. Anyone at the computer can therefore call it, so it
//! trusts nothing it is given:
//!
//! * the package comes through stdin (no path is opened as root) and is kept in a folder only
//!   root can reach, so it cannot be exchanged between the check and the installation;
//! * it must carry a valid signature of the Flickline releases;
//! * it must be newer than the installed version, so an old release cannot come back.

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("Only used on Linux");
    std::process::exit(cl_update::helper_exit::USAGE);
}

#[cfg(target_os = "linux")]
fn main() {
    match linux::run() {
        Ok(version) => println!("{version}"),
        Err(e) => {
            eprintln!("{}", e.message);
            std::process::exit(e.code);
        }
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use cl_update::{Version, helper_exit, verify_package};
    use std::io::Read;
    use std::os::unix::fs::MetadataExt;
    use std::path::Path;
    use std::process::{Command, Stdio};

    /// The helper is part of the package it replaces: its version is the installed one.
    /// Only a build can change that, for the update test of the release workflow.
    const INSTALLED: &str = match option_env!("FLICKLINE_BUILD_INSTALLED_VERSION") {
        Some(v) => v,
        None => env!("CARGO_PKG_VERSION"),
    };

    const MAX_PACKAGE: u64 = 1 << 30;

    pub struct Failure {
        pub code: i32,
        pub message: String,
    }

    fn fail(code: i32, message: impl Into<String>) -> Failure {
        Failure { code, message: message.into() }
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Kind {
        Deb,
        Rpm,
    }

    fn kind_of(package: &[u8]) -> Option<Kind> {
        if package.starts_with(b"!<arch>\ndebian-binary") {
            Some(Kind::Deb)
        } else if package.starts_with(&[0xed, 0xab, 0xee, 0xdb]) {
            Some(Kind::Rpm)
        } else {
            None
        }
    }

    pub fn run() -> Result<Version, Failure> {
        let mut args = std::env::args().skip(1);
        let (Some(signature), None) = (args.next(), args.next()) else {
            return Err(fail(helper_exit::USAGE, "Usage: flickline-update-helper <signature> < package"));
        };
        // The owner of our own process entry is the effective user.
        if std::fs::metadata("/proc/self").map(|m| m.uid()).ok() != Some(0) {
            return Err(fail(helper_exit::USAGE, "Must run as root"));
        }

        let mut package = Vec::new();
        std::io::stdin()
            .lock()
            .take(MAX_PACKAGE + 1)
            .read_to_end(&mut package)
            .map_err(|e| fail(helper_exit::FAILED, format!("Cannot read the package: {e}")))?;
        let (version, kind) = accept(&package, &signature)?;

        let io = |e: std::io::Error| fail(helper_exit::FAILED, format!("Cannot store the package: {e}"));
        let dir = tempfile::Builder::new().prefix("flickline-update-").tempdir_in("/var/tmp").map_err(io)?;
        let path = dir.path().join(if kind == Kind::Deb { "flickline.deb" } else { "flickline.rpm" });
        std::fs::write(&path, &package).map_err(io)?;
        drop(package);
        install(kind, &path).map(|()| version).map_err(|e| fail(helper_exit::FAILED, e))
    }

    fn accept(package: &[u8], signature: &str) -> Result<(Version, Kind), Failure> {
        let refuse = |m: String| fail(helper_exit::REJECTED, m);
        if package.len() as u64 > MAX_PACKAGE {
            return Err(refuse("The package is too large".to_owned()));
        }
        let version = verify_package(package, signature).map_err(|e| refuse(e.to_string()))?;
        let installed = Version::parse(INSTALLED).map_err(|e| refuse(e.to_string()))?;
        if version <= installed {
            return Err(refuse(format!("Version {version} is not newer than {installed}")));
        }
        let kind = kind_of(package).ok_or_else(|| refuse("Not a .deb or .rpm package".to_owned()))?;
        Ok((version, kind))
    }

    /// Tries the package managers in order and returns the first error if none succeeds.
    fn install(kind: Kind, package: &Path) -> Result<(), String> {
        // The package's signature is ours, not one `rpm` knows; since RPM 6 it refuses such
        // packages unless told to check the digests only.
        // `rpm`/`dpkg` do not touch the network. The others are for a release that needs a new
        // dependency.
        let tools: &[(&str, &[&str])] = match kind {
            Kind::Rpm => &[
                ("rpm", &["-U", "--define", "_pkgverify_level digest"]),
                ("dnf", &["install", "-y", "--nogpgcheck", "--setopt=pkg_gpgcheck=0"]),
                ("zypper", &["--non-interactive", "--no-gpg-checks", "install", "--allow-unsigned-rpm"]),
            ],
            // apt first: a failed `dpkg -i` leaves the package unpacked but not set up.
            Kind::Deb => &[
                ("apt-get", &["install", "-y", "-o", "DPkg::Lock::Timeout=120", "-o", "APT::Sandbox::User=root"]),
                ("dpkg", &["-i"]),
            ],
        };
        let mut first = None;
        for (tool, args) in tools {
            match call(tool, args, package) {
                Ok(()) => return Ok(()),
                Err(Some(e)) => {
                    first.get_or_insert(e);
                }
                Err(None) => {}
            }
        }
        Err(first.unwrap_or_else(|| "No package manager found".to_owned()))
    }

    /// `Err(None)`: the tool does not exist here.
    fn call(tool: &str, args: &[&str], package: &Path) -> Result<(), Option<String>> {
        let out = Command::new(tool)
            .args(args)
            .arg(package)
            .env_clear()
            .env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin")
            .env("HOME", "/root")
            .env("LC_ALL", "C.UTF-8")
            .env("DEBIAN_FRONTEND", "noninteractive")
            .current_dir("/")
            .stdin(Stdio::null())
            .output();
        match out {
            Ok(o) if o.status.success() => Ok(()),
            Ok(o) => {
                let text = String::from_utf8_lossy(&o.stderr);
                let text = if text.trim().is_empty() { String::from_utf8_lossy(&o.stdout) } else { text };
                Err(Some(format!("{tool}: {}", text.trim())))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(None),
            Err(e) => Err(Some(format!("{tool}: {e}"))),
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn recognises_packages() {
            assert_eq!(kind_of(b"!<arch>\ndebian-binary   1234"), Some(Kind::Deb));
            assert_eq!(kind_of(&[0xed, 0xab, 0xee, 0xdb, 3, 0]), Some(Kind::Rpm));
            assert_eq!(kind_of(b"\x7fELF"), None);
        }

        #[test]
        fn unsigned_packages_are_refused() {
            let e = accept(b"!<arch>\ndebian-binary", "").err();
            assert_eq!(e.map(|e| e.code), Some(helper_exit::REJECTED));
        }
    }
}
