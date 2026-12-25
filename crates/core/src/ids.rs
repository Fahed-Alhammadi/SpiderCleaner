//! Typed IDs, so an application ID can never be passed where a plan ID is expected.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

/// Why a text is not a valid ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum IdError {
    #[error("the ID is empty")]
    Empty,
    #[error("the ID is longer than {max} bytes")]
    TooLong { max: usize },
    #[error("the ID has a control character or starts or ends with white space")]
    BadCharacter,
    #[error("a plan ID is 32 lowercase hexadecimal digits")]
    NotAPlanId,
    #[error("an ID is 32 lowercase hexadecimal digits")]
    NotAHexId,
}

/// The ID of an installed application as its platform names it: a bundle identifier on macOS, a
/// package name on Linux, a product code or registry key name on Windows.
///
/// The text is kept exactly as given. It is only checked for being usable as an ID: not empty,
/// not too long, no control characters and no white space around it. Two IDs that differ only in
/// case are different IDs.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct AppId(String);

impl AppId {
    /// The longest ID accepted, in bytes.
    pub const MAX_LEN: usize = 512;

    pub fn new(value: impl Into<String>) -> Result<Self, IdError> {
        let value = value.into();
        if value.is_empty() {
            return Err(IdError::Empty);
        }
        if value.len() > Self::MAX_LEN {
            return Err(IdError::TooLong { max: Self::MAX_LEN });
        }
        let edge_space =
            value.starts_with(char::is_whitespace) || value.ends_with(char::is_whitespace);
        if edge_space || value.chars().any(char::is_control) {
            return Err(IdError::BadCharacter);
        }
        Ok(Self(value))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for AppId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for AppId {
    type Err = IdError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::new(s)
    }
}

impl TryFrom<String> for AppId {
    type Error = IdError;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl From<AppId> for String {
    fn from(id: AppId) -> Self {
        id.0
    }
}

/// The ID of one reviewed plan: 128 bits, written as 32 lowercase hexadecimal digits.
///
/// This type only carries and checks the value. A new random ID comes from an
/// [`IdSource`](crate::ports::IdSource) that the engine passes in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct PlanId(u128);

impl PlanId {
    pub const fn from_u128(value: u128) -> Self {
        Self(value)
    }

    pub const fn as_u128(self) -> u128 {
        self.0
    }
}

impl fmt::Display for PlanId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:032x}", self.0)
    }
}

impl FromStr for PlanId {
    type Err = IdError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        // Only the one canonical spelling is accepted, so equal IDs are always equal texts.
        let canonical = s.len() == 32 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        if !canonical {
            return Err(IdError::NotAPlanId);
        }
        u128::from_str_radix(s, 16)
            .map(Self)
            .map_err(|_| IdError::NotAPlanId)
    }
}

impl TryFrom<String> for PlanId {
    type Error = IdError;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        value.parse()
    }
}

impl From<PlanId> for String {
    fn from(id: PlanId) -> Self {
        id.to_string()
    }
}

/// The other 128-bit IDs. Each is its own type, written like a plan ID.
macro_rules! hex_id {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(try_from = "String", into = "String")]
        pub struct $name(u128);

        impl $name {
            pub const fn from_u128(value: u128) -> Self {
                Self(value)
            }

            pub const fn as_u128(self) -> u128 {
                self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{:032x}", self.0)
            }
        }

        impl FromStr for $name {
            type Err = IdError;
            fn from_str(s: &str) -> Result<Self, Self::Err> {
                parse_hex_128(s).map(Self).ok_or(IdError::NotAHexId)
            }
        }

        impl TryFrom<String> for $name {
            type Error = IdError;
            fn try_from(value: String) -> Result<Self, Self::Error> {
                value.parse()
            }
        }

        impl From<$name> for String {
            fn from(id: $name) -> Self {
                id.to_string()
            }
        }
    };
}

/// Only the one canonical spelling is accepted, so equal IDs are always equal texts.
fn parse_hex_128(s: &str) -> Option<u128> {
    let canonical = s.len() == 32 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    if !canonical {
        return None;
    }
    u128::from_str_radix(s, 16).ok()
}

