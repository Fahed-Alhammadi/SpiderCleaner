//! The write-ahead journal: its lines, and the states they lead to.
//!
//! One record per line: the JSON of the record, a TAB, the SHA-256 of the JSON bytes as hex, and
//! a line feed. The journal is only ever appended to.
//!
//! **Torn writes.** A crash can leave a last line that is cut off or has a wrong sum. Such a line
//! was never acted on, because every step waits until its record is on the disk. It is ignored.
//! The file cannot be shortened (there is no such file operation), so the cut-off line stays in
//! the file: the next record is written after it and takes the sequence number the torn one
//! would have had. So a bad line is accepted exactly when the numbering goes on without a gap
//! after it. A bad line that swallowed a real record leaves a gap, and that is
//! [`RecoveryError::JournalCorrupt`].

use crate::manifest::{MANIFEST_VERSION, Manifest};
use crate::{EntryState, RecoveryError};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use spidercleaner_core::{ItemId, JobId, SkipReason};
use spidercleaner_fsops::FsError;
use std::collections::BTreeMap;

pub const JOURNAL_VERSION: u32 = 1;
pub(crate) const JOURNAL_FILE: &str = "journal.jsonl";
/// The largest journal that is read. There is no compaction yet.
pub(crate) const JOURNAL_MAX_BYTES: u64 = 256 * 1024 * 1024;

/// Who wrote a record: a job, or the reconciliation at start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Actor {
    Job,
    Reconcile,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Detail {
    /// In the `intended` record: everything the manifest holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manifest: Option<Manifest>,
    /// Why an object was skipped or moved back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<SkipReason>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Record {
    pub v: u32,
    pub seq: u64,
    pub at_ms: u64,
    pub item: ItemId,
    /// `null` for a record of the reconciliation.
    pub job: Option<JobId>,
    pub state: EntryState,
    pub by: Actor,
    pub detail: Detail,
}

/// What the journal says about one item now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    pub state: EntryState,
    pub manifest: Manifest,
    pub reason: Option<SkipReason>,
}

