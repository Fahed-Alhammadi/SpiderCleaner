//! The tree digest: one number for everything below a folder.
//!
//! SHA-256 over `spidercleaner-tree-v1\n` and then one record per entry below the top folder,
//! sorted by the bytes of the relative path:
//! `<kind letter> <size> <mtime_ns> <ino> <path length>:<path bytes>\n`.
//! Kind letters are `f`, `d`, `l` and `o`. Size and time are 0 for anything but a file. Links
//! are recorded, never followed. The name of the top folder is not part of it, so a rename of
//! the top folder on the same volume keeps the digest.

// A system without file operations has no walk, so nothing there builds a record.
#![cfg_attr(not(any(unix, windows)), allow(dead_code))]

use sha2::{Digest, Sha256};
use spidercleaner_core::ObjectKind;

const PREFIX: &[u8] = b"spidercleaner-tree-v1\n";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TreeRecord {
    /// The path below the top folder, names joined with `/`, as raw bytes.
    pub path: Vec<u8>,
    pub kind: ObjectKind,
    pub size: u64,
    pub mtime_ns: i64,
    pub ino: u64,
}

/// Sorts the records and returns the digest as 64 lowercase hexadecimal digits.
pub(crate) fn digest(records: &mut [TreeRecord]) -> String {
    records.sort_unstable_by(|a, b| a.path.cmp(&b.path));
    let mut hasher = Sha256::new();
    hasher.update(PREFIX);
    for r in records.iter() {
        let letter = match r.kind {
            ObjectKind::File => 'f',
            ObjectKind::Directory => 'd',
            ObjectKind::Symlink => 'l',
            ObjectKind::Other => 'o',
        };
        let head = format!(
            "{letter} {} {} {} {}:",
            r.size,
            r.mtime_ns,
            r.ino,
            r.path.len()
        );
        hasher.update(head.as_bytes());
        hasher.update(&r.path);
        hasher.update(b"\n");
    }
    hex(&hasher.finalize())
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push(char::from(DIGITS[usize::from(b >> 4)]));
        out.push(char::from(DIGITS[usize::from(b & 0x0f)]));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(path: &str, kind: ObjectKind, size: u64, mtime_ns: i64, ino: u64) -> TreeRecord {
        TreeRecord {
            path: path.as_bytes().to_vec(),
            kind,
            size,
            mtime_ns,
            ino,
        }
    }

    fn sample() -> Vec<TreeRecord> {
        vec![
            record("sub/b.txt", ObjectKind::File, 5, -7, 12),
            record("a.txt", ObjectKind::File, 3, 1_700_000_000_000_000_001, 10),
            record("sub", ObjectKind::Directory, 0, 0, 11),
            record("link", ObjectKind::Symlink, 0, 0, 13),
            record("sock", ObjectKind::Other, 0, 0, 14),
        ]
    }

    /// Computed outside Rust:
    /// `printf 'spidercleaner-tree-v1\n' | shasum -a 256`
    const EMPTY: &str = "ee0fa0c6fc95bd619b4e98bb286c0e02f9a8a85baf99559db9c1b2099f28f092";
    /// Computed outside Rust over the prefix and these five lines:
    /// `f 3 1700000000000000001 10 5:a.txt`, `l 0 0 13 4:link`, `o 0 0 14 4:sock`,
    /// `d 0 0 11 3:sub`, `f 5 -7 12 9:sub/b.txt`, each ended by a line feed.
    const SAMPLE: &str = "f6bf23911fb6bbfb318c17c22a534334e56eb6db6ebba7ea7c56ff5d4153283e";

    #[test]
    fn golden_digests() {
        assert_eq!(digest(&mut []), EMPTY);
        assert_eq!(digest(&mut sample()), SAMPLE);
    }

    #[test]
    fn the_order_of_the_records_does_not_matter() {
        let mut reversed = sample();
        reversed.reverse();
        assert_eq!(digest(&mut reversed), SAMPLE);
    }

    #[test]
    fn every_field_counts() {
        let changes: [fn(&mut TreeRecord); 5] = [
            |r| r.size += 1,
            |r| r.mtime_ns += 1,
            |r| r.ino += 1,
            |r| r.kind = ObjectKind::Symlink,
            |r| r.path.push(b'x'),
        ];
        for change in changes {
            let mut records = sample();
            change(&mut records[0]);
            assert_ne!(digest(&mut records), SAMPLE);
        }
        let mut fewer = sample();
        fewer.pop();
        assert_ne!(digest(&mut fewer), SAMPLE);
    }

    #[test]
    fn a_name_with_a_line_feed_cannot_imitate_two_records() {
        // The length in front of the path keeps one odd name apart from two plain entries.
        let mut one = vec![record("a\nf 0 0 2 1:b", ObjectKind::File, 0, 0, 1)];
        let mut two = vec![
            record("a", ObjectKind::File, 0, 0, 1),
            record("b", ObjectKind::File, 0, 0, 2),
        ];
        assert_ne!(digest(&mut one), digest(&mut two));
    }

    #[test]
    fn names_that_are_not_utf8_are_hashed_as_their_bytes() {
        let mut a = vec![TreeRecord {
            path: vec![0xff, 0xfe],
            kind: ObjectKind::File,
            size: 0,
            mtime_ns: 0,
            ino: 1,
        }];
        let mut b = vec![TreeRecord {
            path: vec![0xff, 0xfd],
            kind: ObjectKind::File,
            size: 0,
            mtime_ns: 0,
            ino: 1,
        }];
        assert_ne!(digest(&mut a), digest(&mut b));
    }
}
