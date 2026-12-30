//! Minisign signatures made by the Tauri bundler in the release workflow.

use base64::Engine;
use minisign_verify::{PublicKey, Signature};
use semver::Version;

/// The public key of the releases, as in `src-tauri/tauri.conf.json` (which the bundler needs
/// to sign). Only a build can replace it, for tests of the whole update; never the environment.
const PUBLIC_KEY: &str = match option_env!("FLICKLINE_BUILD_UPDATE_KEY") {
    Some(key) => key,
    None => {
        "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDMxQzJGMUNFNTJDMkNCMzQKUldRMHk4SlN6dkhDTWVKZHZuME5zMWRYV0pEbjdodlRCQUZKcXJUUUxub25qTkFtQ09vT3JSQ0cK"
    }
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SignatureError {
    #[error("The signature of the update cannot be read")]
    Unreadable,
    #[error("The update is damaged or was not made by Flickline")]
    Mismatch,
    #[error("The signature of the update does not name a version")]
    NoVersion,
}

fn decode(text: &str) -> Option<String> {
    let bytes = base64::engine::general_purpose::STANDARD.decode(text.trim()).ok()?;
    String::from_utf8(bytes).ok()
}

/// Checks `package` against its signature and returns the version it was signed for.
pub fn verify_package(package: &[u8], signature: &str) -> Result<Version, SignatureError> {
    verify_with(PUBLIC_KEY, package, signature)
}

fn verify_with(key: &str, package: &[u8], signature: &str) -> Result<Version, SignatureError> {
    let key = decode(key).and_then(|k| PublicKey::decode(&k).ok()).ok_or(SignatureError::Unreadable)?;
    let signature = decode(signature).and_then(|s| Signature::decode(&s).ok()).ok_or(SignatureError::Unreadable)?;
    key.verify(package, &signature, false).map_err(|_| SignatureError::Mismatch)?;
    // Trustworthy only now: `verify` also checked the signature of the comment.
    signed_version(signature.trusted_comment()).ok_or(SignatureError::NoVersion)
}

/// The comment is a tab-separated list with the fields `timestamp`, `file` and `version`.
fn signed_version(comment: &str) -> Option<Version> {
    comment.split('\t').find_map(|field| field.strip_prefix("version:")).and_then(|v| Version::parse(v.trim()).ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    // A throwaway key; its secret half was never kept.
    const KEY: &str = include_str!("../tests/data/test.key.pub");
    const SIGNATURE: &str = include_str!("../tests/data/package.bin.sig");
    const PACKAGE: &[u8] = include_bytes!("../tests/data/package.bin");

    #[test]
    fn a_signed_package_gives_its_version() {
        assert_eq!(verify_with(KEY, PACKAGE, SIGNATURE), Ok(Version::new(9, 8, 7)));
    }

    #[test]
    fn a_changed_package_is_refused() {
        let mut bytes = PACKAGE.to_vec();
        bytes[0] ^= 1;
        assert_eq!(verify_with(KEY, &bytes, SIGNATURE), Err(SignatureError::Mismatch));
        assert_eq!(verify_with(KEY, &[], SIGNATURE), Err(SignatureError::Mismatch));
    }

    #[test]
    fn a_package_of_another_key_is_refused() {
        assert_eq!(verify_package(PACKAGE, SIGNATURE), Err(SignatureError::Mismatch));
    }

    #[test]
    fn a_changed_version_is_refused() {
        let text = decode(SIGNATURE).unwrap_or_default().replace("version:9.8.7", "version:9.9.9");
        let forged = base64::engine::general_purpose::STANDARD.encode(text);
        assert_eq!(verify_with(KEY, PACKAGE, &forged), Err(SignatureError::Mismatch));
    }

    #[test]
    fn garbage_is_not_a_signature() {
        for s in ["", "not base64!", "aGVsbG8="] {
            assert_eq!(verify_with(KEY, PACKAGE, s), Err(SignatureError::Unreadable));
        }
    }

    #[test]
    fn the_bundler_signs_with_the_same_key() {
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../../../src-tauri/tauri.conf.json")).unwrap_or_default();
        if option_env!("FLICKLINE_BUILD_UPDATE_KEY").is_none() {
            assert_eq!(conf["plugins"]["updater"]["pubkey"], PUBLIC_KEY);
        }
    }
}
