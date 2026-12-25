//! A path below an opened root, as a list of plain names.
//!
//! A `RelPath` cannot say "the parent folder", cannot be absolute and cannot hold a separator
//! inside a name. So a path that leaves its root cannot be written down at all. The empty path
//! means the root itself.

use serde::{Deserialize, Serialize};
use std::fmt;

/// Why a text is not a usable path below a root.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PathError {
    #[error("a name in the path is empty")]
    EmptyComponent,
    #[error("a name in the path is \".\" or \"..\"")]
    DotComponent,
    #[error("a name in the path is longer than {max} bytes")]
    ComponentTooLong { max: usize },
    #[error("a name in the path holds a separator, a NUL or a control character")]
    BadCharacter,
    #[error("the path has more than {max} names")]
    TooManyComponents { max: usize },
}

/// A path below a root. Each name is valid UTF-8. A name that is not UTF-8 cannot become a
/// `RelPath`: such an object is reported and never acted on.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize)]
#[serde(try_from = "Vec<String>", into = "Vec<String>")]
pub struct RelPath(Vec<String>);

impl RelPath {
    /// The most names a path may have.
    pub const MAX_COMPONENTS: usize = 64;
    /// The longest single name, in bytes.
    pub const MAX_COMPONENT_BYTES: usize = 255;

    /// The root itself.
    pub fn root() -> Self {
        Self(Vec::new())
    }

    pub fn new<I: IntoIterator<Item = S>, S: Into<String>>(parts: I) -> Result<Self, PathError> {
        let mut out = Vec::new();
        for part in parts {
            let part: String = part.into();
            check_component(&part)?;
            if out.len() == Self::MAX_COMPONENTS {
                return Err(PathError::TooManyComponents {
                    max: Self::MAX_COMPONENTS,
                });
            }
            out.push(part);
        }
        Ok(Self(out))
    }

    /// Reads `a/b/c`. The empty text is the root. A leading, trailing or doubled slash is refused,
    /// so an absolute path is never accepted.
    pub fn parse(slash_separated: &str) -> Result<Self, PathError> {
        if slash_separated.is_empty() {
            return Ok(Self::root());
        }
        Self::new(slash_separated.split('/'))
    }

    pub fn components(&self) -> &[String] {
        &self.0
    }

    pub fn is_root(&self) -> bool {
        self.0.is_empty()
    }

    pub fn join(&self, name: &str) -> Result<Self, PathError> {
        check_component(name)?;
        if self.0.len() >= Self::MAX_COMPONENTS {
            return Err(PathError::TooManyComponents {
                max: Self::MAX_COMPONENTS,
            });
        }
        let mut out = self.0.clone();
        out.push(name.to_owned());
        Ok(Self(out))
    }

    /// The path of the folder that holds this one. The root has none.
    pub fn parent(&self) -> Option<Self> {
        let (_, rest) = self.0.split_last()?;
        Some(Self(rest.to_vec()))
    }

    pub fn file_name(&self) -> Option<&str> {
        self.0.last().map(String::as_str)
    }

    /// Whether this path is `other` or lies below it. Whole names are compared, so `ab` does not
    /// start with `a`.
    pub fn starts_with(&self, other: &RelPath) -> bool {
        self.0.len() >= other.0.len() && self.0[..other.0.len()] == other.0[..]
    }
}

fn check_component(name: &str) -> Result<(), PathError> {
    if name.is_empty() {
        return Err(PathError::EmptyComponent);
    }
    if name == "." || name == ".." {
        return Err(PathError::DotComponent);
    }
    if name.len() > RelPath::MAX_COMPONENT_BYTES {
        return Err(PathError::ComponentTooLong {
            max: RelPath::MAX_COMPONENT_BYTES,
        });
    }
    if name
        .chars()
        .any(|c| c == '/' || c == '\\' || c.is_control())
    {
        return Err(PathError::BadCharacter);
    }
    Ok(())
}

impl fmt::Display for RelPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0.join("/"))
    }
}

impl TryFrom<Vec<String>> for RelPath {
    type Error = PathError;
    fn try_from(parts: Vec<String>) -> Result<Self, Self::Error> {
        Self::new(parts)
    }
}

