//! What an object on disk is, and what it was when it was reviewed.

use crate::candidate::SkipReason;
use serde::{Deserialize, Serialize};

/// The identity of an object that a rename on the same volume keeps: device and inode number.
/// On Windows later: the volume serial number and the file index.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileIdentity {
    pub dev: u64,
    pub ino: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ObjectKind {
    File,
    Directory,
    Symlink,
    /// A socket, pipe, device or anything else.
    Other,
}

/// A folder's content in short. `digest` is 64 lowercase hexadecimal digits, the tree digest of
/// `docs/architecture.md` section 5.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TreeSummary {
    pub digest: String,
    pub entries: u64,
    pub bytes: u64,
}

/// What an object was when it was reviewed. A plan records it, and the object is compared with
/// it again right before anything is done.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Fingerprint {
    pub identity: FileIdentity,
    pub kind: ObjectKind,
    /// Compared for files only. Zero for anything else.
    pub size: u64,
    /// Compared for files only. Zero for anything else.
    pub mtime_ns: i64,
    /// Folders only.
    pub tree: Option<TreeSummary>,
}

impl Fingerprint {
    /// Compares what was reviewed (`self`) with what is there now. Any difference is `Stale`:
    /// the object is skipped, never forced.
    ///
    /// A folder without a tree summary on either side never matches: nothing is known about its
    /// content.
    pub fn matches(&self, now: &Fingerprint) -> Result<(), SkipReason> {
        if self.identity != now.identity || self.kind != now.kind {
            return Err(SkipReason::Stale);
        }
        let same = match self.kind {
            ObjectKind::File => self.size == now.size && self.mtime_ns == now.mtime_ns,
            ObjectKind::Directory => match (&self.tree, &now.tree) {
                (Some(then), Some(current)) => then == current,
                _ => false,
            },
            ObjectKind::Symlink | ObjectKind::Other => true,
        };
        if same { Ok(()) } else { Err(SkipReason::Stale) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file() -> Fingerprint {
        Fingerprint {
            identity: FileIdentity { dev: 1, ino: 10 },
            kind: ObjectKind::File,
            size: 5,
            mtime_ns: 1_000,
            tree: None,
        }
    }

    fn folder() -> Fingerprint {
        Fingerprint {
            identity: FileIdentity { dev: 1, ino: 11 },
            kind: ObjectKind::Directory,
            size: 0,
            mtime_ns: 0,
            tree: Some(TreeSummary {
                digest: "a".repeat(64),
                entries: 2,
                bytes: 9,
            }),
        }
    }

    #[test]
    fn an_unchanged_object_matches() {
        assert_eq!(file().matches(&file()), Ok(()));
        assert_eq!(folder().matches(&folder()), Ok(()));
    }

    #[test]
    fn every_change_of_a_file_is_stale() {
        let changes: [fn(&mut Fingerprint); 5] = [
            |f| f.identity.ino += 1,
            |f| f.identity.dev += 1,
            |f| f.kind = ObjectKind::Symlink,
            |f| f.size += 1,
            |f| f.mtime_ns += 1,
        ];
        for change in changes {
            let mut now = file();
            change(&mut now);
            assert_eq!(file().matches(&now), Err(SkipReason::Stale), "{now:?}");
        }
    }

    #[test]
    fn every_change_of_a_folder_is_stale() {
        let changes: [fn(&mut Fingerprint); 6] = [
            |f| f.identity.ino += 1,
            |f| f.kind = ObjectKind::File,
            |f| f.tree = None,
            |f| f.tree.as_mut().unwrap().digest = "b".repeat(64),
            |f| f.tree.as_mut().unwrap().entries += 1,
            |f| f.tree.as_mut().unwrap().bytes += 1,
        ];
        for change in changes {
            let mut now = folder();
            change(&mut now);
            assert_eq!(folder().matches(&now), Err(SkipReason::Stale), "{now:?}");
        }
    }

    #[test]
    fn a_folder_without_a_tree_summary_never_matches() {
        let mut then = folder();
        then.tree = None;
        assert_eq!(then.matches(&folder()), Err(SkipReason::Stale));
        assert_eq!(then.matches(&then.clone()), Err(SkipReason::Stale));
    }

    #[test]
    fn size_and_time_of_a_folder_are_not_compared() {
        let mut now = folder();
        now.size = 4096;
        now.mtime_ns = 77;
        assert_eq!(folder().matches(&now), Ok(()));
    }

    #[test]
    fn names_in_json_are_stable() {
        assert_eq!(
            serde_json::to_string(&file()).unwrap(),
            r#"{"identity":{"dev":1,"ino":10},"kind":"file","size":5,"mtimeNs":1000,"tree":null}"#
        );
        assert_eq!(
            serde_json::to_string(&ObjectKind::Directory).unwrap(),
            "\"directory\""
        );
        // Device and inode numbers use the whole 64 bits.
        let id = FileIdentity {
            dev: u64::MAX,
            ino: u64::MAX,
        };
        let json = serde_json::to_string(&id).unwrap();
        assert_eq!(serde_json::from_str::<FileIdentity>(&json).unwrap(), id);
    }
}
