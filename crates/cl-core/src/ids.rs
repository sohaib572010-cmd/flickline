//! Strongly typed entity ids (UUIDv7 newtypes, serialized as strings).

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;
use uuid::Uuid;

macro_rules! define_id {
    ($($(#[$m:meta])* $name:ident),* $(,)?) => {$(
        $(#[$m])*
        #[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[cfg_attr(feature = "specta", derive(specta::Type))]
        #[serde(transparent)]
        pub struct $name(#[cfg_attr(feature = "specta", specta(type = String))] pub Uuid);

        impl $name {
            /// Generates a new time-ordered id.
            pub fn new() -> Self {
                Self(Uuid::now_v7())
            }

            /// Deterministic id from a 128-bit value (tests, fixtures, vectors).
            pub const fn from_u128(v: u128) -> Self {
                Self(Uuid::from_u128(v))
            }

            pub const fn nil() -> Self {
                Self(Uuid::nil())
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::new()
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}({})", stringify!($name), self.0)
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                fmt::Display::fmt(&self.0, f)
            }
        }

        impl FromStr for $name {
            type Err = uuid::Error;
            fn from_str(s: &str) -> Result<Self, Self::Err> {
                Uuid::parse_str(s).map(Self)
            }
        }
    )*};
}

define_id!(
    /// Project identifier.
    ProjectId,
    /// Imported media asset identifier.
    MediaId,
    /// Timeline track identifier.
    TrackId,
    /// Timeline clip identifier.
    ClipId,
    /// Keyframe identifier.
    KeyframeId,
    /// Timeline marker identifier.
    MarkerId,
    /// Clip group identifier.
    GroupId,
    /// Multi-camera group identifier.
    MulticamId,
    /// A/V link group identifier (separated audio).
    ClipLinkId,
    /// Background job identifier.
    JobId,
    /// User preset identifier.
    PresetId,
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serde_as_string_and_ordered() {
        let a = ClipId::new();
        let b = ClipId::new();
        assert!(a <= b, "v7 ids are time ordered");
        let s = serde_json::to_string(&a).unwrap();
        assert!(s.starts_with('"'));
        let back: ClipId = serde_json::from_str(&s).unwrap();
        assert_eq!(a, back);
        assert_eq!(ClipId::from_str(&a.to_string()).unwrap(), a);
    }
}
