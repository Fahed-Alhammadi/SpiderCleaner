//! The recovery folder itself: quarantine, restore, purge and reconciliation.

use crate::failpoints::{FailPoint, Failpoints};
use crate::journal::{self, Actor, Detail, Entry, JOURNAL_FILE, JOURNAL_MAX_BYTES, Record};
use crate::manifest::{MANIFEST_FILE, MANIFEST_MAX_BYTES, MANIFEST_VERSION, Manifest};
use crate::{
    EntryState, ItemOutcome, JournalSetAside, ManifestIndex, QuarantineRequest, ReconcileReport,
    RecoveryError, RecoveryItem,
};
use spidercleaner_core::{
    Clock, FileIdentity, Fingerprint, ItemId, JobId, MutationPermit, ObjectKind, PathError,
    PermitScope, PurgeContent, RelPath, SkipReason,
};
use spidercleaner_fsops::{FsError, FsRoot, PrivateDir, RootMode, TreeLimits};
use std::collections::BTreeMap;
use std::sync::Arc;

/// The file that marks a folder as a recovery folder. Its first line is [`RECOVERY_MARKER_LINE`].
pub const RECOVERY_MARKER: &str = ".spidercleaner-recovery";
pub const RECOVERY_MARKER_LINE: &str = "spidercleaner-recovery v1";

/// A file of ours in the recovery folder that only takes up room, so that there is room to
/// give back. See [`Recovery::keep_reserve`].
pub const RESERVE_FILE: &str = "reserve";
/// How much room the reserve keeps.
pub const RESERVE_BYTES: u64 = 1024 * 1024;

const ITEMS_DIR: &str = "items";
const OBJECT_NAME: &str = "object";

/// One opened recovery folder. Open one per process, under the engine's lock.
pub struct Recovery {
    root: Arc<FsRoot>,
    dir: RelPath,
    items_dir: RelPath,
    journal: RelPath,
    private: PrivateDir,
    clock: Arc<dyn Clock>,
    fail: Arc<dyn Failpoints>,
    limits: TreeLimits,
    entries: BTreeMap<ItemId, Entry>,
    next_seq: u64,
    /// Set when the journal could not be written or a failpoint stopped an operation. What is
    /// in memory may then differ from the disk, so nothing more is done with this value.
    broken: Option<RecoveryError>,
}

impl std::fmt::Debug for Recovery {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Recovery")
            .field("dir", &self.dir)
            .field("entries", &self.entries.len())
            .field("next_seq", &self.next_seq)
            .field("broken", &self.broken)
            .finish_non_exhaustive()
    }
}

/// Where the recovery folder is now: the volume it lies on and the root it is below, both as
/// the system numbers them in this session.
///
/// A manifest records identities as a volume number and a file number. The file number belongs
/// to the object and stays. The volume number is only the name the system gave the volume
/// while it was mounted: after a restart the same volume can have another one (device-mapper,
/// btrfs, ZFS, a disk found in another order). So a recorded volume number is never compared
/// with a number of today. It is read as what it stood for when it was written: **the volume
/// the recovery folder itself lies on**. A quarantine moves only an object of that volume, so
/// this is what the number meant, and [`Here::read`] writes today's number for it.
///
/// After that every comparison is the full one again, volume and file number, against what
/// the disk says now. An object on any other volume has another volume number than the
/// recovery folder today and is refused as before, whatever its file number is. The recovery
/// folder is held open for as long as this value lives, so its volume cannot go away or get
/// another number in between.
#[derive(Debug, Clone, Copy)]
struct Here {
    /// The volume of the recovery folder.
    volume: u64,
    root: FileIdentity,
}

impl Here {
    fn of(root: &FsRoot, dir: &RelPath) -> Result<Here, RecoveryError> {
        let stat = root.stat(dir)?;
        Ok(Here {
            volume: stat.identity.dev,
            root: root.identity(),
        })
    }

    /// The manifest with its identities in the numbers of this session.
    ///
    /// The object: its file number, on the volume of the recovery folder.
    ///
    /// The root: the recorded root lay on the volume of the object or it did not. If it did,
    /// it is read like the object. If it did not, it has no volume of ours to stand on, and it
    /// is taken for today's root only when the file number is the same and today's root lies
    /// outside the volume of the recovery folder too. In every other case the record stays as
    /// it is and matches nothing, so the item is refused.
    fn read(&self, mut manifest: Manifest) -> Manifest {
        let object_volume = manifest.fingerprint.identity.dev;
        if manifest.root.dev == object_volume {
            manifest.root.dev = self.volume;
        } else if manifest.root.ino == self.root.ino && self.root.dev != self.volume {
            manifest.root.dev = self.root.dev;
        }
        manifest.fingerprint.identity.dev = self.volume;
        manifest
    }

    fn read_all(&self, entries: BTreeMap<ItemId, Entry>) -> BTreeMap<ItemId, Entry> {
        entries
            .into_iter()
            .map(|(item, entry)| {
                let entry = Entry {
                    manifest: self.read(entry.manifest),
                    ..entry
                };
                (item, entry)
            })
            .collect()
    }
}

/// Where an object is, seen from one path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    /// Nothing is there.
    Empty,
    /// The object with the identity in the journal.
    Ours,
    /// Something else.
    Other,
    /// The path cannot be walked: a link or a file is in the way.
    Unreachable,
}

/// What an object is now.
struct Seen {
    fingerprint: Fingerprint,
    /// A file with more than one hard link, or a folder that holds one.
    hard_linked: bool,
}

struct ItemPaths {
    /// `items/<id>` below the root.
    dir: RelPath,
    object: RelPath,
    manifest: RelPath,
    /// `items/<id>` below the recovery folder, for the `PrivateDir`.
    below: RelPath,
    below_object: RelPath,
    below_manifest: RelPath,
}

fn paths_in(items_dir: &RelPath, item: ItemId) -> Result<ItemPaths, RecoveryError> {
    let id = item.to_string();
    let dir = items_dir.join(&id).map_err(bad_path)?;
    let below = RelPath::new([ITEMS_DIR, id.as_str()]).map_err(bad_path)?;
    Ok(ItemPaths {
        object: dir.join(OBJECT_NAME).map_err(bad_path)?,
        manifest: dir.join(MANIFEST_FILE).map_err(bad_path)?,
        below_object: below.join(OBJECT_NAME).map_err(bad_path)?,
        below_manifest: below.join(MANIFEST_FILE).map_err(bad_path)?,
        dir,
        below,
    })
}

fn locate_in(root: &FsRoot, rel: &RelPath, identity: FileIdentity) -> Result<Place, RecoveryError> {
    match root.stat(rel) {
        Ok(stat) if stat.identity == identity => Ok(Place::Ours),
        Ok(_) => Ok(Place::Other),
        Err(FsError::NotFound) => Ok(Place::Empty),
        Err(FsError::SymlinkInPath | FsError::NotADirectory) => Ok(Place::Unreachable),
        Err(e) => Err(e.into()),
    }
}