impl From<RelPath> for Vec<String> {
    fn from(path: RelPath) -> Self {
        path.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_root_is_the_empty_path() {
        let root = RelPath::root();
        assert!(root.is_root());
        assert!(root.components().is_empty());
        assert_eq!(root.parent(), None);
        assert_eq!(root.file_name(), None);
        assert_eq!(RelPath::parse("").unwrap(), root);
        assert_eq!(root.to_string(), "");
    }

    #[test]
    fn a_path_is_built_from_names() {
        let p = RelPath::parse("home/Library/Caches").unwrap();
        assert_eq!(p.components(), ["home", "Library", "Caches"]);
        assert_eq!(p, RelPath::new(["home", "Library", "Caches"]).unwrap());
        assert_eq!(p.file_name(), Some("Caches"));
        assert_eq!(p.parent().unwrap(), RelPath::parse("home/Library").unwrap());
        assert_eq!(
            p.join("com.example.notes").unwrap().to_string(),
            "home/Library/Caches/com.example.notes"
        );
        // Spaces and non-ASCII letters are ordinary.
        assert!(RelPath::new(["Saved Application State", "Büro.savedState"]).is_ok());
    }

    #[test]
    fn names_that_could_leave_the_root_are_refused() {
        for bad in ["..", "a/..", "../a", "a/../b", ".", "a/./b"] {
            assert_eq!(RelPath::parse(bad), Err(PathError::DotComponent), "{bad:?}");
        }
        for bad in ["/", "/etc", "a//b", "a/", "//"] {
            assert_eq!(
                RelPath::parse(bad),
                Err(PathError::EmptyComponent),
                "{bad:?}"
            );
        }
        assert_eq!(RelPath::new([""]), Err(PathError::EmptyComponent));
        assert_eq!(RelPath::new(["a/b"]), Err(PathError::BadCharacter));
        assert_eq!(RelPath::new(["a\\b"]), Err(PathError::BadCharacter));
        assert_eq!(RelPath::new(["C:\\Users"]), Err(PathError::BadCharacter));
        assert_eq!(RelPath::new(["a\0b"]), Err(PathError::BadCharacter));
        assert_eq!(RelPath::new(["a\nb"]), Err(PathError::BadCharacter));
        assert_eq!(RelPath::new(["a\u{7f}b"]), Err(PathError::BadCharacter));
        assert_eq!(RelPath::new(["a\u{85}b"]), Err(PathError::BadCharacter));
        let root = RelPath::root();
        assert_eq!(root.join(".."), Err(PathError::DotComponent));
        assert_eq!(root.join("a/b"), Err(PathError::BadCharacter));
        assert_eq!(root.join(""), Err(PathError::EmptyComponent));
    }

    #[test]
    fn length_limits() {
        assert!(RelPath::new(["a".repeat(255)]).is_ok());
        assert_eq!(
            RelPath::new(["a".repeat(256)]),
            Err(PathError::ComponentTooLong { max: 255 })
        );
        // The limit counts bytes, not letters.
        assert_eq!(
            RelPath::new(["ü".repeat(128)]),
            Err(PathError::ComponentTooLong { max: 255 })
        );
        let full = RelPath::new(vec!["d"; RelPath::MAX_COMPONENTS]).unwrap();
        assert_eq!(full.components().len(), 64);
        let too_many = PathError::TooManyComponents { max: 64 };
        assert_eq!(RelPath::new(vec!["d"; 65]), Err(too_many));
        assert_eq!(full.join("e"), Err(too_many));
    }

    #[test]
    fn starts_with_compares_whole_names() {
        let a = RelPath::parse("a/b").unwrap();
        assert!(a.starts_with(&RelPath::root()));
        assert!(a.starts_with(&RelPath::parse("a").unwrap()));
        assert!(a.starts_with(&a));
        assert!(!a.starts_with(&RelPath::parse("a/b/c").unwrap()));
        assert!(
            !RelPath::parse("ab")
                .unwrap()
                .starts_with(&RelPath::parse("a").unwrap())
        );
        assert!(!a.starts_with(&RelPath::parse("a/B").unwrap()));
    }

    #[test]
    fn json_is_an_array_and_is_checked() {
        let p = RelPath::parse("a/b").unwrap();
        assert_eq!(serde_json::to_string(&p).unwrap(), r#"["a","b"]"#);
        assert_eq!(serde_json::from_str::<RelPath>(r#"["a","b"]"#).unwrap(), p);
        assert_eq!(
            serde_json::from_str::<RelPath>("[]").unwrap(),
            RelPath::root()
        );
        assert!(serde_json::from_str::<RelPath>(r#"["a",".."]"#).is_err());
        assert!(serde_json::from_str::<RelPath>(r#"["/etc"]"#).is_err());
        assert!(serde_json::from_str::<RelPath>(r#""a/b""#).is_err());
    }

    #[test]
    fn the_order_is_by_names_so_a_folder_comes_right_before_its_content() {
        let mut v = [
            RelPath::parse("a/b").unwrap(),
            RelPath::parse("a.b").unwrap(),
            RelPath::parse("a").unwrap(),
            RelPath::parse("a/a").unwrap(),
        ];
        v.sort();
        let texts: Vec<String> = v.iter().map(ToString::to_string).collect();
        assert_eq!(texts, ["a", "a/a", "a/b", "a.b"]);
    }
}
