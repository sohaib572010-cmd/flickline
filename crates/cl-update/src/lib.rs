//! What the app and the privileged install helper agree on (ADR-0022):
//! the release manifest and the signature of a package.
//!
//! The manifest (`latest.json`) is not signed. It only says where to look; what
//! may be installed is decided by the signature of the package itself, which also
//! covers the version ([`verify_package`]).

mod manifest;
mod signature;

pub use manifest::{Download, Manifest, Package, is_https_url};
pub use semver::Version;
pub use signature::{SignatureError, verify_package};

/// Installed path of the helper; `packaging/linux/org.flickline.update.policy` names it too.
pub const HELPER_PATH: &str = "/usr/libexec/flickline-update-helper";

/// Exit codes of the helper. `pkexec` itself uses 126 and 127.
pub mod helper_exit {
    /// Called in a wrong way, or not as root.
    pub const USAGE: i32 = 2;
    /// The package is not signed by us, damaged, or not newer.
    pub const REJECTED: i32 = 3;
    /// The package manager reported an error.
    pub const FAILED: i32 = 4;
}