/// What the object is now. A folder is read to the bottom, without following anything.
fn observe_in(root: &FsRoot, rel: &RelPath, limits: TreeLimits) -> Result<Seen, FsError> {
    let stat = root.stat(rel)?;
    if stat.kind != ObjectKind::Directory {
        return Ok(Seen {
            fingerprint: Fingerprint {
                identity: stat.identity,
                kind: stat.kind,
                size: stat.size,
                mtime_ns: stat.mtime_ns,
                tree: None,
            },
            hard_linked: stat.kind == ObjectKind::File && stat.nlink > 1,
        });
    }
    let snapshot = root.snapshot_tree(rel, limits)?;
    // The folder that was read must be the one that was looked at.
    let again = root.stat(rel)?;
    if again.identity != stat.identity || again.kind != ObjectKind::Directory {
        return Err(FsError::IdentityChanged);
    }
    Ok(Seen {
        fingerprint: Fingerprint {
            identity: stat.identity,
            kind: ObjectKind::Directory,
            size: 0,
            mtime_ns: 0,
            tree: Some(snapshot.summary),
        },
        hard_linked: snapshot.hard_linked_files > 0,
    })
}

/// The manifest in the item folder `name`, if the folder is one and the manifest is for it.
fn usable_manifest_in(
    root: &FsRoot,
    items_dir: &RelPath,
    name: &str,
    kind: ObjectKind,
) -> Option<(ItemId, Manifest)> {
    let id = name.parse::<ItemId>().ok()?;
    if kind != ObjectKind::Directory {
        return None;
    }
    let paths = paths_in(items_dir, id).ok()?;
    let bytes = root.read_file(&paths.manifest, MANIFEST_MAX_BYTES).ok()?;
    let manifest = Manifest::from_bytes(&bytes)?;
    let here = Here::of(root, &items_dir.parent()?).ok()?;
    (manifest.item == id).then_some((id, here.read(manifest)))
}

/// The folder `dir` must be a recovery folder. Gives the paths of `items/` and of the journal.
fn recovery_paths(root: &FsRoot, dir: &RelPath) -> Result<(RelPath, RelPath), RecoveryError> {
    let marker = dir.join(RECOVERY_MARKER).map_err(bad_path)?;
    if dir.is_root() || !marker_says_recovery(root, &marker)? {
        return Err(RecoveryError::NotRecoveryDir);
    }
    Ok((
        dir.join(ITEMS_DIR).map_err(bad_path)?,
        dir.join(JOURNAL_FILE).map_err(bad_path)?,
    ))
}

fn bad_path(_: PathError) -> RecoveryError {
    RecoveryError::Fs(FsError::Io {
        op: "path",
        kind: std::io::ErrorKind::InvalidInput,
    })
}

fn check_scope(root: &FsRoot, permit: &MutationPermit) -> Result<(), RecoveryError> {
    match (root.mode(), permit.scope()) {
        (RootMode::Sandbox, PermitScope::Sandbox) | (RootMode::Real, PermitScope::RealRoots) => {
            Ok(())
        }
        (RootMode::Sandbox, PermitScope::RealRoots) | (RootMode::Real, PermitScope::Sandbox) => {
            Err(RecoveryError::Fs(FsError::PermitMismatch))
        }
    }
}

/// The reason to skip one object after this error. `None` for an error that is not about the
/// object: the job must stop.
fn skip_reason(e: FsError, not_found: SkipReason) -> Option<SkipReason> {
    match e {
        FsError::NotFound => Some(not_found),
        FsError::AlreadyExists => Some(SkipReason::DestinationExists),
        FsError::SymlinkInPath => Some(SkipReason::SymlinkInPath),
        FsError::NotADirectory | FsError::IdentityChanged => Some(SkipReason::Stale),
        FsError::CrossVolume => Some(SkipReason::CrossVolume),
        FsError::TooLarge => Some(SkipReason::TooLarge),
        FsError::PermissionDenied => Some(SkipReason::PermissionDenied),
        FsError::Unsupported | FsError::UnsupportedName => Some(SkipReason::Unsupported),
        FsError::InUse => Some(SkipReason::InUse),
        FsError::NotASandbox
        | FsError::PermitMismatch
        | FsError::NotEmpty
        | FsError::NotLocal
        | FsError::Io { .. } => None,
    }
}

fn skip_or_stop(e: FsError, not_found: SkipReason) -> Result<SkipReason, RecoveryError> {
    skip_reason(e, not_found).ok_or(RecoveryError::Fs(e))
}

fn item_of(item: ItemId, entry: &Entry) -> RecoveryItem {
    RecoveryItem {
        item,
        state: entry.state,
        app: entry.manifest.app.clone(),
        category: entry.manifest.category,
        original: entry.manifest.original.clone(),
        fingerprint: entry.manifest.fingerprint.clone(),
        quarantined_at_ms: entry.manifest.quarantined_at_ms,
        plan: entry.manifest.plan,
    }
}

fn marker_says_recovery(root: &FsRoot, marker: &RelPath) -> Result<bool, RecoveryError> {
    let bytes = match root.read_file(marker, 256) {
        Ok(bytes) => bytes,
        Err(FsError::NotFound | FsError::TooLarge | FsError::SymlinkInPath) => return Ok(false),
        Err(e) => return Err(e.into()),
    };
    let text = String::from_utf8_lossy(&bytes);
    Ok(text.lines().next() == Some(RECOVERY_MARKER_LINE))
}

/// A crash while the marker of a new recovery folder was written leaves a marker that is empty
/// or cut off, and nothing else in the folder. Such a folder is ours and holds nothing yet, so
/// the marker gets the rest of its line. Anything else is left exactly as it is: another file
/// in the folder, a marker that is not a regular file, or one that does not begin as ours does.
fn finish_torn_marker(
    root: &FsRoot,
    permit: &MutationPermit,
    dir: &RelPath,
    marker: &RelPath,
) -> Result<(), RecoveryError> {
    let entries = match root.list_dir(dir) {
        Ok(entries) => entries,
        Err(_) => return Ok(()),
    };
    let [(name, stat)] = entries.as_slice() else {
        return Ok(());
    };
    if name != RECOVERY_MARKER || stat.kind != ObjectKind::File {
        return Ok(());
    }
    let whole = format!("{RECOVERY_MARKER_LINE}\n").into_bytes();
    let Ok(written) = root.read_file(marker, whole.len() as u64) else {
        return Ok(());
    };
    if written.len() < whole.len() && whole.starts_with(&written) {
        root.append_durable(permit, marker, &whole[written.len()..])?;
    }
    Ok(())
}

fn read_journal(root: &FsRoot, journal: &RelPath) -> Result<Vec<u8>, RecoveryError> {
    match root.read_file(journal, JOURNAL_MAX_BYTES) {
        Ok(bytes) => Ok(bytes),
        Err(FsError::NotFound) => Ok(Vec::new()),
        Err(e) => Err(e.into()),
    }
}

/// The items of a recovery folder, read from its journal. Needs no permit and changes nothing,
/// so it can be used while another process holds the lock. A journal that was never reconciled
/// may show items in a state between two steps.
pub fn read_items(root: &FsRoot, dir: &RelPath) -> Result<Vec<RecoveryItem>, RecoveryError> {
    let (_, journal) = recovery_paths(root, dir)?;
    let loaded = journal::load(&read_journal(root, &journal)?)?;
    Ok(live_items(&Here::of(root, dir)?.read_all(loaded.entries)))
}