hex_id!(
    /// One object in the recovery folder.
    ItemId
);
hex_id!(
    /// One run of a plan.
    JobId
);
hex_id!(
    /// One entry of a leftover scan.
    CandidateId
);
hex_id!(
    /// One leftover scan.
    ScanId
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_id_keeps_its_text() {
        let id = AppId::new("com.example.Notes").unwrap();
        assert_eq!(id.as_str(), "com.example.Notes");
        assert_eq!(id.to_string(), "com.example.Notes");
        assert_eq!("com.example.Notes".parse::<AppId>().unwrap(), id);
        // Windows product codes and names with inner spaces are valid IDs.
        assert!(AppId::new("{1B2C3D4E-0000-4000-8000-123456789ABC}").is_ok());
        assert!(AppId::new("Example Notes 2").is_ok());
    }

    #[test]
    fn an_app_id_is_case_sensitive() {
        assert_ne!(
            AppId::new("com.example.notes"),
            AppId::new("com.example.Notes")
        );
    }

    #[test]
    fn a_bad_app_id_is_refused() {
        assert_eq!(AppId::new(""), Err(IdError::Empty));
        assert_eq!(AppId::new(" padded"), Err(IdError::BadCharacter));
        assert_eq!(AppId::new("padded\n"), Err(IdError::BadCharacter));
        assert_eq!(AppId::new("nul\0inside"), Err(IdError::BadCharacter));
        assert_eq!(AppId::new("tab\tinside"), Err(IdError::BadCharacter));
        assert!(AppId::new("a".repeat(AppId::MAX_LEN)).is_ok());
        assert_eq!(
            AppId::new("a".repeat(AppId::MAX_LEN + 1)),
            Err(IdError::TooLong {
                max: AppId::MAX_LEN
            })
        );
    }

    #[test]
    fn an_app_id_is_checked_when_read_from_json() {
        let id: AppId = serde_json::from_str("\"org.example.app\"").unwrap();
        assert_eq!(serde_json::to_string(&id).unwrap(), "\"org.example.app\"");
        assert!(serde_json::from_str::<AppId>("\"\"").is_err());
        assert!(serde_json::from_str::<AppId>("\"line\\nbreak\"").is_err());
    }

    #[test]
    fn a_plan_id_is_32_lowercase_hex_digits() {
        let id = PlanId::from_u128(0x0123_4567_89ab_cdef_0123_4567_89ab_cdef);
        let text = "0123456789abcdef0123456789abcdef";
        assert_eq!(id.to_string(), text);
        assert_eq!(text.parse::<PlanId>().unwrap(), id);
        assert_eq!(PlanId::from_u128(0).to_string(), "0".repeat(32));
        assert_eq!(
            "f".repeat(32).parse::<PlanId>().unwrap().as_u128(),
            u128::MAX
        );
    }

    #[test]
    fn a_bad_plan_id_is_refused() {
        for bad in [
            "",
            "0123",
            "0123456789ABCDEF0123456789ABCDEF",
            "0123456789abcdef0123456789abcdeg",
            "+123456789abcdef0123456789abcdef",
            "0123456789abcdef0123456789abcdef0",
            " 123456789abcdef0123456789abcdef",
        ] {
            assert_eq!(bad.parse::<PlanId>(), Err(IdError::NotAPlanId), "{bad:?}");
        }
    }

    #[test]
    fn a_plan_id_is_text_in_json() {
        let id = PlanId::from_u128(255);
        let json = serde_json::to_string(&id).unwrap();
        assert_eq!(json, format!("\"{}ff\"", "0".repeat(30)));
        assert_eq!(serde_json::from_str::<PlanId>(&json).unwrap(), id);
        assert!(serde_json::from_str::<PlanId>("\"ff\"").is_err());
        assert!(serde_json::from_str::<PlanId>("255").is_err());
    }

    #[test]
    fn the_other_ids_are_written_like_a_plan_id() {
        let text = "0123456789abcdef0123456789abcdef";
        let n = 0x0123_4567_89ab_cdef_0123_4567_89ab_cdef;
        assert_eq!(ItemId::from_u128(n).to_string(), text);
        assert_eq!(JobId::from_u128(n).to_string(), text);
        assert_eq!(CandidateId::from_u128(n).to_string(), text);
        assert_eq!(ScanId::from_u128(n).to_string(), text);
        assert_eq!(text.parse::<ItemId>().unwrap().as_u128(), n);
        assert_eq!(text.parse::<JobId>().unwrap().as_u128(), n);
        assert_eq!(text.parse::<CandidateId>().unwrap().as_u128(), n);
        assert_eq!(text.parse::<ScanId>().unwrap().as_u128(), n);
        for bad in [
            "",
            "ff",
            "0123456789ABCDEF0123456789ABCDEF",
            "0123456789abcdef0123456789abcdeg",
        ] {
            assert_eq!(bad.parse::<ItemId>(), Err(IdError::NotAHexId), "{bad:?}");
            assert_eq!(bad.parse::<JobId>(), Err(IdError::NotAHexId), "{bad:?}");
        }
        let json = serde_json::to_string(&ItemId::from_u128(255)).unwrap();
        assert_eq!(json, format!("\"{}ff\"", "0".repeat(30)));
        assert_eq!(
            serde_json::from_str::<ItemId>(&json).unwrap(),
            ItemId::from_u128(255)
        );
        assert!(serde_json::from_str::<ScanId>("255").is_err());
        // The order is the order of the numbers, and of the texts.
        assert!(ItemId::from_u128(9) < ItemId::from_u128(10));
        assert!(ItemId::from_u128(9).to_string() < ItemId::from_u128(10).to_string());
    }
}