#[derive(Debug, Default)]
pub(crate) struct Loaded {
    pub entries: BTreeMap<ItemId, Entry>,
    pub next_seq: u64,
    /// False when the file ends in the middle of a line.
    pub ends_with_newline: bool,
    /// Lines that were ignored as torn writes.
    pub torn_lines: u64,
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// One whole line for `record`, with its sum and line feed.
pub(crate) fn encode(record: &Record) -> Result<Vec<u8>, RecoveryError> {
    let mut line = serde_json::to_vec(record).map_err(|_| {
        RecoveryError::JournalWrite(FsError::Io {
            op: "encode_record",
            kind: std::io::ErrorKind::InvalidData,
        })
    })?;
    let sum = hex(&Sha256::digest(&line));
    line.push(b'\t');
    line.extend_from_slice(sum.as_bytes());
    line.push(b'\n');
    Ok(line)
}

/// The JSON part of a line whose sum is right.
fn checked(line: &[u8]) -> Option<&[u8]> {
    let tab = line.iter().rposition(|b| *b == b'\t')?;
    let (json, sum) = (&line[..tab], &line[tab + 1..]);
    (hex(&Sha256::digest(json)).as_bytes() == sum).then_some(json)
}

/// The only steps between the states of an entry.
pub(crate) const fn allowed(from: Option<EntryState>, to: EntryState) -> bool {
    use EntryState as S;
    matches!(
        (from, to),
        (None, S::Intended)
            | (Some(S::Intended), S::Moved | S::Skipped | S::NeedsAttention)
            | (
                Some(S::Moved),
                S::Committed | S::RolledBack | S::NeedsAttention
            )
            | (Some(S::Committed), S::RestoreIntended | S::PurgeIntended)
            | (
                Some(S::RestoreIntended),
                S::Restored | S::Committed | S::NeedsAttention
            )
            | (Some(S::PurgeIntended), S::Purged | S::NeedsAttention)
            | (
                Some(S::NeedsAttention),
                S::PurgeIntended | S::RestoreIntended | S::Committed
            )
    )
}

/// Takes one record into the table of entries. `None` when the record does not fit: a step
/// that is not allowed, or a first record without a usable manifest.
pub(crate) fn apply(entries: &mut BTreeMap<ItemId, Entry>, record: &Record) -> Option<()> {
    let from = entries.get(&record.item).map(|e| e.state);
    if !allowed(from, record.state) {
        return None;
    }
    match entries.get_mut(&record.item) {
        Some(entry) => {
            entry.state = record.state;
            entry.reason = record.detail.reason;
        }
        None => {
            let manifest = record.detail.manifest.clone()?;
            if manifest.item != record.item
                || manifest.v != MANIFEST_VERSION
                || manifest.original.is_root()
            {
                return None;
            }
            entries.insert(
                record.item,
                Entry {
                    state: record.state,
                    manifest,
                    reason: None,
                },
            );
        }
    }
    Some(())
}

/// Reads a whole journal. Changes nothing.
pub(crate) fn load(bytes: &[u8]) -> Result<Loaded, RecoveryError> {
    let complete = match bytes.iter().rposition(|b| *b == b'\n') {
        Some(last) => &bytes[..=last],
        None => &bytes[..0],
    };
    let mut loaded = Loaded {
        next_seq: 1,
        ends_with_newline: complete.len() == bytes.len(),
        ..Loaded::default()
    };
    // The first of the bad lines seen since the last good record.
    let mut bad: Option<u64> = None;
    let mut line_no = 0_u64;
    for line in complete.split_inclusive(|b| *b == b'\n') {
        line_no += 1;
        let line = line.strip_suffix(b"\n").unwrap_or(line);
        let Some(json) = checked(line) else {
            bad.get_or_insert(line_no);
            loaded.torn_lines += 1;
            continue;
        };
        // The sum is right, so this line was written whole. Anything wrong with it is damage.
        let corrupt = RecoveryError::JournalCorrupt { line: line_no };
        let record: Record = serde_json::from_slice(json).map_err(|_| corrupt)?;
        if record.v != JOURNAL_VERSION {
            return Err(corrupt);
        }
        if record.seq != loaded.next_seq {
            // A gap. If bad lines came before, one of them was a real record.
            return Err(RecoveryError::JournalCorrupt {
                line: bad.unwrap_or(line_no),
            });
        }
        bad = None;
        apply(&mut loaded.entries, &record).ok_or(corrupt)?;
        loaded.next_seq += 1;
    }
    Ok(loaded)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_steps_between_states() {
        use EntryState as S;
        let all = [
            S::Intended,
            S::Moved,
            S::Committed,
            S::Skipped,
            S::RolledBack,
            S::RestoreIntended,
            S::Restored,
            S::PurgeIntended,
            S::Purged,
            S::NeedsAttention,
        ];
        // Nothing starts with anything but `intended`.
        for to in all {
            assert_eq!(allowed(None, to), to == S::Intended, "{to:?}");
        }
        // Nothing follows an end state, and nothing leads back to `intended`.
        for from in all {
            for to in all {
                if from.is_end() || to == S::Intended {
                    assert!(!allowed(Some(from), to), "{from:?} to {to:?}");
                }
            }
        }
        let count = |from: S| all.iter().filter(|to| allowed(Some(from), **to)).count();
        assert_eq!(count(S::Intended), 3);
        assert_eq!(count(S::Moved), 3);
        assert_eq!(count(S::Committed), 2);
        assert_eq!(count(S::RestoreIntended), 3);
        assert_eq!(count(S::PurgeIntended), 2);
        assert_eq!(count(S::NeedsAttention), 3);
        assert!(!allowed(Some(S::Intended), S::Committed));
        assert!(!allowed(Some(S::Committed), S::Purged));
        assert!(!allowed(Some(S::Committed), S::Restored));
    }

    #[test]
    fn an_empty_journal_starts_at_one() {
        let loaded = load(b"").unwrap();
        assert!(loaded.entries.is_empty());
        assert_eq!(loaded.next_seq, 1);
        assert!(loaded.ends_with_newline);
    }

    #[test]
    fn the_sum_is_over_the_json_bytes() {
        let json = br#"{"a":1}"#;
        let mut line = json.to_vec();
        line.push(b'\t');
        line.extend_from_slice(hex(&Sha256::digest(json)).as_bytes());
        assert_eq!(checked(&line), Some(&json[..]));
        line[2] = b'b';
        assert_eq!(checked(&line), None);
        assert_eq!(checked(b"no tab at all"), None);
        assert_eq!(checked(b""), None);
    }
}