/// The list of items from the manifests alone, without the journal: for when the journal is
/// lost or damaged. Needs no permit and changes nothing.
pub fn read_manifest_index(root: &FsRoot, dir: &RelPath) -> Result<ManifestIndex, RecoveryError> {
    let (items_dir, _) = recovery_paths(root, dir)?;
    let mut index = ManifestIndex::default();
    for (name, stat) in root.list_dir(&items_dir)? {
        let Some((id, manifest)) = usable_manifest_in(root, &items_dir, &name, stat.kind) else {
            index.unreadable.push(name);
            continue;
        };
        let paths = paths_in(&items_dir, id)?;
        let state = match locate_in(root, &paths.object, manifest.fingerprint.identity)? {
            Place::Empty => continue,
            Place::Ours => EntryState::Committed,
            Place::Other | Place::Unreachable => EntryState::NeedsAttention,
        };
        let entry = Entry {
            state,
            manifest,
            reason: None,
        };
        index.items.push(item_of(id, &entry));
    }
    Ok(index)
}

/// What lies under the object's name in the folder of `item` now. `None` when nothing does.
/// Needs no permit and changes nothing. A plan to purge changed content records the answer.
pub fn object_now(
    root: &FsRoot,
    dir: &RelPath,
    item: ItemId,
    limits: TreeLimits,
) -> Result<Option<Fingerprint>, RecoveryError> {
    let (items_dir, _) = recovery_paths(root, dir)?;
    let paths = paths_in(&items_dir, item)?;
    match observe_in(root, &paths.object, limits) {
        Ok(seen) => Ok(Some(seen.fingerprint)),
        Err(FsError::NotFound) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// Sets a damaged journal aside so that a new one can be started. The lock must be held.
///
/// The damaged file is renamed to `journal.corrupt-<time>.jsonl` in the recovery folder, with
/// one rename that replaces nothing. It is never deleted and never read again by this crate.
/// `Ok(None)` when the journal can be read: nothing is done then.
///
/// Afterwards [`Recovery::open`] finds no journal, [`Recovery::reconcile`] lists every item
/// folder as an orphan, and [`Recovery::adopt_orphan`] takes back each one whose manifest and
/// object are whole. What only the journal knew is lost: which items needed attention, and the
/// records of what was restored or purged.
pub fn set_damaged_journal_aside(
    root: &FsRoot,
    permit: &MutationPermit,
    dir: &RelPath,
    clock: &dyn Clock,
) -> Result<Option<JournalSetAside>, RecoveryError> {
    check_scope(root, permit)?;
    let (_, journal) = recovery_paths(root, dir)?;
    let line = match journal::load(&read_journal(root, &journal)?) {
        Ok(_) => return Ok(None),
        Err(RecoveryError::JournalCorrupt { line }) => line,
        Err(e) => return Err(e),
    };
    let identity = root.stat(&journal)?.identity;
    let now = clock.now_unix_ms();
    for attempt in 0..100_u32 {
        let kept_as = if attempt == 0 {
            format!("journal.corrupt-{now}.jsonl")
        } else {
            format!("journal.corrupt-{now}-{attempt}.jsonl")
        };
        let to = dir.join(&kept_as).map_err(bad_path)?;
        match root.rename_noreplace(permit, &journal, &to, identity) {
            Ok(()) => return Ok(Some(JournalSetAside { line, kept_as })),
            Err(FsError::AlreadyExists) => {}
            Err(e) => return Err(e.into()),
        }
    }
    Err(RecoveryError::Fs(FsError::AlreadyExists))
}

/// What the reserve file holds: bytes without a pattern, so that a file system that
/// compresses or shares equal blocks keeps real room for them.
fn reserve_content() -> Vec<u8> {
    let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut bytes = Vec::with_capacity(usize::try_from(RESERVE_BYTES).unwrap_or(0));
    while (bytes.len() as u64) < RESERVE_BYTES {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        bytes.extend_from_slice(&state.to_le_bytes());
    }
    bytes.truncate(usize::try_from(RESERVE_BYTES).unwrap_or(0));
    bytes
}

fn reserve_name() -> Result<RelPath, RecoveryError> {
    RelPath::new([RESERVE_FILE]).map_err(bad_path)
}

fn remove_reserve(private: &PrivateDir, permit: &MutationPermit) -> Result<bool, RecoveryError> {
    match private.remove_file(permit, &reserve_name()?) {
        Ok(()) => Ok(true),
        Err(FsError::NotFound) => Ok(false),
        Err(e) => Err(e.into()),
    }
}

/// Gives the room of the reserve file back to the disk, without the journal and without an
/// opened [`Recovery`]: for a start on a full disk, when nothing else can be opened yet.
/// `Ok(false)` when there is no reserve, or no recovery folder yet. Only a regular file of
/// that name in a folder that holds our marker is removed.
pub fn release_reserve(
    root: &FsRoot,
    permit: &MutationPermit,
    dir: &RelPath,
) -> Result<bool, RecoveryError> {
    check_scope(root, permit)?;
    match recovery_paths(root, dir) {
        Ok(_) => {}
        Err(RecoveryError::NotRecoveryDir | RecoveryError::Fs(FsError::NotFound)) => {
            return Ok(false);
        }
        Err(e) => return Err(e),
    }
    let private = root.open_private_dir(permit, dir, RECOVERY_MARKER)?;
    remove_reserve(&private, permit)
}

fn live_items(entries: &BTreeMap<ItemId, Entry>) -> Vec<RecoveryItem> {
    entries
        .iter()
        .filter(|(_, entry)| !entry.state.is_end())
        .map(|(item, entry)| item_of(*item, entry))
        .collect()
}

impl Recovery {
    /// Opens the recovery folder `dir` below `root`, and makes it if it is not there.
    ///
    /// A folder that does not exist is created (its parent must exist). An empty folder is made
    /// a recovery folder. A folder that holds anything but has no marker, or whose marker says
    /// something else, is `NotRecoveryDir` and is not touched.
    ///
    /// A journal that ends in the middle of a line gets its line feed, so the next record starts
    /// on a new line. A damaged journal is `JournalCorrupt`, and nothing is written.
    ///
    /// Call [`reconcile`](Self::reconcile) before any other change.
    pub fn open(
        root: Arc<FsRoot>,
        permit: &MutationPermit,
        dir: &RelPath,
        clock: Arc<dyn Clock>,
        fail: Arc<dyn Failpoints>,
    ) -> Result<Recovery, RecoveryError> {
        check_scope(&root, permit)?;
        // Three more names are joined below: items, the item and the object.
        if dir.is_root() || dir.components().len() + 3 > RelPath::MAX_COMPONENTS {
            return Err(RecoveryError::NotRecoveryDir);
        }
        let marker = dir.join(RECOVERY_MARKER).map_err(bad_path)?;
        let items_dir = dir.join(ITEMS_DIR).map_err(bad_path)?;
        let journal = dir.join(JOURNAL_FILE).map_err(bad_path)?;

        match root.stat(dir) {
            Ok(stat) if stat.kind == ObjectKind::Directory => {}
            Ok(_) => return Err(RecoveryError::NotRecoveryDir),
            Err(FsError::NotFound) => {
                root.create_private_dir(permit, dir)?;
            }
            Err(e) => return Err(e.into()),
        }
        finish_torn_marker(&root, permit, dir, &marker)?;
        let private = match root.open_private_dir(permit, dir, RECOVERY_MARKER) {
            Ok(private) => private,
            Err(FsError::NotASandbox) => {
                // A new, empty folder becomes ours. Anything else is left as it is.
                if !root.list_dir(dir)?.is_empty() {
                    return Err(RecoveryError::NotRecoveryDir);
                }
                let line = format!("{RECOVERY_MARKER_LINE}\n");
                root.write_new_file(permit, &marker, line.as_bytes())?;
                root.open_private_dir(permit, dir, RECOVERY_MARKER)?
            }
            Err(e) => return Err(e.into()),
        };
        if !marker_says_recovery(&root, &marker)? {
            return Err(RecoveryError::NotRecoveryDir);
        }
        match root.stat(&items_dir) {
            Ok(stat) if stat.kind == ObjectKind::Directory => {}
            Ok(_) => return Err(RecoveryError::NotRecoveryDir),
            Err(FsError::NotFound) => {
                root.create_private_dir(permit, &items_dir)?;
            }
            Err(e) => return Err(e.into()),
        }

        let mut bytes = read_journal(&root, &journal)?;
        let mut loaded = journal::load(&bytes)?;
        if !loaded.ends_with_newline {
            root.append_durable(permit, &journal, b"\n")
                .map_err(RecoveryError::JournalWrite)?;
            // The cut-off line is a whole line now. If only its line feed was missing, it counts.
            bytes.push(b'\n');
            loaded = journal::load(&bytes)?;
        }

        // Records of an earlier session name the volume by the number it had then.
        let here = Here {
            volume: private.identity().dev,
            root: root.identity(),
        };
        Ok(Recovery {
            root,
            dir: dir.clone(),
            items_dir,
            journal,
            private,
            clock,
            fail,
            limits: TreeLimits::default(),
            entries: here.read_all(loaded.entries),
            next_seq: loaded.next_seq,
            broken: None,
        })
    }

    /// The identity of the recovery folder. A scan leaves out everything whose path passes
    /// through it, whatever the folder is called.
    pub fn identity(&self) -> FileIdentity {
        self.private.identity()
    }

    /// Keeps [`RESERVE_BYTES`] of room in the recovery folder, as the file [`RESERVE_FILE`].
    ///
    /// Why: deleting for good is the step that frees space, and it needs a little space
    /// first, for its record in the journal and in the database. On a disk without one free
    /// byte it could not even begin. So while there is room, a part of it is kept here, and
    /// [`release_reserve`](Self::release_reserve) gives it back right before space is needed.
    ///
    /// All or nothing: `Ok(true)` when the whole reserve is there afterwards. When the disk
    /// has no room for it, what was written is removed again and the answer is `Ok(false)`.
    /// Something else under that name (a folder, a link) is left alone: `Ok(false)`.
    pub fn keep_reserve(&self, permit: &MutationPermit) -> Result<bool, RecoveryError> {
        self.ready(permit)?;
        let path = self.dir.join(RESERVE_FILE).map_err(bad_path)?;
        match self.root.stat(&path) {
            Ok(stat) if stat.kind != ObjectKind::File => return Ok(false),
            Ok(stat) if stat.size == RESERVE_BYTES => return Ok(true),
            // A cut-off one of an earlier start.
            Ok(_) => {
                remove_reserve(&self.private, permit)?;
            }
            Err(FsError::NotFound) => {}
            Err(e) => return Err(e.into()),
        }
        match self.root.write_new_file(permit, &path, &reserve_content()) {
            Ok(()) => Ok(true),
            Err(e) => {
                let _ = remove_reserve(&self.private, permit);
                let full = matches!(
                    e,
                    FsError::Io {
                        kind: std::io::ErrorKind::StorageFull | std::io::ErrorKind::QuotaExceeded,
                        ..
                    }
                );
                if full { Ok(false) } else { Err(e.into()) }
            }
        }
    }

    /// Gives the room of the reserve back to the disk. `Ok(false)` when there was none.
    pub fn release_reserve(&self, permit: &MutationPermit) -> Result<bool, RecoveryError> {
        self.ready(permit)?;
        remove_reserve(&self.private, permit)
    }

    /// How much of a folder is read when it is compared. The default is `TreeLimits::default()`.
    pub fn set_tree_limits(&mut self, limits: TreeLimits) {
        self.limits = limits;
    }

    /// The state of one item, as the journal has it. `None` for an item it does not know.
    pub fn state(&self, item: ItemId) -> Option<EntryState> {
        self.entries.get(&item).map(|entry| entry.state)
    }

    /// Why an item was skipped or moved back, if the journal says.
    pub fn reason(&self, item: ItemId) -> Option<SkipReason> {
        self.entries.get(&item).and_then(|entry| entry.reason)
    }

    /// Every item that has not ended: in the recovery folder, or on its way in or out. From the
    /// journal as this value has read and written it. After a reconciliation the states are
    /// `Committed` and `NeedsAttention` only.
    pub fn items(&self) -> Result<Vec<RecoveryItem>, RecoveryError> {
        if let Some(broken) = self.broken {
            return Err(broken);
        }
        Ok(live_items(&self.entries))
    }

    /// The list of items from the manifests alone, without the journal: for when the journal is
    /// lost. Reads only. The same as [`read_manifest_index`].
    pub fn items_from_manifests(&self) -> Result<ManifestIndex, RecoveryError> {
        read_manifest_index(&self.root, &self.dir)
    }

    /// Brings every unfinished entry to a known state, from what is on the disk now. Run it at
    /// start, under the lock, before any job. Running it again changes nothing.
    pub fn reconcile(&mut self, permit: &MutationPermit) -> Result<ReconcileReport, RecoveryError> {
        self.ready(permit)?;
        let mut report = ReconcileReport::default();
        let unfinished: Vec<(ItemId, EntryState)> = self
            .entries
            .iter()
            .filter(|(_, entry)| {
                matches!(
                    entry.state,
                    EntryState::Intended
                        | EntryState::Moved
                        | EntryState::RestoreIntended
                        | EntryState::PurgeIntended
                )
            })
            .map(|(item, entry)| (*item, entry.state))
            .collect();
        for (item, before) in unfinished {
            self.reconcile_one(permit, item, before)?;
            let after = self.state(item).unwrap_or(before);
            report.changed.push((item, before, after));
        }
        self.sweep(permit, &mut report)?;
        report.needs_attention = self
            .entries
            .iter()
            .filter(|(_, entry)| entry.state == EntryState::NeedsAttention)
            .map(|(item, _)| *item)
            .collect();
        Ok(report)
    }

    /// Moves one object into the recovery folder.
    ///
    /// `Skipped` means nothing was changed. `RolledBack` means the object changed between the
    /// review and the move and is back where it was. `Done` with state `Committed` means it is
    /// in the recovery folder as reviewed.
    ///
    /// A request whose class is not a verified one is skipped with `Unsupported`. A plan never
    /// holds one; this is a second check.
    pub fn quarantine(
        &mut self,
        permit: &MutationPermit,
        req: &QuarantineRequest,
    ) -> Result<ItemOutcome, RecoveryError> {
        self.ready(permit)?;
        if let Some(entry) = self.entries.get(&req.item) {
            return Err(RecoveryError::WrongState { state: entry.state });
        }
        // Step 1: look at the object now.
        let seen = match self.review(req)? {
            Ok(seen) => seen,
            Err(reason) => return Ok(ItemOutcome::Skipped(reason)),
        };
        let identity = seen.fingerprint.identity;
        let paths = self.paths(req.item)?;
        let manifest = Manifest {
            v: MANIFEST_VERSION,
            item: req.item,
            job: req.job,
            plan: req.plan,
            plan_digest: req.plan_digest.clone(),
            app: req.app.clone(),
            category: req.category,
            class: req.class,
            root: self.root.identity(),
            original: req.path.clone(),
            fingerprint: seen.fingerprint,
            quarantined_at_ms: self.clock.now_unix_ms(),
        };
        let manifest_bytes = manifest.to_bytes()?;

        // Step 2: the intent, on the disk before anything moves.
        let detail = Detail {
            manifest: Some(manifest),
            reason: None,
        };
        self.append(
            permit,
            req.item,
            Some(req.job),
            EntryState::Intended,
            Actor::Job,
            detail,
        )?;
        self.hit(FailPoint::AfterIntent)?;

        // Step 3: the item folder and its manifest.
        if let Err(e) = self.root.create_private_dir(permit, &paths.dir) {
            // Whatever has that name is not ours: it stays.
            return self.give_up(permit, req, e, false);
        }
        if let Err(e) = self
            .root
            .write_new_file(permit, &paths.manifest, &manifest_bytes)
        {
            return self.give_up(permit, req, e, true);
        }
        self.hit(FailPoint::AfterManifest)?;

        // Step 4: one rename, also for a folder.
        if let Err(e) = self
            .root
            .rename_noreplace(permit, &req.path, &paths.object, identity)
        {
            // Decide from the disk. The rename may have happened and only the sync failed.
            if self.locate(&paths.object, identity)? != Place::Ours {
                return self.give_up(permit, req, e, true);
            }
        }
        self.hit(FailPoint::AfterRename)?;

        // Step 5.
        self.append(
            permit,
            req.item,
            Some(req.job),
            EntryState::Moved,
            Actor::Job,
            Detail::default(),
        )?;
        self.hit(FailPoint::AfterMovedRecord)?;

        // Steps 6 and 7.
        self.settle_moved(permit, req.item, Some(req.job), Actor::Job)
    }

    /// Puts one item back where it was. Only there, and only when nothing is there.
    ///
    /// Allowed for an item that is `Committed`, and for one that is `NeedsAttention` when the
    /// object in its folder is still the one that was moved in.
    ///
    /// The top object must be the one that was moved in: the same file or folder, by identity.
    /// What is inside it may have changed while it lay in the recovery folder (a file browser
    /// writes its own files into a folder it shows). A restore gives the user's own data back
    /// and replaces nothing, so such an item is restored all the same, and the result is
    /// [`ItemOutcome::RestoredChanged`] instead of `Done`.
    ///
    /// `Skipped` leaves the item in the recovery folder, in the state it had:
    /// `DestinationExists` when something is at the original place, `ParentMissing` when the
    /// folder it was in is gone, `SymlinkInPath` when a link is on the way there, `Stale` when
    /// another object lies in the item folder, `Missing` when none does.
    pub fn restore(
        &mut self,
        permit: &MutationPermit,
        item: ItemId,
        job: JobId,
    ) -> Result<ItemOutcome, RecoveryError> {
        self.ready(permit)?;
        let entry = self.entries.get(&item).ok_or(RecoveryError::UnknownItem)?;
        let before = entry.state;
        if !matches!(before, EntryState::Committed | EntryState::NeedsAttention) {
            return Err(RecoveryError::WrongState { state: before });
        }
        let manifest = entry.manifest.clone();
        let identity = manifest.fingerprint.identity;
        let paths = self.paths(item)?;
        let changed = match self.restore_checks(&manifest, &paths)? {
            Ok(changed) => changed,
            Err(reason) => return Ok(ItemOutcome::Skipped(reason)),
        };

        self.append(
            permit,
            item,
            Some(job),
            EntryState::RestoreIntended,
            Actor::Job,
            Detail::default(),
        )?;
        self.hit(FailPoint::AfterRestoreIntent)?;

        if let Err(e) =
            self.root
                .rename_noreplace(permit, &paths.object, &manifest.original, identity)
        {
            let went = self.locate(&paths.object, identity)? == Place::Empty
                && self.locate(&manifest.original, identity)? == Place::Ours;
            if !went {
                // Still in the recovery folder, in the state it had. Say so, then report why.
                self.append(
                    permit,
                    item,
                    Some(job),
                    before,
                    Actor::Job,
                    Detail::default(),
                )?;
                return skip_or_stop(e, SkipReason::ParentMissing).map(ItemOutcome::Skipped);
            }
        }
        self.hit(FailPoint::AfterRestoreRename)?;

        self.append(
            permit,
            item,
            Some(job),
            EntryState::Restored,
            Actor::Job,
            Detail::default(),
        )?;
        self.hit(FailPoint::AfterRestoredRecord)?;
        self.remove_item_dir(permit, &paths)?;
        let restored = match self.done(item)? {
            ItemOutcome::Done(restored) => restored,
            other => return Ok(other),
        };
        Ok(if changed {
            ItemOutcome::RestoredChanged(restored)
        } else {
            ItemOutcome::Done(restored)
        })
    }

    /// Deletes one item for good. It cannot come back. This is the only operation that deletes
    /// a folder with what is in it.
    ///
    /// What lies in the item folder is looked at again first, and compared with `content`, which
    /// is what the user confirmed:
    ///
    /// - [`PurgeContent::AsRecorded`]: the item must be `Committed` and its object exactly what
    ///   was moved in.
    /// - [`PurgeContent::Changed`]: for an item that is `NeedsAttention`, or `Committed` with
    ///   changed content. What lies under the object's name must be exactly `found` (nothing,
    ///   when `found` is `None`). [`object_now`] gives that value when the plan is made.
    ///
    /// Anything else is `Skipped(Stale)`, and nothing is touched.
    ///
    /// If something in it cannot be deleted, the result is `Done` with state `NeedsAttention`:
    /// a part may be gone already. Only the object and the manifest are deleted. If anything
    /// else lies in the item folder, the folder stays with it and is listed as an orphan.
    pub fn purge(
        &mut self,
        permit: &MutationPermit,
        item: ItemId,
        job: JobId,
        content: &PurgeContent,
    ) -> Result<ItemOutcome, RecoveryError> {
        self.ready(permit)?;
        let entry = self.entries.get(&item).ok_or(RecoveryError::UnknownItem)?;
        let state = entry.state;
        if !matches!(state, EntryState::Committed | EntryState::NeedsAttention) {
            return Err(RecoveryError::WrongState { state });
        }
        let recorded = entry.manifest.fingerprint.clone();
        let paths = self.paths(item)?;
        let as_confirmed = match content {
            PurgeContent::AsRecorded => {
                state == EntryState::Committed && self.is_whole(&paths.object, &recorded)?
            }
            PurgeContent::Changed { found } => match (self.observe(&paths.object), found) {
                (Ok(seen), Some(found)) => found.matches(&seen.fingerprint).is_ok(),
                (Err(FsError::NotFound), None) => true,
                (Ok(_), None) | (Err(FsError::NotFound), Some(_)) => false,
                (Err(e), _) => return skip_or_stop(e, SkipReason::Stale).map(ItemOutcome::Skipped),
            },
        };
        if !as_confirmed {
            return Ok(ItemOutcome::Skipped(SkipReason::Stale));
        }
        // Asked before the intent is written down: an item is removed as a whole or not at
        // all. On Windows a file a program runs from cannot be removed, and a purge that
        // stopped there would leave half an item that cannot be restored whole.
        match self.private.check_not_in_use(&paths.below_object) {
            Ok(()) | Err(FsError::NotFound) => {}
            Err(e) => return skip_or_stop(e, SkipReason::Stale).map(ItemOutcome::Skipped),
        }
        self.append(
            permit,
            item,
            Some(job),
            EntryState::PurgeIntended,
            Actor::Job,
            Detail::default(),
        )?;
        self.hit(FailPoint::AfterPurgeIntent)?;

        // The object first, then the manifest and the folder: while anything of the object is
        // left, its manifest is too.
        match self.private.remove_tree(permit, &paths.below_object) {
            Ok(()) | Err(FsError::NotFound) => {}
            Err(e) => {
                self.append(
                    permit,
                    item,
                    Some(job),
                    EntryState::NeedsAttention,
                    Actor::Job,
                    Detail::default(),
                )?;
                skip_or_stop(e, SkipReason::Missing)?;
                return self.done(item);
            }
        }
        self.hit(FailPoint::DuringPurge)?;
        self.remove_item_dir(permit, &paths)?;
        self.hit(FailPoint::AfterPurgeRemove)?;
        self.append(
            permit,
            item,
            Some(job),
            EntryState::Purged,
            Actor::Job,
            Detail::default(),
        )?;
        self.done(item)
    }

    /// Looks again at an item that is `NeedsAttention`. If its object is in the recovery folder
    /// and is exactly what the manifest says, the item becomes `Committed`. Otherwise nothing
    /// changes. Returns the state after the check.
    pub fn recheck(
        &mut self,
        permit: &MutationPermit,
        item: ItemId,
    ) -> Result<EntryState, RecoveryError> {
        self.ready(permit)?;
        let entry = self.entries.get(&item).ok_or(RecoveryError::UnknownItem)?;
        if entry.state != EntryState::NeedsAttention {
            return Err(RecoveryError::WrongState { state: entry.state });
        }
        let expect = entry.manifest.fingerprint.clone();
        let paths = self.paths(item)?;
        if self.is_whole(&paths.object, &expect)? {
            self.append(
                permit,
                item,
                None,
                EntryState::Committed,
                Actor::Reconcile,
                Detail::default(),
            )?;
            return Ok(EntryState::Committed);
        }
        Ok(EntryState::NeedsAttention)
    }

    /// Takes an item folder that the journal does not know into the journal, as `Committed`.
    /// For when the journal was lost and the manifests are all that is left. The folder must
    /// hold a manifest for this item and the object exactly as the manifest says:
    /// `UnknownItem` otherwise, and nothing is written.
    pub fn adopt_orphan(
        &mut self,
        permit: &MutationPermit,
        item: ItemId,
    ) -> Result<RecoveryItem, RecoveryError> {
        self.ready(permit)?;
        if let Some(entry) = self.entries.get(&item) {
            return Err(RecoveryError::WrongState { state: entry.state });
        }
        let paths = self.paths(item)?;
        let kind = match self.root.stat(&paths.dir) {
            Ok(stat) => stat.kind,
            Err(e) => {
                skip_or_stop(e, SkipReason::Missing)?;
                return Err(RecoveryError::UnknownItem);
            }
        };
        let Some((_, manifest)) = self.usable_manifest(&item.to_string(), kind) else {
            return Err(RecoveryError::UnknownItem);
        };
        if !self.is_whole(&paths.object, &manifest.fingerprint)? {
            return Err(RecoveryError::UnknownItem);
        }
        let detail = Detail {
            manifest: Some(manifest),
            reason: None,
        };
        self.append(
            permit,
            item,
            None,
            EntryState::Intended,
            Actor::Reconcile,
            detail,
        )?;
        for state in [EntryState::Moved, EntryState::Committed] {
            self.append(
                permit,
                item,
                None,
                state,
                Actor::Reconcile,
                Detail::default(),
            )?;
        }
        match self.done(item)? {
            ItemOutcome::Done(found) => Ok(found),
            ItemOutcome::Skipped(_)
            | ItemOutcome::RolledBack(_)
            | ItemOutcome::RestoredChanged(_) => Err(RecoveryError::UnknownItem),
        }
    }

    // ---- inside ----

    fn ready(&self, permit: &MutationPermit) -> Result<(), RecoveryError> {
        if let Some(broken) = self.broken {
            return Err(broken);
        }
        check_scope(&self.root, permit)
    }

    fn hit(&mut self, point: FailPoint) -> Result<(), RecoveryError> {
        if self.fail.hit(point).is_err() {
            self.broken = Some(RecoveryError::InjectedCrash);
            return Err(RecoveryError::InjectedCrash);
        }
        Ok(())
    }

    fn paths(&self, item: ItemId) -> Result<ItemPaths, RecoveryError> {
        paths_in(&self.items_dir, item)
    }

    fn done(&self, item: ItemId) -> Result<ItemOutcome, RecoveryError> {
        let entry = self.entries.get(&item).ok_or(RecoveryError::UnknownItem)?;
        Ok(ItemOutcome::Done(item_of(item, entry)))
    }

    /// Appends one record, synced, and only then takes it into memory.
    fn append(
        &mut self,
        permit: &MutationPermit,
        item: ItemId,
        job: Option<JobId>,
        state: EntryState,
        by: Actor,
        detail: Detail,
    ) -> Result<(), RecoveryError> {
        let from = self.entries.get(&item).map(|entry| entry.state);
        if !journal::allowed(from, state) || (from.is_none() && detail.manifest.is_none()) {
            return Err(match from {
                Some(state) => RecoveryError::WrongState { state },
                None => RecoveryError::UnknownItem,
            });
        }
        let record = Record {
            v: journal::JOURNAL_VERSION,
            seq: self.next_seq,
            at_ms: self.clock.now_unix_ms(),
            item,
            job,
            state,
            by,
            detail,
        };
        let line = journal::encode(&record)?;
        if let Err(e) = self.root.append_durable(permit, &self.journal, &line) {
            // A part of the line may be in the file. This value writes nothing more.
            let error = RecoveryError::JournalWrite(e);
            self.broken = Some(error);
            return Err(error);
        }
        journal::apply(&mut self.entries, &record).ok_or(RecoveryError::UnknownItem)?;
        self.next_seq += 1;
        Ok(())
    }

    fn locate(&self, rel: &RelPath, identity: FileIdentity) -> Result<Place, RecoveryError> {
        locate_in(&self.root, rel, identity)
    }

    fn observe(&self, rel: &RelPath) -> Result<Seen, FsError> {
        observe_in(&self.root, rel, self.limits)
    }

    /// Whether the object at `rel` is exactly `expect`, with no hard link in it.
    fn is_whole(&self, rel: &RelPath, expect: &Fingerprint) -> Result<bool, RecoveryError> {
        match self.observe(rel) {
            Ok(seen) => Ok(expect.matches(&seen.fingerprint).is_ok() && !seen.hard_linked),
            Err(e) => {
                skip_or_stop(e, SkipReason::Missing)?;
                Ok(false)
            }
        }
    }

    /// Step 1 of a quarantine. The outer error stops the job, the inner one skips the object.
    fn review(&self, req: &QuarantineRequest) -> Result<Result<Seen, SkipReason>, RecoveryError> {
        if !req.class.selectable() {
            return Ok(Err(SkipReason::Unsupported));
        }
        // The recovery folder, anything in it, and anything it is in.
        if req.path.starts_with(&self.dir) || self.dir.starts_with(&req.path) {
            return Ok(Err(SkipReason::InsideRecovery));
        }
        let stat = match self.root.stat(&req.path) {
            Ok(stat) => stat,
            Err(e) => return skip_or_stop(e, SkipReason::Missing).map(Err),
        };
        match stat.kind {
            ObjectKind::File | ObjectKind::Directory => {}
            ObjectKind::Symlink => return Ok(Err(SkipReason::IsSymlink)),
            ObjectKind::Other => return Ok(Err(SkipReason::UnsupportedKind)),
        }
        // By identity too: the recovery folder under another name is still the recovery folder.
        match self.root.identities_on_path(&req.path) {
            Ok(on_path) if on_path.contains(&self.identity()) => {
                return Ok(Err(SkipReason::InsideRecovery));
            }
            Ok(_) => {}
            Err(e) => return skip_or_stop(e, SkipReason::Missing).map(Err),
        }
        if stat.identity.dev != self.identity().dev {
            return Ok(Err(SkipReason::CrossVolume));
        }
        let seen = match self.observe(&req.path) {
            Ok(seen) => seen,
            // A folder on another volume lies inside the object.
            Err(FsError::CrossVolume) => return Ok(Err(SkipReason::CrossesMount)),
            Err(e) => return skip_or_stop(e, SkipReason::Missing).map(Err),
        };
        if seen.fingerprint.identity != stat.identity
            || req.expect.matches(&seen.fingerprint).is_err()
        {
            return Ok(Err(SkipReason::Stale));
        }
        if seen.hard_linked {
            return Ok(Err(SkipReason::HardLinked));
        }
        Ok(Ok(seen))
    }

    /// Ends a quarantine whose object did not move: records `skipped` and takes away the item
    /// folder if this call made it.
    ///
    /// If something lies under the object's name all the same, it is not the reviewed object
    /// (that one would count as moved). It was moved there by the rename and could not be put
    /// back. It is never deleted here: the folder stays, the entry becomes `needs-attention`,
    /// and a person decides.
    fn give_up(
        &mut self,
        permit: &MutationPermit,
        req: &QuarantineRequest,
        e: FsError,
        made_folder: bool,
    ) -> Result<ItemOutcome, RecoveryError> {
        let reason = skip_reason(e, SkipReason::Missing);
        let paths = self.paths(req.item)?;
        let holds_something =
            made_folder && !matches!(self.root.stat(&paths.object), Err(FsError::NotFound));
        if holds_something {
            self.append(
                permit,
                req.item,
                Some(req.job),
                EntryState::NeedsAttention,
                Actor::Job,
                Detail::default(),
            )?;
            return match reason {
                Some(_) => self.done(req.item),
                None => Err(RecoveryError::Fs(e)),
            };
        }
        let detail = Detail {
            manifest: None,
            reason: Some(reason.unwrap_or(SkipReason::Interrupted)),
        };
        self.append(
            permit,
            req.item,
            Some(req.job),
            EntryState::Skipped,
            Actor::Job,
            detail,
        )?;
        if made_folder {
            self.remove_item_dir(permit, &paths)?;
        }
        match reason {
            Some(reason) => Ok(ItemOutcome::Skipped(reason)),
            None => Err(RecoveryError::Fs(e)),
        }
    }

    /// Takes away an item folder of ours that holds nothing but its manifest: the manifest is
    /// unlinked, then the empty folder is removed. Never with what is in it. That is for a
    /// purge alone.
    ///
    /// Returns whether the folder is gone. A folder that holds anything else is left exactly as
    /// it is, with its manifest, and the next reconciliation lists it as an orphan.
    fn remove_item_dir(
        &self,
        permit: &MutationPermit,
        paths: &ItemPaths,
    ) -> Result<bool, RecoveryError> {
        let entries = match self.root.list_dir(&paths.dir) {
            Ok(entries) => entries,
            Err(FsError::NotFound) => return Ok(true),
            // Not a folder of ours any more.
            Err(e) => return skip_or_stop(e, SkipReason::Missing).map(|_| false),
        };
        let only_manifest = entries
            .iter()
            .all(|(name, stat)| name == MANIFEST_FILE && stat.kind == ObjectKind::File);
        if !only_manifest {
            return Ok(false);
        }
        if !entries.is_empty() {
            match self.private.remove_file(permit, &paths.below_manifest) {
                Ok(()) | Err(FsError::NotFound) => {}
                Err(e) => return skip_or_stop(e, SkipReason::Missing).map(|_| false),
            }
        }
        // Something that was put in since the look above keeps the folder: it is not empty.
        match self.private.remove_empty_dir(permit, &paths.below) {
            Ok(()) | Err(FsError::NotFound) => Ok(true),
            Err(FsError::NotEmpty) => Ok(false),
            Err(e) => skip_or_stop(e, SkipReason::Missing).map(|_| false),
        }
    }

    /// Steps 6 and 7 for an entry that is `Moved`: compare the object in the recovery folder
    /// with what was reviewed. Equal: `committed`. Different: put it back, or leave it and say
    /// `needs-attention` when it cannot go back.
    fn settle_moved(
        &mut self,
        permit: &MutationPermit,
        item: ItemId,
        job: Option<JobId>,
        by: Actor,
    ) -> Result<ItemOutcome, RecoveryError> {
        let entry = self.entries.get(&item).ok_or(RecoveryError::UnknownItem)?;
        let manifest = entry.manifest.clone();
        let identity = manifest.fingerprint.identity;
        let paths = self.paths(item)?;

        let whole = self.is_whole(&paths.object, &manifest.fingerprint)?;
        self.hit(FailPoint::AfterVerify)?;
        if whole {
            self.append(
                permit,
                item,
                job,
                EntryState::Committed,
                by,
                Detail::default(),
            )?;
            return self.done(item);
        }

        // Something was added or changed between the review and the move. Back it goes,
        // without replacing anything.
        let back = manifest.root == self.root.identity()
            && match self
                .root
                .rename_noreplace(permit, &paths.object, &manifest.original, identity)
            {
                Ok(()) => true,
                Err(e) => {
                    // Decide from the disk: the rename may have happened all the same.
                    let went = self.locate(&paths.object, identity)? == Place::Empty
                        && self.locate(&manifest.original, identity)? == Place::Ours;
                    if !went {
                        skip_or_stop(e, SkipReason::ParentMissing)?;
                    }
                    went
                }
            };
        if !back {
            self.append(
                permit,
                item,
                job,
                EntryState::NeedsAttention,
                by,
                Detail::default(),
            )?;
            return self.done(item);
        }
        self.hit(FailPoint::AfterRollbackRename)?;
        let detail = Detail {
            manifest: None,
            reason: Some(SkipReason::ChangedDuringMove),
        };
        self.append(permit, item, job, EntryState::RolledBack, by, detail)?;
        self.remove_item_dir(permit, &paths)?;
        Ok(ItemOutcome::RolledBack(SkipReason::ChangedDuringMove))
    }

    /// Everything a restore checks before it writes its intent. `Ok(Ok(changed))`: it may go
    /// back, and `changed` says whether its content is not what was moved in.
    fn restore_checks(
        &self,
        manifest: &Manifest,
        paths: &ItemPaths,
    ) -> Result<Result<bool, SkipReason>, RecoveryError> {
        // The original path means something only below the root it was recorded for.
        if manifest.root != self.root.identity() {
            return Ok(Err(SkipReason::Stale));
        }
        // The top object must be the one that was moved in. What is inside may differ.
        match self.root.stat(&paths.object) {
            Ok(stat) => {
                if stat.identity != manifest.fingerprint.identity
                    || stat.kind != manifest.fingerprint.kind
                {
                    return Ok(Err(SkipReason::Stale));
                }
            }
            Err(e) => return skip_or_stop(e, SkipReason::Missing).map(Err),
        }
        let changed = !self.is_whole(&paths.object, &manifest.fingerprint)?;
        let Some(parent) = manifest.original.parent() else {
            return Ok(Err(SkipReason::ParentMissing));
        };
        let parent_stat = match self.root.stat(&parent) {
            Ok(stat) => stat,
            Err(FsError::NotADirectory) => return Ok(Err(SkipReason::ParentMissing)),
            Err(e) => return skip_or_stop(e, SkipReason::ParentMissing).map(Err),
        };
        match parent_stat.kind {
            ObjectKind::Directory => {}
            ObjectKind::Symlink => return Ok(Err(SkipReason::SymlinkInPath)),
            ObjectKind::File | ObjectKind::Other => return Ok(Err(SkipReason::ParentMissing)),
        }
        // The recorded identity is in today's numbers: its volume is the recovery folder's.
        if parent_stat.identity.dev != manifest.fingerprint.identity.dev {
            return Ok(Err(SkipReason::CrossVolume));
        }
        match self.root.identities_on_path(&parent) {
            Ok(on_path) if on_path.contains(&self.identity()) => {
                return Ok(Err(SkipReason::InsideRecovery));
            }
            Ok(_) => {}
            Err(e) => return skip_or_stop(e, SkipReason::ParentMissing).map(Err),
        }
        match self.root.stat(&manifest.original) {
            Ok(_) => Ok(Err(SkipReason::DestinationExists)),
            Err(FsError::NotFound) => Ok(Ok(changed)),
            Err(e) => skip_or_stop(e, SkipReason::ParentMissing).map(Err),
        }
    }

    /// One row of the reconciliation table.
    fn reconcile_one(
        &mut self,
        permit: &MutationPermit,
        item: ItemId,
        before: EntryState,
    ) -> Result<(), RecoveryError> {
        let entry = self.entries.get(&item).ok_or(RecoveryError::UnknownItem)?;
        let manifest = entry.manifest.clone();
        let identity = manifest.fingerprint.identity;
        let paths = self.paths(item)?;
        let by = Actor::Reconcile;

        let in_recovery = self.locate(&paths.object, identity)?;
        let at_origin = manifest.root == self.root.identity()
            && self.locate(&manifest.original, identity)? == Place::Ours;

        let reason = |reason: SkipReason| Detail {
            manifest: None,
            reason: Some(reason),
        };
        match (before, in_recovery, at_origin) {
            // Something foreign is in the item folder. Touch nothing.
            (_, Place::Other | Place::Unreachable, _) => self.append(
                permit,
                item,
                None,
                EntryState::NeedsAttention,
                by,
                Detail::default(),
            ),
            (EntryState::Intended, Place::Ours, _) => {
                // The move happened and was not recorded.
                self.append(permit, item, None, EntryState::Moved, by, Detail::default())?;
                self.settle_moved(permit, item, None, by).map(|_| ())
            }
            (EntryState::Moved, Place::Ours, _) => {
                self.settle_moved(permit, item, None, by).map(|_| ())
            }
            (EntryState::Intended, Place::Empty, at_origin) => {
                // The move never happened.
                self.remove_item_dir(permit, &paths)?;
                let why = if at_origin {
                    SkipReason::Interrupted
                } else {
                    SkipReason::Missing
                };
                self.append(permit, item, None, EntryState::Skipped, by, reason(why))
            }
            (EntryState::Moved, Place::Empty, true) => {
                // A rollback was finished but not recorded.
                self.remove_item_dir(permit, &paths)?;
                self.append(
                    permit,
                    item,
                    None,
                    EntryState::RolledBack,
                    by,
                    reason(SkipReason::Interrupted),
                )
            }
            (EntryState::RestoreIntended, Place::Ours, _) => {
                // The restore never happened. The journal does not say what the item was
                // before, so the object says it: whole is `committed`.
                let state = if self.is_whole(&paths.object, &manifest.fingerprint)? {
                    EntryState::Committed
                } else {
                    EntryState::NeedsAttention
                };
                self.append(permit, item, None, state, by, Detail::default())
            }
            (EntryState::RestoreIntended, Place::Empty, true) => {
                self.remove_item_dir(permit, &paths)?;
                self.append(
                    permit,
                    item,
                    None,
                    EntryState::Restored,
                    by,
                    Detail::default(),
                )
            }
            (EntryState::PurgeIntended, Place::Empty, _) => {
                // The purge finished. Remove what is left of the item folder.
                self.remove_item_dir(permit, &paths)?;
                self.append(
                    permit,
                    item,
                    None,
                    EntryState::Purged,
                    by,
                    Detail::default(),
                )
            }
            // The object is in neither place, or a purge stopped half way: we do not go on
            // deleting by ourselves.
            (EntryState::Moved | EntryState::RestoreIntended, Place::Empty, false)
            | (EntryState::PurgeIntended, Place::Ours, _) => self.append(
                permit,
                item,
                None,
                EntryState::NeedsAttention,
                by,
                Detail::default(),
            ),
            // Only the four unfinished states are passed in.
            (
                EntryState::Committed
                | EntryState::Skipped
                | EntryState::RolledBack
                | EntryState::Restored
                | EntryState::Purged
                | EntryState::NeedsAttention,
                _,
                _,
            ) => Ok(()),
        }
    }

    /// Looks through `items/`. A folder of an ended entry that holds no object is a leftover of
    /// ours and is removed. Everything no entry accounts for is listed and left alone.
    fn sweep(
        &mut self,
        permit: &MutationPermit,
        report: &mut ReconcileReport,
    ) -> Result<(), RecoveryError> {
        for (name, stat) in self.root.list_dir(&self.items_dir)? {
            let known = name
                .parse::<ItemId>()
                .ok()
                .filter(|_| stat.kind == ObjectKind::Directory)
                .and_then(|id| self.entries.get(&id).map(|entry| (id, entry.state)));
            match known {
                Some((id, state)) if state.is_end() => {
                    let paths = self.paths(id)?;
                    let gone = match self.root.stat(&paths.object) {
                        Err(FsError::NotFound) => self.remove_item_dir(permit, &paths)?,
                        Ok(_) | Err(_) => false,
                    };
                    if !gone {
                        report.orphans.push(name);
                    }
                }
                Some(_) => {}
                None => report.orphans.push(name),
            }
        }
        Ok(())
    }

    fn usable_manifest(&self, name: &str, kind: ObjectKind) -> Option<(ItemId, Manifest)> {
        usable_manifest_in(&self.root, &self.items_dir, name, kind)
    }
}
